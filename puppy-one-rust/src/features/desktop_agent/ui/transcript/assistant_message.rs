//! Assistant answer renderer (`AgentMessagePart` for `part.kind == "assistant"`):
//! unified streaming Markdown flow with progressive disclosure and terminal notices.
use super::super::agent_markdown;
use super::super::agent_markdown_policy::initial_window;
use super::super::agent_theme::AgentTheme;
use super::view::{CONTENT_INSET, TranscriptView};
use crate::agent::contract::dto::Part;
use crate::localization::t;
use crate::theme::{self, metric};
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};

impl TranscriptView {
    /// `AgentMessagePart` for the Agent: the answer stays in one unified
    /// Markdown flow during streaming and after completion so paragraph
    /// margins, list indents, fonts, and selection stay pixel-stable.
    pub(super) fn render_assistant_message(
        &mut self,
        row_index: usize,
        row_id: &str,
        part: &Part,
        content_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();
        let streaming = part.streaming;
        let id = part.id.clone();
        let text = self.presented_text(&id, &part.text, streaming);
        // `createInitialAgentMarkdownWindow`: a long answer shows its first
        // window until it is opened in full.
        let full = self.full_answers.contains(&id);
        let (shown, truncated) = if full {
            (text.clone(), false)
        } else {
            initial_window(&text)
        };
        let body = if text.is_empty() && streaming {
            "…".to_string()
        } else {
            shown
        };
        let language = self.resolved_language(&id, &part.text);
        let terminal = part
            .terminal_state
            .as_deref()
            .filter(|state| *state != "completed")
            .map(|state| {
                (
                    state.to_string(),
                    t(&format!("agent.turn.status.{state}")).to_string(),
                )
            });
        div()
            .relative()
            .w_full()
            .pt(px(2.))
            .child(div().px(px(CONTENT_INSET)).when(!body.is_empty(), |d| {
                d.child(agent_markdown::render_in_transcript(
                    &body,
                    palette,
                    &id,
                    row_index,
                    content_width - 2. * CONTENT_INSET,
                    streaming,
                    Some(language.as_ref()),
                    self.selection.clone(),
                    window,
                    cx,
                ))
            }))
            .children(terminal.map(|(state, label)| {
                let selector = format!("agent-reply-state:{label}");
                div()
                    .debug_selector(move || selector)
                    .px(px(CONTENT_INSET))
                    .mt(px(4.))
                    .text_size(px(m.left.meta))
                    .text_color(if state == "failed" {
                        palette.danger
                    } else {
                        a.text_muted
                    })
                    .child(label)
            }))
            .when(full || truncated, |d| {
                // `.desktop-agent-markdown-disclosure`.
                let row = row_id.to_owned();
                let answer = id.clone();
                d.child(
                    div().px(px(CONTENT_INSET)).flex().child(
                        div()
                            .id(SharedString::from(format!("agent-md-disclosure-{id}")))
                            .debug_selector(move || {
                                let key = if full {
                                    "agent.markdown.collapse"
                                } else {
                                    "agent.markdown.showFull"
                                };
                                format!("agent-md-disclosure:{}", t(key))
                            })
                            .mt(px(8.))
                            .h(px(theme::control()))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .flex_none()
                            .border_1()
                            .border_color(a.border_subtle)
                            .rounded(px(metric::CONTROL_RADIUS))
                            .bg(a.control_surface)
                            .text_size(px(m.left.content))
                            .text_color(a.text_muted)
                            .cursor(theme::clickable_cursor())
                            .hover(move |s| {
                                s.border_color(palette.border_strong)
                                    .bg(palette.hover)
                                    .text_color(palette.text)
                            })
                            .on_click(cx.listener(move |s, _, _, cx| {
                                if !s.full_answers.remove(&answer) {
                                    s.full_answers.insert(answer.clone());
                                }
                                s.splice_row(&row);
                                cx.notify();
                            }))
                            .child(t(if full {
                                "agent.markdown.collapse"
                            } else {
                                "agent.markdown.showFull"
                            })),
                    ),
                )
            })
            .when(part.truncated == Some(true), |d| {
                d.child(
                    div()
                        .debug_selector(|| "agent-reply-partial".into())
                        .px(px(12.))
                        .text_size(px(m.left.meta))
                        .text_color(a.text_muted)
                        .child(t("agent.message.partial")),
                )
            })
            .into_any_element()
    }
}
