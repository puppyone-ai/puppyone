//! User prompt bubble renderer (`AgentMessagePart` for `part.kind == "user"`).
use super::super::markdown;
use super::super::theme::AgentTheme;
use super::super::elements::mention_chip;
use super::view::{TranscriptModel, TranscriptView};
use crate::agent::contract::dto::Part;
use crate::features::chat_session::domain::prompt_mentions::{
    PromptPart, is_agent_media_display, split_agent_prompt_mentions,
};
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::theme;
use crate::ui::components::PersonMark;
use crate::ui::rich_text::RichText;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};

impl TranscriptModel {
    /// `AgentMessagePart` for the user: right-aligned bubble that hugs short
    /// prompts and caps wide prompts at 82% of the chat column, with media
    /// references above the prompt and mentions inline.
    pub(super) fn render_user_message(
        &self,
        row_index: usize,
        row_id: &str,
        part: &Part,
        a: &AgentTheme,
        palette: theme::Theme,
        weak: &WeakEntity<TranscriptView>,
    ) -> AnyElement {
        let m = theme::ty();
        let references = part.references.clone().unwrap_or_default();
        let media: Vec<_> = references
            .iter()
            .filter(|r| is_agent_media_display(r))
            .cloned()
            .collect();
        let chat_origin = part
            .turn_id
            .as_deref()
            .and_then(|tid| self.input.chat_run_origins.get(tid));
        let text = if chat_origin.is_some() {
            strip_chat_origin_prefix(&part.text)
        } else {
            part.text.clone()
        };
        let mentions = part.prompt_mentions.clone().unwrap_or_default();
        let delivery = part
            .delivery_status
            .as_deref()
            .filter(|status| !["accepted", "dispatching"].contains(status))
            .map(|status| {
                t(match status {
                    "queued" => "agent.status.queued",
                    "outcome-unknown" => "agent.status.deliveryUnknown",
                    _ => "agent.status.notSent",
                })
                .to_string()
            });
        let segments = split_agent_prompt_mentions(&text, &mentions);
        let has_mentions = segments
            .iter()
            .any(|segment| matches!(segment, PromptPart::Mention { .. }));
        let lang = markdown::language(&text);
        let font = Font {
            family: crate::theme::sans().into(),
            fallbacks: Some(crate::ui::fonts::fallbacks_for(
                crate::typography::fonts::Category::Sans,
                Some(lang.as_ref()),
            )),
            ..Font::default()
        };
        let content_size = m.left.content;
        let line_height = content_size * 1.65;
        let body: AnyElement = if !has_mentions {
            // Plain text lives in a single bounded selectable block so GPUI's
            // line wrapper wraps long paths, spaces, CJK, and explicit newlines
            // inside the bubble width while participating in document selection.
            let text_el: AnyElement = if text.is_empty() {
                div().into_any_element()
            } else {
                RichText::plain(
                    SharedString::from(format!("user-msg:{}", part.id)),
                    text.clone(),
                    font,
                    content_size,
                    line_height,
                    a.text,
                    WhiteSpace::Normal,
                )
                .cache_width(self.scroll.width())
                .with_host(self.selection.clone(), row_index)
                .selection_color(palette.selection.into())
                .into_any_element()
            };
            div()
                .min_w_0()
                .max_w_full()
                .whitespace_normal()
                .child(text_el)
                .into_any_element()
        } else {
            let mut row = h_flex()
                .min_w_0()
                .max_w_full()
                .flex_wrap()
                .items_baseline()
                .gap_y(px(2.));
            for (seg_idx, segment) in segments.into_iter().enumerate() {
                row = match segment {
                    PromptPart::Text(piece) if !piece.is_empty() => row.child(
                        div().min_w_0().max_w_full().whitespace_normal().child(
                            RichText::plain(
                                SharedString::from(format!("user-msg:{}:{seg_idx}", part.id)),
                                piece,
                                font.clone(),
                                content_size,
                                line_height,
                                a.text,
                                WhiteSpace::Normal,
                            )
                            .cache_width(self.scroll.width())
                            .with_host(self.selection.clone(), row_index)
                            .join_before("")
                            .selection_color(palette.selection.into()),
                        ),
                    ),
                    PromptPart::Text(_) => row,
                    PromptPart::Mention { text, .. } => row.child(mention_chip(a, text, false)),
                };
            }
            row.into_any_element()
        };
        let selector = format!("agent-user-message:{}", part.id);
        let sender_name = part
            .sender_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let is_teammate = sender_name.is_some() && part.sender_is_self == Some(false);
        let handoff_line = part
            .handoff_by
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(|name| {
                let label = tf(
                    "cloud.agent.task.tookOverNotice",
                    &[("name", Arg::Text(bidi_isolate(name)))],
                );
                div()
                    .debug_selector(|| format!("agent-task-handoff:{}", part.id))
                    .w_full()
                    .pb(px(10.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(m.left.meta))
                            .line_height(px(m.right.meta_line_height))
                            .text_color(a.text_subtle)
                            .child(label),
                    )
            });
        let bubble = v_flex()
            .debug_selector(move || selector)
            .min_w_0()
            .max_w(relative(0.82))
            .overflow_hidden()
            .px(px(13.))
            .py(px(7.))
            .rounded(px(12.))
            .bg(if is_teammate {
                a.control_surface
            } else {
                a.user_message_surface
            })
            .when(is_teammate, |d| d.border_1().border_color(a.border_subtle))
            .when(!media.is_empty(), |d| {
                d.child(
                    h_flex()
                        .min_w_0()
                        .max_w_full()
                        .flex_wrap()
                        .gap(px(6.))
                        .mb(px(6.))
                        .children(media.iter().map(|reference| {
                            let selector = format!("agent-media:{}", reference.display_name);
                            div()
                                .debug_selector(move || selector)
                                .min_w_0()
                                .max_w_full()
                                .truncate()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(4.))
                                .border_1()
                                .border_color(a.border_subtle)
                                .text_size(px(m.left.meta))
                                .text_color(a.text_muted)
                                .child(reference.display_name.clone())
                        })),
                )
            })
            .when(!text.is_empty(), |d| {
                d.child(
                    div()
                        .min_w_0()
                        .max_w_full()
                        .text_size(px(m.left.content))
                        .line_height(px(m.left.content * 1.65))
                        .text_color(a.text)
                        .child(body),
                )
            })
            .children(delivery.map(|label| {
                let selector = format!("agent-delivery:{label}");
                div()
                    .debug_selector(move || selector)
                    .mt(px(4.))
                    .text_size(px(m.left.meta))
                    .line_height(px(m.right.meta_line_height))
                    .text_color(a.text_muted)
                    .child(label)
            }));
        let hover_group = SharedString::from(format!("agent-user-msg-group:{}", part.id));
        let timestamp_ms = self.message_timestamp_ms(part, false);
        let footer = self.render_message_footer(
            &part.id,
            row_id,
            &part.text,
            timestamp_ms,
            true,
            false,
            hover_group.clone(),
            a,
            palette,
            weak,
        );
        // Both your own messages and teammates' messages align right; messages
        // from a chat app carry a speaker avatar with the platform's logo badge
        // and "{name} (from {app})"; teammates carry a compact speaker badge.
        let message_row = if let Some(origin) = chat_origin {
            let asker = origin.asker_label.trim();
            let display_name = if asker.is_empty() {
                sender_name.unwrap_or("Someone")
            } else {
                asker
            };
            let tone = person_tone(display_name);
            let initial = display_name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "?".into());
            let label = tf(
                "native.chatApps.fromApp",
                &[
                    ("name", Arg::Text(bidi_isolate(display_name))),
                    ("app", Arg::Text(origin.app_name.clone())),
                ],
            );
            let origin_selector = format!("agent-user-chat-origin:{}", part.id);
            let platform_selector = format!(
                "agent-user-chat-platform:{}:{}",
                part.id, origin.platform_wire
            );
            let badge_size = 11.;
            let badge_scale = if origin.logo_fills { 1. } else { 0.72 };
            let avatar_with_badge = div()
                .relative()
                .size(px(18.))
                .flex_shrink_0()
                .child(PersonMark::new(tone, initial).side(18.))
                .child(
                    div()
                        .debug_selector(move || platform_selector)
                        .absolute()
                        .right(px(-3.))
                        .bottom(px(-2.))
                        .size(px(badge_size))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(palette.panel_raised)
                        .border_1()
                        .border_color(palette.panel)
                        .child(
                            img(origin.logo_asset)
                                .size(px(badge_size * badge_scale))
                                .flex_none(),
                        ),
                );
            let header = h_flex()
                .debug_selector(move || origin_selector)
                .items_center()
                .justify_end()
                .gap(px(6.))
                .mb(px(4.))
                .child(avatar_with_badge)
                .child(
                    div()
                        .text_size(px(m.left.meta))
                        .line_height(px(m.right.meta_line_height))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(a.text_muted)
                        .child(label),
                );
            let column = v_flex()
                .min_w_0()
                .max_w_full()
                .items_end()
                .child(header)
                .child(bubble);
            v_flex()
                .group(hover_group)
                .w_full()
                .min_w_0()
                .items_end()
                .child(column)
                .child(footer)
        } else if is_teammate {
            let name = sender_name.expect("is_teammate guarantees sender_name");
            let sender_key = part.sender_id.as_deref().unwrap_or(name);
            let tone = person_tone(sender_key);
            let initial = name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "?".into());
            let sender_selector = format!("agent-user-sender:{}", part.id);
            let header = h_flex()
                .debug_selector(move || sender_selector)
                .items_center()
                .justify_end()
                .gap(px(5.))
                .mb(px(4.))
                .child(PersonMark::new(tone, initial).side(16.))
                .child(
                    div()
                        .text_size(px(m.left.meta))
                        .line_height(px(m.right.meta_line_height))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(a.text_muted)
                        .child(name.to_owned()),
                );
            let column = v_flex()
                .min_w_0()
                .max_w_full()
                .items_end()
                .child(header)
                .child(bubble);
            v_flex()
                .group(hover_group)
                .w_full()
                .min_w_0()
                .items_end()
                .child(column)
                .child(footer)
        } else {
            v_flex()
                .group(hover_group)
                .w_full()
                .min_w_0()
                .items_end()
                .child(bubble)
                .child(footer)
        };
        if let Some(handoff) = handoff_line {
            v_flex()
                .w_full()
                .min_w_0()
                .child(handoff)
                .child(message_row)
                .into_any_element()
        } else {
            message_row.into_any_element()
        }
    }
}

/// Strips the backend gateway's `[Slack · #channel · Alex]\n` prefix line when
/// the speaker header already renders the platform badge and asker name.
fn strip_chat_origin_prefix(text: &str) -> String {
    if let Some((first, rest)) = text.split_once('\n')
        && first.starts_with('[')
        && first.ends_with(']')
        && first.contains(" · ")
        && !rest.trim().is_empty()
    {
        return rest.to_owned();
    }
    text.to_owned()
}

/// Deterministic tone index matching `crate::workspace::cloud::machines::mark_tone`
/// so teammate avatars match across sidebar, task header, and chat transcript.
fn person_tone(key: &str) -> usize {
    (key.chars()
        .fold(0u32, |hash, c| hash.wrapping_mul(31).wrapping_add(c as u32))
        % 6) as usize
}
