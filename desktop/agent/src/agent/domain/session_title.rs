//! Provider-neutral conversation title lifecycle, policy, and AI summary
//! prompt/response contract.
//!
//! Titles progress monotonically through [`TitleSource`]:
//! `Placeholder` -> `ProvisionalPrompt` -> `AutoSummary` -> `UserCustom`.
//!
//! - While Turn 1 is running (or when offline / no model connection is ready),
//!   [`clean_provisional_title`] produces a clean, sidebar-width-bounded title
//!   instead of raw 80-char prompt slicing.
//! - If Turn 1 is low-signal (e.g. `"?"`, `"你好"`, `"hi"`), the policy marks
//!   the session for refinement and waits until a substantive turn completes
//!   before locking in the summarized title.
//! - Native runtime title events and asynchronous LLM summaries both promote
//!   the title to [`TitleSource::AutoSummary`] and never clobber an explicit
//!   [`TitleSource::UserCustom`] rename.
pub use crate::agent::contract::display_state::{
    PROVISIONAL_TITLE_MAX_COLS, clean_provisional_title, is_low_signal_prompt, title_display_width,
    truncate_display_width,
};
use crate::agent::contract::display_state::{
    collapse_title_ws, is_placeholder_session_title, strip_title_markdown_and_noise,
    trim_title_outer_quotes_and_trailing_punct,
};
use crate::agent::domain::agent_events::redact_secret_text;
use serde_json::{Value, json};

/// Display-column budget for LLM-generated or native runtime titles (~24 CJK
/// chars or ~48 Latin chars).
const GENERATED_MAX_COLS: usize = 48;
/// Per-message character cap included in the title summarizer context.
const SUMMARY_TURN_CHAR_LIMIT: usize = 600;
/// Maximum number of turns supplied to the title summarizer.
const SUMMARY_MAX_TURNS: usize = 2;

/// Provenance & precedence tier of a conversation's title.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum TitleSource {
    /// Default/empty placeholder such as `"Agent session"` or `"New chat"`.
    #[default]
    Placeholder,
    /// Heuristic cleaned excerpt derived from the user's prompt while waiting
    /// for a native or LLM-generated summary.
    ProvisionalPrompt,
    /// Summarized automatically by a native runtime or PuppyOne's async title
    /// summarizer.
    AutoSummary,
    /// Explicitly renamed by the user — never overwritten automatically.
    UserCustom,
}

impl TitleSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Placeholder => "placeholder",
            Self::ProvisionalPrompt => "provisional",
            Self::AutoSummary => "auto",
            Self::UserCustom => "custom",
        }
    }

    pub fn from_persisted(raw: Option<&str>, title: &str, runtime_display_name: &str) -> Self {
        match raw.map(str::trim) {
            Some("placeholder") => Self::Placeholder,
            Some("provisional") => Self::ProvisionalPrompt,
            Some("auto") => Self::AutoSummary,
            Some("custom") => Self::UserCustom,
            _ => {
                if is_placeholder_session_title(title, runtime_display_name) {
                    Self::Placeholder
                } else {
                    // Legacy saved sessions already have a settled title; treat
                    // them as AutoSummary so reopening old chats does not
                    // unexpectedly rewrite their history titles.
                    Self::AutoSummary
                }
            }
        }
    }

    /// Whether an incoming title with `incoming` provenance is allowed to
    /// replace a current title at `self` (given `needs_refinement` on the
    /// current title).
    pub fn can_accept(self, incoming: Self, needs_refinement: bool) -> bool {
        match self {
            Self::UserCustom => incoming == Self::UserCustom,
            Self::AutoSummary => match incoming {
                Self::UserCustom => true,
                Self::AutoSummary => needs_refinement,
                Self::Placeholder | Self::ProvisionalPrompt => false,
            },
            Self::ProvisionalPrompt => match incoming {
                Self::UserCustom | Self::AutoSummary => true,
                Self::ProvisionalPrompt => needs_refinement,
                Self::Placeholder => false,
            },
            Self::Placeholder => incoming != Self::Placeholder,
        }
    }
}

/// Bounded, secret-redacted conversation excerpt handed to a title summarizer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleSummaryInput {
    pub runtime_id: String,
    pub runtime_display_name: String,
    /// Active session model route (e.g. `"mc_<id>/<model>"`), used to prefer a
    /// fast model on the same connection when available.
    pub preferred_model_route: Option<String>,
    /// First 1–2 `(user_prompt, assistant_reply)` turns, already bounded and
    /// secret-redacted.
    pub turns: Vec<(String, String)>,
}

