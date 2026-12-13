//! Reserved hover-revealed footer bar beneath each user message and AI reply:
//! always occupies fixed height (zero layout jump on hover or stream finish),
//! hidden at rest, revealed when hovering the message or briefly after copying,
//! showing Copy (raw source text/Markdown) and the localized message timestamp.
use super::super::theme::AgentTheme;
use super::view::{CONTENT_INSET, TranscriptModel, TranscriptView, on_transcript_click};
use crate::agent::contract::dto::Part;
use crate::localization::t;
use crate::theme;
use crate::ui::components::Icon;
use gpui::{prelude::*, *};
use gpui_kit::{base::h_flex, component::Sizable as _};
use std::time::Duration;

/// Fixed height of the reserved message action/timestamp strip beneath every
/// user bubble and AI reply.
pub(super) const MESSAGE_FOOTER_HEIGHT: f32 = 22.;
/// Vertical gap between the message body/bubble and its reserved footer strip.
pub(super) const MESSAGE_FOOTER_TOP_GAP: f32 = 4.;
/// Duration the `Copied` checkmark feedback stays visible after clicking Copy.
const COPIED_FEEDBACK_DURATION: Duration = Duration::from_millis(1600);

/// Formats an epoch-millisecond timestamp using OS-native regional formatting:
/// clock time only for today (`2:37 PM` / `14:37`), or month+day+time for
/// earlier days (`Dec 3, 2:37 PM` / `12月3日 14:37`).
pub(super) fn format_message_time(unix_ms: f64) -> Option<String> {
    if !unix_ms.is_finite() || unix_ms <= 0. {
        return None;
    }
    let ms = unix_ms.round() as i64;
    let formatted = format_message_time_at(ms, chrono::Local::now().timestamp_millis());
    (!formatted.is_empty()).then_some(formatted)
}

fn format_message_time_at(unix_ms: i64, now_ms: i64) -> String {
    use chrono::{Local, TimeZone};
    let (Some(time), Some(now)) = (
        Local.timestamp_millis_opt(unix_ms).single(),
        Local.timestamp_millis_opt(now_ms).single(),
    ) else {
        return String::new();
    };
    if time.date_naive() == now.date_naive() {
        crate::platform::locale_format::compact_date_at(unix_ms, now_ms)
    } else {
        crate::platform::locale_format::month_day_time(unix_ms)
    }
}

impl TranscriptView {
    /// Shows brief `check` feedback on `part_id`'s copy button and clears it
    /// automatically after [`COPIED_FEEDBACK_DURATION`].
    pub(super) fn mark_part_copied(
        &mut self,
        part_id: String,
        row_id: String,
        cx: &mut Context<Self>,
    ) {
        let prev_row = self
            .model
            .borrow_mut()
            .copied_part
            .replace((part_id.clone(), row_id.clone()))
            .map(|(_, prev)| prev);
        if let Some(prev) = prev_row.filter(|prev| prev != &row_id) {
            self.splice_row(&prev, cx);
        }
        self.splice_row(&row_id, cx);
        cx.notify();
        self.copied_reset = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(COPIED_FEEDBACK_DURATION)
                .await;
            let _ = this.update(cx, |s, cx| {
                let cleared = {
                    let mut m = s.model.borrow_mut();
                    if m.copied_part.as_ref().is_some_and(|(id, _)| id == &part_id) {
                        m.copied_part = None;
                        true
                    } else {
                        false
                    }
                };
                if cleared {
                    s.splice_row(&row_id, cx);
                    cx.notify();
                }
            });
        }));
    }
}

#[derive(Default)]
pub(super) struct MessageActions {
    pub bar: Option<AnyElement>,
    pub copy: Option<AnyElement>,
    pub timestamp: Option<AnyElement>,
}

impl TranscriptModel {
    /// Resolves the best available wall-clock timestamp (epoch ms) for a user
    /// or assistant message part.
    pub(super) fn message_timestamp_ms(&self, part: &Part, is_assistant: bool) -> Option<f64> {
        let positive = |v: Option<f64>| v.filter(|ms| ms.is_finite() && *ms > 0.);
        if let Some(ms) = positive(part.created_at_ms) {
            return Some(ms);
        }
        if is_assistant {
            if let Some(ms) = positive(part.detail.view().finite("completedAtMs")) {
                return Some(ms);
            }
            if let Some(tid) = part.turn_id.as_deref()
                && let Some(turn) = self.input.projection.turns.iter().find(|t| t.id == tid)
                && let Some(started) = positive(turn.started_at_ms)
            {
                let duration = turn
                    .duration_ms
                    .filter(|d| d.is_finite() && *d >= 0.)
                    .unwrap_or(0.);
                return Some(started + duration);
            }
            positive(part.detail.view().finite("startedAtMs"))
        } else {
            if let Some(ms) = positive(part.detail.view().finite("startedAtMs")) {
                return Some(ms);
            }
            if let Some(tid) = part.turn_id.as_deref()
                && let Some(turn) = self.input.projection.turns.iter().find(|t| t.id == tid)
                && let Some(started) = positive(turn.started_at_ms)
            {
                return Some(started);
            }
            positive(self.pending_times.get(&part.id).copied())
        }
    }

