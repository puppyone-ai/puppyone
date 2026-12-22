//! Assistant answer renderer (`AgentMessagePart` for `part.kind == "assistant"`):
//! unified streaming Markdown flow with progressive disclosure and terminal notices.
use super::super::markdown;
use super::super::theme::AgentTheme;
use super::view::{TranscriptEvent, TranscriptModel, TranscriptView, on_transcript_click};
use crate::agent::contract::dto::Part;
use crate::features::chat_session::domain::markdown_policy::initial_window_cow;
use crate::localization::t;
use crate::theme::visuals;
use crate::theme::{self, metric};
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use std::rc::Rc;

impl TranscriptModel {
    /// `AgentMessagePart` for the Agent: the answer stays in one unified
    /// Markdown flow during streaming and after completion so paragraph
    /// margins, list indents, fonts, and selection stay pixel-stable.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_assistant_message(
        &mut self,
        row_index: usize,
        row_id: &str,
        part: &Part,
        content_width: f32,
        weak: &WeakEntity<TranscriptView>,
        window: &mut Window,
        cx: &mut App,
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
            (std::borrow::Cow::Borrowed(text.as_str()), false)
        } else {
            initial_window_cow(&text)
        };
        // While the first streaming paragraph is still buffered or before the
        // first token arrives, collapse the entire placeholder row to 0px (no
        // `…`, no top padding, no reserved 26px footer) so no phantom gap opens
        // underneath the live status header.
        let body: &str = shown.as_ref();
        if body.is_empty() && part.terminal_state.is_none() {
            return div()
                .debug_selector(move || format!("agent-assistant-body:{id}"))
                .into_any_element();
        }
        // A stop before the first token replaces the waiting line. It has
        // neither an answer body nor a message footer.
        if body.is_empty() && part.terminal_state.as_deref() == Some("interrupted") {
            let label = t("agent.turn.status.interrupted").to_string();
            return div()
                .debug_selector(move || format!("agent-reply-state:{label}"))
                .h(px(super::super::elements::turn_status_height()))
                .px(px(visuals::chat().content_inset))
                .flex()
                .items_center()
                .text_size(px(m.left.meta))
                .text_color(a.text_muted)
                .child(t("agent.turn.status.interrupted"))
                .into_any_element();
        }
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
        let weak_file = weak.clone();
        let weak_url = weak.clone();
        let weak_scroll = weak.clone();
        let weak_copy = weak.clone();
        let row_for_copy = row_id.to_owned();
        let copied_key = self
            .copied_part
            .as_ref()
            .filter(|(_, copied_row)| copied_row == row_id)
            .map(|(copied_key, _)| copied_key.clone());
        let actions = markdown::RenderActions {
            workspace_root: self.input.workspace_root.clone(),
            media_source: self.input.media_source.clone(),
            on_open_file: Some(Rc::new(move |path, _, cx| {
                let _ = weak_file.update(cx, |_, cx| cx.emit(TranscriptEvent::OpenFile(path)));
            })),
            on_open_url: Some(Rc::new(move |url, _, cx| {
                let _ = weak_url.update(cx, |_, cx| cx.emit(TranscriptEvent::OpenUrl(url)));
            })),
            scroll_latch: Some(self.scroll_latch.clone()),
            on_horizontal_scroll: Some(Rc::new(move |window, cx| {
                let _ = weak_scroll.update(cx, |s, cx| s.notify_list(cx));
                window.refresh();
            })),
            copied_key,
            on_copy: Some(Rc::new(move |copy_key, _, cx| {
                let _ = weak_copy.update(cx, |s, cx| {
                    s.mark_part_copied(copy_key, row_for_copy.clone(), cx);
                });
            })),
        };
        let hover_group = SharedString::from(format!("agent-assistant-msg-group:{id}"));
        let timestamp_ms = self.message_timestamp_ms(part, true);
        // Only the text that ends the reply is a message with Copy and time;
        // text the agent says before it carries on working is one part of
        // that reply and reserves no footer.
        let footer = (!self.reply_continues_after(row_index)).then(|| {
            self.render_message_footer(
                &id,
                row_id,
                &part.text,
                timestamp_ms,
                false,
                streaming,
                hover_group.clone(),
                &a,
                palette,
                weak,
            )
        });
        let reveal_now_ms = self.sample_reveal_clock_ms(0);
        let selection = self.selection.clone();
        let reduce_motion = self.reduce_motion;
        use po_ui_templates::surface::Region;
        let inset = f32::from(
            self.skin
                .root(Region::AssistantMessage)
                .paint
                .horizontal_inset(),
        );
        let md_width = (content_width - 2. * visuals::chat().content_inset - inset).max(1.);
        let unfold = (!reduce_motion && !body.is_empty())
            .then(|| self.unfold_states.get(&id).cloned())
            .flatten();
        let veil_color = (!self.skin.has_background(Region::Layout)
            && !self.skin.has_background(Region::Workbench)
            && self
                .skin
                .root(Region::AssistantMessage)
                .paint
                .background
                .is_none()
            && self.skin.root(Region::Markdown).paint.background.is_none())
        .then_some(a.canvas);
        let markdown_body = (!body.is_empty()).then(|| {
            let reveal = if !reduce_motion && !text.is_empty() {
                self.reveal_states.get_mut(&id)
            } else {
                None
            };
            let rendered = markdown::render_in_transcript(
                self.skin.root(Region::Markdown),
                body,
                palette,
                &id,
                row_index,
                md_width,
                streaming,
                Some(language.as_ref()),
                selection,
                reveal,
                reveal_now_ms,
                actions,
                window,
                cx,
            );
            if let Some(unfold) = unfold {
                unfold.borrow_mut().observe_content(md_width, body.len());
                super::unfold::stream_unfold(rendered.into_any_element(), unfold, veil_color)
            } else {
                rendered.into_any_element()
            }
        });
        let body = div()
            .relative()
            .w_full()
            .pt(px(visuals::chat().answer_top))
            .child(
                div()
                    .debug_selector({
                        let selector = format!("agent-assistant-body:{id}");
                        move || selector
                    })
                    .px(px(visuals::chat().content_inset))
                    .children(markdown_body),
            )
            .children(terminal.map(|(state, label)| {
                let selector = format!("agent-reply-state:{label}");
                div()
                    .debug_selector(move || selector)
                    .px(px(visuals::chat().content_inset))
                    .mt(px(visuals::spacing().tight))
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
                    div().px(px(visuals::chat().content_inset)).flex().child(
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
                            .mt(px(visuals::spacing().normal))
                            .h(px(theme::control()))
                            .px(px(visuals::spacing().field))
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
                            .on_click(on_transcript_click(weak, move |s, _, _, cx| {
                                {
                                    let mut m = s.model.borrow_mut();
                                    m.unfold_states.remove(&answer);
                                    if !m.full_answers.remove(&answer) {
                                        m.full_answers.insert(answer.clone());
                                    }
                                }
                                s.splice_row(&row, cx);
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
                        .px(px(visuals::spacing().section))
                        .text_size(px(m.left.meta))
                        .text_color(a.text_muted)
                        .child(t("agent.message.partial")),
                )
            })
            .into_any_element();
        let identity = if self.input.runtime_label.is_empty() {
            t("agent.name")
        } else {
            self.input.runtime_label.as_str()
        };
        self.message_layout(
            Region::AssistantMessage,
            hover_group,
            body,
            footer.unwrap_or_default(),
            identity,
            streaming,
        )
    }
}