impl TitleSummaryInput {
    /// Builds a bounded, secret-redacted summary input from raw `(user, assistant)`
    /// turn pairs.
    pub fn from_turns(
        runtime_id: impl Into<String>,
        runtime_display_name: impl Into<String>,
        preferred_model_route: Option<String>,
        raw_turns: &[(String, String)],
    ) -> Self {
        let turns = raw_turns
            .iter()
            .take(SUMMARY_MAX_TURNS)
            .map(|(user, assistant)| {
                (
                    excerpt_for_summary(user, SUMMARY_TURN_CHAR_LIMIT),
                    excerpt_for_summary(assistant, SUMMARY_TURN_CHAR_LIMIT),
                )
            })
            .filter(|(u, a)| !u.is_empty() || !a.is_empty())
            .collect();
        Self {
            runtime_id: runtime_id.into(),
            runtime_display_name: runtime_display_name.into(),
            preferred_model_route,
            turns,
        }
    }
}

/// Grace window before firing PuppyOne's fallback LLM summarizer so external
/// runtimes that asynchronously push their own native titles win first with
/// zero duplicate API calls, while bundled runtimes summarize immediately.
pub fn native_title_grace_ms(runtime_source: Option<&str>) -> u64 {
    match runtime_source {
        Some("external") => 1_200,
        _ => 0,
    }
}

/// Evaluates whether the conversation so far contains enough topical signal to
/// justify running an LLM title summary, and whether a summary produced now
/// should still allow one refinement on the following turn.
///
/// Returns `(should_summarize, still_needs_refinement_after)`:
/// - Turn 1 `"?"` + short clarifying reply -> `(false, true)` (wait for Turn 2;
///   zero wasted API calls!).
/// - Turn 1 `"?"` + substantial assistant reply (e.g. user pasted an image or
///   attached a file and assistant analyzed it) -> `(true, true)` (summarize now,
///   allow refinement on Turn 2).
/// - Turn 1 substantive prompt -> `(true, false)` (summarize once and settle!).
/// - Turn 2+ with any non-empty content -> `(true, false)` (final refinement).
pub fn evaluate_summary_readiness(turns: &[(String, String)]) -> (bool, bool) {
    if turns.is_empty() {
        return (false, true);
    }
    let has_substantive_user = turns.iter().any(|(u, _)| !is_low_signal_prompt(u));
    if has_substantive_user {
        return (true, false);
    }
    let max_assistant_cols = turns
        .iter()
        .map(|(_, a)| title_display_width(a.trim()))
        .max()
        .unwrap_or(0);
    if turns.len() >= 2 && max_assistant_cols >= 24 {
        return (true, false);
    }
    if max_assistant_cols >= 120 {
        return (true, true);
    }
    (false, true)
}

/// Builds the lightweight zero-tool OpenAI chat-completions message list used
/// to summarize a conversation into a concise sidebar title.
pub fn build_title_prompt(input: &TitleSummaryInput) -> Vec<Value> {
    let mut transcript = String::new();
    for (idx, (user, assistant)) in input.turns.iter().enumerate() {
        if idx > 0 {
            transcript.push('\n');
        }
        if !user.is_empty() {
            transcript.push_str("User: ");
            transcript.push_str(user);
            transcript.push('\n');
        }
        if !assistant.is_empty() {
            transcript.push_str("Assistant: ");
            transcript.push_str(assistant);
            transcript.push('\n');
        }
    }
    vec![
        json!({
            "role": "system",
            "content": "Generate a concise, specific sidebar title for this conversation.\nRules:\n- Match the user's primary language (Chinese for Chinese, English for English).\n- Length: 4-14 Chinese characters or 3-6 English words.\n- Capture the actual task or topic, never a raw greeting or bare punctuation.\n- Output ONLY the title text: no quotes, no prefixes like 'Title:' or '标题：', no Markdown, and no trailing period."
        }),
        json!({
            "role": "user",
            "content": format!("Conversation:\n{transcript}\nTitle:")
        }),
    ]
}

/// Sanitizes and validates an LLM-generated or runtime-provided title.
/// Rejects empty strings, leaked refusals, placeholders, and bare low-signal
/// tokens.
pub fn sanitize_generated_title(raw: &str, runtime_display_name: &str) -> Option<String> {
    let without_think = strip_think_blocks(raw);
    let line = without_think
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())?;
    let stripped = strip_title_prefixes(line);
    let stripped = strip_title_markdown_and_noise(&stripped);
    let cleaned = trim_title_outer_quotes_and_trailing_punct(&stripped);
    if cleaned.is_empty() {
        return None;
    }
    if is_placeholder_session_title(&cleaned, runtime_display_name)
        || is_generic_empty_title(&cleaned)
        || is_low_signal_prompt(&cleaned)
        || looks_like_refusal(&cleaned)
    {
        return None;
    }
    Some(truncate_display_width(&cleaned, GENERATED_MAX_COLS))
}