    /// Renders the fixed-height reserved footer row beneath a user prompt or
    /// AI reply. Always reserves [`MESSAGE_FOOTER_HEIGHT`] so hovering or
    /// finishing a stream never shifts transcript geometry.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_message_footer(
        &self,
        part_id: &str,
        row_id: &str,
        raw_text: &str,
        timestamp_ms: Option<f64>,
        align_right: bool,
        suppress_content: bool,
        group: SharedString,
        a: &AgentTheme,
        palette: theme::Theme,
        weak: &WeakEntity<TranscriptView>,
    ) -> MessageActions {
        use po_ui_templates::surface::{Region, Slot};
        let layout = self.skin.root(if align_right {
            Region::UserMessage
        } else {
            Region::AssistantMessage
        });
        let copy_node = layout.find(Slot::Copy);
        let role = if align_right { "user" } else { "assistant" };
        let footer_selector = format!("agent-{role}-footer:{part_id}");
        if suppress_content {
            if let Some(button) = copy_node {
                // Reserve the eventual button height. Partial output cannot be copied.
                return MessageActions {
                    copy: Some(
                        div()
                            .h(px(button
                                .paint
                                .height_px()
                                .map(f32::from)
                                .unwrap_or(MESSAGE_FOOTER_HEIGHT)))
                            .into_any_element(),
                    ),
                    ..Default::default()
                };
            }
            return MessageActions {
                bar: Some(
                    div()
                        .debug_selector(move || footer_selector)
                        .w_full()
                        .mt(px(MESSAGE_FOOTER_TOP_GAP))
                        .h(px(MESSAGE_FOOTER_HEIGHT))
                        .into_any_element(),
                ),
                ..Default::default()
            };
        }
        let m = theme::ty();
        let copied = self
            .copied_part
            .as_ref()
            .is_some_and(|(id, _)| id == part_id);
        let time_label = timestamp_ms.and_then(format_message_time);

        let time_el = time_label.map(|label| {
            let selector = format!("agent-{role}-timestamp:{part_id}");
            let time = div()
                .debug_selector(move || selector)
                .flex_none()
                .text_size(px(m.left.meta))
                .line_height(px(16.))
                .text_color(a.text_subtle);
            time.when_some(layout.find(Slot::Timestamp), |d, n| n.paint.apply(d, true))
                .child(label)
                .into_any_element()
        });

        let copy_el = (!raw_text.is_empty()).then(|| {
            let btn_id = SharedString::from(format!("agent-{role}-copy-btn-{part_id}"));
            let btn_group = SharedString::from(format!("agent-{role}-copy-group-{part_id}"));
            let copy_selector = format!("agent-{role}-copy:{part_id}");
            let copy_text = raw_text.to_owned();
            let part_owned = part_id.to_owned();
            let row_owned = row_id.to_owned();
            let hover_bg = a.row_hover;
            let icon = if copied {
                Icon::new("check")
                    .with_size(px(13.))
                    .stroke(2.0)
                    .color(palette.success)
            } else {
                Icon::new("copy")
                    .with_size(px(13.))
                    .stroke(1.7)
                    .color(
                        copy_node
                            .and_then(|n| n.paint.ink())
                            .map(rgba)
                            .unwrap_or(a.text_subtle),
                    )
                    .group_hover_color(btn_group.clone(), a.text_muted)
            };
            let tip = t(if copied {
                "agent.message.copied"
            } else {
                "agent.message.copy"
            });
            gpui_kit::base::Button::new(btn_id)
                .focusable(false)
                .accessibility_label(tip)
                .debug_selector(move || copy_selector)
                .group(btn_group)
                .size(px(MESSAGE_FOOTER_HEIGHT))
                .when(!align_right && copy_node.is_none(), |d| d.ml(px(-4.)))
                .rounded(px(6.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .cursor(theme::clickable_cursor())
                .when_some(copy_node, |d, n| n.paint.apply(d, true))
                .hover(move |s| s.bg(hover_bg))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(on_transcript_click(weak, move |s, _, _, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                    s.mark_part_copied(part_owned.clone(), row_owned.clone(), cx);
                }))
                .child(icon)
                .into_any_element()
        });

        if copy_node.is_some() {
            return MessageActions {
                bar: None,
                copy: copy_el,
                timestamp: time_el,
            };
        }
        let mut bar = h_flex()
            .debug_selector(move || footer_selector)
            .w_full()
            .mt(px(MESSAGE_FOOTER_TOP_GAP))
            .h(px(MESSAGE_FOOTER_HEIGHT))
            .items_center()
            .gap(px(6.))
            .when(!copied, |d| {
                d.opacity(0.).group_hover(group, |s| s.opacity(1.))
            });

        if align_right {
            bar = bar
                .justify_end()
                .pr(px(2.))
                .children(time_el)
                .children(copy_el);
        } else {
            bar = bar
                .justify_start()
                .px(px(CONTENT_INSET))
                .children(copy_el)
                .children(time_el);
        }

        MessageActions {
            bar: Some(bar.into_any_element()),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::format_message_time_at;
    use chrono::{Local, TimeZone};

    #[test]
    fn message_timestamp_shows_time_today_and_date_with_time_for_earlier_days() {
        let now = Local
            .with_ymd_and_hms(2026, 12, 4, 15, 0, 0)
            .single()
            .expect("local time")
            .timestamp_millis();
        let same_day = Local
            .with_ymd_and_hms(2026, 12, 4, 14, 37, 0)
            .single()
            .expect("local time")
            .timestamp_millis();
        let earlier = Local
            .with_ymd_and_hms(2026, 12, 3, 14, 37, 0)
            .single()
            .expect("local time")
            .timestamp_millis();

        let today_text = format_message_time_at(same_day, now);
        let earlier_text = format_message_time_at(earlier, now);
        assert!(
            today_text.contains("37"),
            "same-day timestamp should carry minute: {today_text:?}"
        );
        assert!(
            earlier_text.contains("37") && earlier_text.len() > today_text.len(),
            "earlier-day timestamp should include date alongside time: {earlier_text:?} vs {today_text:?}"
        );
    }
}
