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