fn excerpt_for_summary(raw: &str, max_chars: usize) -> String {
    let redacted = redact_secret_text(raw);
    let collapsed = collapse_title_ws(&redacted);
    if collapsed.chars().count() <= max_chars {
        collapsed
    } else {
        let head: String = collapsed.chars().take(max_chars).collect();
        format!("{}…", head.trim_end())
    }
}

fn strip_think_blocks(raw: &str) -> String {
    let mut result = raw.to_string();
    while let Some(start) = result.find("<think>") {
        if let Some(end_rel) = result[start..].find("</think>") {
            let end = start + end_rel + "</think>".len();
            result.replace_range(start..end, " ");
        } else {
            result.truncate(start);
            break;
        }
    }
    result
}

fn strip_title_prefixes(line: &str) -> String {
    let mut s = line.trim();
    const PREFIXES: &[&str] = &[
        "title:",
        "session title:",
        "conversation title:",
        "summary:",
        "topic:",
        "标题：",
        "标题:",
        "会话标题：",
        "会话标题:",
        "主题：",
        "主题:",
        "摘要：",
        "摘要:",
    ];
    loop {
        let lower = s.to_lowercase();
        let mut matched = false;
        for prefix in PREFIXES {
            if lower.starts_with(prefix) {
                let byte_len = prefix.len();
                if s.is_char_boundary(byte_len) {
                    s = s[byte_len..].trim();
                    matched = true;
                    break;
                }
            }
        }
        if !matched {
            break;
        }
    }
    s.to_owned()
}

fn is_generic_empty_title(title: &str) -> bool {
    let lower = title.trim().to_lowercase();
    matches!(
        lower.as_str(),
        "new chat"
            | "new conversation"
            | "new session"
            | "untitled"
            | "untitled chat"
            | "chat"
            | "conversation"
            | "session"
            | "新对话"
            | "新聊天"
            | "新会话"
            | "未命名"
            | "未命名对话"
            | "对话"
    )
}

