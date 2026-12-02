//! User prompt bubble renderer (`AgentMessagePart` for `part.kind == "user"`).
use super::super::agent_markdown;
use super::super::agent_theme::AgentTheme;
use super::super::elements::mention_chip;
use super::view::TranscriptView;
use crate::agent::contract::dto::Part;
use crate::features::desktop_agent::domain::agent_prompt_mentions::{
    PromptPart, is_agent_media_display, split_agent_prompt_mentions,
};
use crate::localization::t;
use crate::theme::{self, metric};
use crate::ui::rich_text::RichText;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};

impl TranscriptView {
    /// `AgentMessagePart` for the user: right-aligned bubble that hugs short
    /// prompts and caps wide prompts at 82% of the chat column, with media
    /// references above the prompt and mentions inline.
    pub(super) fn render_user_message(
        &self,
        row_index: usize,
        part: &Part,
        a: &AgentTheme,
        palette: theme::Theme,
    ) -> AnyElement {
        let m = theme::ty();
        let references = part.references.clone().unwrap_or_default();
        let media: Vec<_> = references
            .iter()
            .filter(|r| is_agent_media_display(r))
            .cloned()
            .collect();
        let text = part.text.clone();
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
        let lang = agent_markdown::language(&text);
        let font = Font {
            family: crate::theme::sans().into(),
            fallbacks: Some(crate::ui::fonts::fallbacks_for(
                crate::typography::fonts::Category::Sans,
                Some(lang.as_ref()),
            )),
            ..Font::default()
        };
        let content_size = m.left.content;
        let line_height = content_size * 1.6;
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
        let bubble = v_flex()
            .debug_selector(move || selector)
            .min_w_0()
            .max_w(relative(0.82))
            .overflow_hidden()
            .px(px(12.))
            .py(px(8.))
            .rounded(px(metric::CARD_RADIUS))
            .bg(if is_teammate {
                a.control_surface
            } else {
                a.user_message_surface
            })
            .when(is_teammate, |d| {
                d.border_1().border_color(a.border_subtle)
            })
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
                        .line_height(px(m.left.content * 1.6))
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
        if let Some(name) = sender_name {
            let sender_key = part.sender_id.as_deref().unwrap_or(name);
            let tint = sender_tint(sender_key, &palette);
            let initial = name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "?".into());
            let label = if part.sender_is_self == Some(true) {
                t("cloud.agent.sender.you").to_string()
            } else {
                name.to_owned()
            };
            let sender_selector = format!("agent-user-sender:{}", part.id);
            let header = h_flex()
                .debug_selector(move || sender_selector)
                .items_center()
                .gap(px(6.))
                .mb(px(4.))
                .when(!is_teammate, |d| d.justify_end())
                .when(is_teammate, |d| {
                    d.child(
                        div()
                            .size(px(16.))
                            .rounded_full()
                            .bg(theme::alpha(tint, 0.18))
                            .border_1()
                            .border_color(theme::alpha(tint, 0.36))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tint)
                            .child(initial),
                    )
                })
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
                .when(is_teammate, |d| d.items_start())
                .when(!is_teammate, |d| d.items_end())
                .child(header)
                .child(bubble);
            return div()
                .w_full()
                .min_w_0()
                .flex()
                .when(is_teammate, |d| d.justify_start())
                .when(!is_teammate, |d| d.justify_end())
                .child(column)
                .into_any_element();
        }
        div()
            .w_full()
            .min_w_0()
            .flex()
            .justify_end()
            .child(bubble)
            .into_any_element()
    }
}

/// Deterministic muted badge accent for a teammate's speaker identity,
/// strictly derived from the active [`theme::Theme`] semantic palette.
fn sender_tint(key: &str, palette: &theme::Theme) -> Rgba {
    let choices = [
        palette.accent,
        palette.success,
        palette.warning,
        palette.danger,
        palette.muted,
    ];
    let hash = blake3::hash(key.as_bytes());
    let idx = (hash.as_bytes()[0] as usize) % choices.len();
    choices[idx]
}