fn looks_like_refusal(title: &str) -> bool {
    let lower = title.trim().to_lowercase();
    lower.starts_with("i cannot ")
        || lower.starts_with("i can't ")
        || lower.starts_with("i'm sorry")
        || lower.starts_with("sorry,")
        || lower.starts_with("as an ai")
        || lower.starts_with("抱歉")
        || lower.starts_with("无法总结")
        || lower.starts_with("无法生成")
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn title_source_enforces_monotonic_precedence_and_user_lock() {
        assert!(TitleSource::Placeholder.can_accept(TitleSource::ProvisionalPrompt, false));
        assert!(TitleSource::Placeholder.can_accept(TitleSource::AutoSummary, false));
        assert!(!TitleSource::Placeholder.can_accept(TitleSource::Placeholder, false));

        assert!(TitleSource::ProvisionalPrompt.can_accept(TitleSource::AutoSummary, false));
        assert!(TitleSource::ProvisionalPrompt.can_accept(TitleSource::UserCustom, false));
        assert!(!TitleSource::ProvisionalPrompt.can_accept(TitleSource::ProvisionalPrompt, false));
        assert!(TitleSource::ProvisionalPrompt.can_accept(TitleSource::ProvisionalPrompt, true));
        assert!(!TitleSource::ProvisionalPrompt.can_accept(TitleSource::Placeholder, true));

        assert!(!TitleSource::AutoSummary.can_accept(TitleSource::Placeholder, true));
        assert!(!TitleSource::AutoSummary.can_accept(TitleSource::ProvisionalPrompt, true));
        assert!(!TitleSource::AutoSummary.can_accept(TitleSource::AutoSummary, false));
        assert!(TitleSource::AutoSummary.can_accept(TitleSource::AutoSummary, true));
        assert!(TitleSource::AutoSummary.can_accept(TitleSource::UserCustom, false));

        assert!(!TitleSource::UserCustom.can_accept(TitleSource::Placeholder, true));
        assert!(!TitleSource::UserCustom.can_accept(TitleSource::ProvisionalPrompt, true));
        assert!(!TitleSource::UserCustom.can_accept(TitleSource::AutoSummary, true));
        assert!(TitleSource::UserCustom.can_accept(TitleSource::UserCustom, false));
    }

    #[test]
    fn low_signal_detector_flags_punctuation_greetings_and_probes_only() {
        for low in [
            "",
            "   ",
            "?",
            "？？？",
            "...",
            "123",
            "👍",
            "hi",
            "Hello!",
            "test",
            "ok",
            "你好",
            "在吗？",
            "测试一下",
            "嗯",
            "ab",
        ] {
            assert!(is_low_signal_prompt(low), "expected low-signal for {low:?}");
        }
        for real in [
            "Fix login token refresh deadlock",
            "帮我把 right sidebar 的字体全部接入 theme",
            "Refactor auth.rs",
            "SQL 查询太慢怎么优化",
            "cargo test fails",
        ] {
            assert!(
                !is_low_signal_prompt(real),
                "expected substantive for {real:?}"
            );
        }
    }

    #[test]
    fn summary_readiness_defers_empty_clarification_turns_until_real_intent() {
        assert_eq!(
            evaluate_summary_readiness(&[("?".into(), "你好，有什么可以帮你的？".into())]),
            (false, true)
        );
        assert_eq!(
            evaluate_summary_readiness(&[(
                "帮我修一下输入框深色背景太暗的问题".into(),
                "我查了 agent_theme.rs ...".into(),
            )]),
            (true, false)
        );
        assert_eq!(
            evaluate_summary_readiness(&[
                ("?".into(), "请问需要什么帮助？".into()),
                (
                    "帮我优化 chat session 标题自动总结".into(),
                    "好的，我们先看...".into()
                ),
            ]),
            (true, false)
        );
        let long_analysis = "我已经检查了你上传的日志和配置文件，发现在 OAuth 刷新阶段因为并发锁导致超时，建议拆分刷新队列并加入去重机制。".repeat(3);
        assert_eq!(
            evaluate_summary_readiness(&[("hi".into(), long_analysis)]),
            (true, true)
        );
    }

    #[test]
    fn clean_provisional_title_strips_markdown_urls_and_truncates_on_boundaries() {
        assert_eq!(
            clean_provisional_title("## - [修复登录](https://example.com) 的 `token` 刷新问题。")
                .as_deref(),
            Some("修复登录 的 token 刷新问题")
        );
        assert_eq!(
            clean_provisional_title("```rust\nlet x = 1;\n```\n帮我重构右侧栏的排版主题体系")
                .as_deref(),
            Some("帮我重构右侧栏的排版主题体系")
        );
        let long_en = clean_provisional_title(
            "Investigate why websocket reconnection drops pending approval prompts after sleep",
        )
        .unwrap();
        assert!(title_display_width(&long_en) <= PROVISIONAL_TITLE_MAX_COLS);
        assert!(long_en.ends_with('…'));
        assert!(
            !long_en.ends_with("reconn…"),
            "should break at word boundary: {long_en}"
        );

        let long_zh = clean_provisional_title(
            "请帮我全面检查整个项目里所有右侧栏组件的字体大小行高和颜色有没有走主题体系",
        )
        .unwrap();
        assert!(title_display_width(&long_zh) <= PROVISIONAL_TITLE_MAX_COLS);
        assert!(long_zh.ends_with('…'));
    }

    #[test]
    fn sanitize_generated_title_strips_think_tags_prefixes_quotes_and_rejects_junk() {
        assert_eq!(
            sanitize_generated_title(
                "<think>Let me summarize this.</think>\n标题：「修复深色输入框背景对比度」。",
                "Runtime"
            )
            .as_deref(),
            Some("修复深色输入框背景对比度")
        );
        assert_eq!(
            sanitize_generated_title("Title: \"Refactor Right Sidebar Typography\".", "Runtime")
                .as_deref(),
            Some("Refactor Right Sidebar Typography")
        );
        assert_eq!(sanitize_generated_title("Runtime session", "Runtime"), None);
        assert_eq!(sanitize_generated_title("New chat", "Runtime"), None);
        assert_eq!(sanitize_generated_title("?", "Runtime"), None);
        assert_eq!(
            sanitize_generated_title("I cannot generate a title for this.", "Runtime"),
            None
        );
    }

    #[test]
    fn from_persisted_distinguishes_legacy_titles_and_placeholders() {
        assert_eq!(
            TitleSource::from_persisted(None, "Runtime session", "Runtime"),
            TitleSource::Placeholder
        );
        assert_eq!(
            TitleSource::from_persisted(None, "Fix OAuth refresh", "Runtime"),
            TitleSource::AutoSummary
        );
        assert_eq!(
            TitleSource::from_persisted(Some("provisional"), "Fix OAuth refresh", "Runtime"),
            TitleSource::ProvisionalPrompt
        );
        assert_eq!(
            TitleSource::from_persisted(Some("custom"), "My pinned title", "Runtime"),
            TitleSource::UserCustom
        );
    }

    #[test]
    fn native_title_grace_window_is_external_only() {
        assert_eq!(native_title_grace_ms(Some("external")), 1_200);
        assert_eq!(native_title_grace_ms(Some("bundled")), 0);
        assert_eq!(native_title_grace_ms(None), 0);
    }
}
