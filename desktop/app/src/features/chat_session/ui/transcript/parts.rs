//! `TranscriptRow` and `AgentPartRenderer`: row wrapper, entrance motion, and
//! part-kind dispatch (user & assistant messages live in sibling modules).
use super::super::elements::{
    DisclosureFrame, MeasuredHeight, TIMELINE_LIVE_LANE_KEY_PREFIX, TurnTimelineProps,
    live_lane_key, turn_timeline_row,
};
use super::super::theme::AgentTheme;
use super::super::tool_group_presentation::AgentTranscriptRow;
use super::activity::STEP_BOTTOM;
use super::assistant_message::ANSWER_TOP;
use super::turn_header::TURN_LIVE_KIND;
use super::view::{CONTENT_INSET, PAD_BOTTOM, PAD_TOP, TranscriptModel, TranscriptView};
use crate::agent::contract::dto::Part;
use crate::features::chat_session::domain::activity_presentation::format_agent_duration;
use crate::features::chat_session::domain::turn_timeline::{
    TimelineLane, TurnTimelineInput, build_turn_timeline, format_timeline_duration,
};
use crate::localization::{Arg, t, tf};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// `desktop-agent-part-in`'s duration.
const ENTRANCE: std::time::Duration = std::time::Duration::from_millis(140);

/// Space between the boxes of an answer's text and the agent's work beside
/// it in one turn (steps, thinking), the same above the work and below it.
/// A text line carries ~4px of leading and a 26px step row ~6px, so this
/// reads as ~16px ink to ink: a paragraph meeting a code block.
const WORK_GAP: f32 = 6.;
/// Breathing space under a tool group that no answer text follows (the
/// live `Working` pulse, the next turn).
const TOOL_GROUP_TRAILING: f32 = 8.;

/// Rows that draw as quiet step lines: a tool group, or one step, thought or
/// plan on its own.
fn is_step_row(row: &AgentTranscriptRow) -> bool {
    row.tool_group
        || matches!(
            row.row.kind.as_str(),
            "reasoning" | "plan" | "tool" | "command" | "file-change"
        )
}

fn same_turn(a: &AgentTranscriptRow, b: &AgentTranscriptRow) -> bool {
    a.row.turn_id.is_some() && a.row.turn_id == b.row.turn_id
}

impl TranscriptModel {
    /// Whether the agent's reply carries on after row `index` in the same
    /// turn (a step, a thought, more text): the text there is one part of a
    /// reply, not a finished message, so it carries no Copy / time footer.
    pub(super) fn reply_continues_after(&self, index: usize) -> bool {
        let (Some(row), Some(next)) = (self.rows.get(index), self.rows.get(index + 1)) else {
            return false;
        };
        row.row.kind == "assistant"
            && same_turn(row, next)
            && (is_step_row(next) || next.row.kind == "assistant")
    }

    /// Whether answer text follows the step row `index` in the same turn.
    fn answer_follows_steps(&self, index: usize) -> bool {
        let (Some(row), Some(next)) = (self.rows.get(index), self.rows.get(index + 1)) else {
            return false;
        };
        is_step_row(row) && next.row.kind == "assistant" && same_turn(row, next)
    }

    /// Space under row `index` (its bottom padding): the semantic timeline
    /// gap, tuned to what sits on either side so text and the work between
    /// it keep one even rhythm.
    pub(super) fn row_gap(&self, index: usize) -> f32 {
        let Some(row) = self.rows.get(index) else {
            return 0.;
        };
        let raw_gap = self.gaps.get(index).copied().unwrap_or(0.);
        if self.answer_follows_steps(index) {
            // A lone step keeps its own bottom margin; a group has none.
            let own = if row.tool_group { 0. } else { STEP_BOTTOM };
            return (WORK_GAP - ANSWER_TOP - own).max(0.);
        }
        if self.reply_continues_after(index) {
            return WORK_GAP;
        }
        match row.row.kind.as_str() {
            "user" | "assistant" => (raw_gap - 14.).max(4.),
            _ if row.tool_group => raw_gap + TOOL_GROUP_TRAILING,
            _ => raw_gap,
        }
    }
}

impl TranscriptModel {
    /// Keep the list and selection indices native. A composed turn has one
    /// measured owner. Its constituent rows retain their stable keys.
    pub(super) fn turn_start(&self, index: usize) -> usize {
        if self.skin.turn_layout().is_none() {
            return index;
        }
        let Some(row) = self.rows.get(index) else {
            return index;
        };
        let mut start = index;
        while start > 0 && index - start < 64 && same_turn(row, &self.rows[start - 1]) {
            start -= 1;
        }
        start
    }
    /// Large turns keep native row virtualization. Bound lookups in both
    /// directions, including for a stream with thousands of tool updates.
    pub(super) fn composed_range(&self, index: usize) -> Option<std::ops::Range<usize>> {
        let row = self.rows.get(index)?;
        let start = self.turn_start(index);
        let mut end = index + 1;
        while end - start <= 64 && end < self.rows.len() && same_turn(row, &self.rows[end]) {
            end += 1;
        }
        (end - start <= 64).then_some(start..end)
    }
    pub(super) fn render_row(
        &mut self,
        index: usize,
        weak: &WeakEntity<TranscriptView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        use po_ui_templates::ui::Kind;
        let Some(layout) = self.skin.turn_layout().cloned() else {
            return self.native_row(index, false, weak, window, cx);
        };
        let Some(range) = self.composed_range(index) else {
            return self.native_row(index, false, weak, window, cx);
        };
        if range.start != index {
            return div().h(px(0.)).into_any_element();
        }
        let end = range.end;
        let mut users = vec![];
        let mut steps = vec![];
        let mut replies = vec![];
        for i in index..end {
            let element = self.native_row(i, true, weak, window, cx);
            match self.rows[i].row.kind.as_str() {
                "user" => users.push(element),
                "assistant" => replies.push(element),
                _ => steps.push(element),
            }
        }
        let turn = crate::features::ui_templates::draw_scene(&layout, None, |k| {
            let items = match k {
                Kind::User => &mut users,
                Kind::Assistant => &mut replies,
                Kind::Activity => &mut steps,
                _ => return None,
            };
            (!items.is_empty()).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .w_full()
                    .children(std::mem::take(items))
                    .into_any_element()
            })
        });
        div()
            .w_full()
            .min_w_0()
            .when(index == 0 && !self.compact_stream(), |d| d.pt(px(PAD_TOP)))
            .child(turn)
            .into_any_element()
    }
    fn compact_stream(&self) -> bool {
        self.skin
            .stream_style()
            .is_some_and(|s| s.compact == Some(true))
    }
    fn native_row(
        &mut self,
        index: usize,
        composed: bool,
        weak: &WeakEntity<TranscriptView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        #[cfg(test)]
        self.render_row_calls
            .set(self.render_row_calls.get().saturating_add(1));
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let last = index + 1 == self.row_signatures.len();
        let content_width =
            (self.scroll.width() - 2. * self.skin.gutter()).clamp(0., self.skin.width());
        let row_id = self
            .rows
            .get(index)
            .map_or_else(|| "live-tail".to_owned(), |row| row.row.id.clone());
        let (body, entrance, gap) = match self.rows.get(index).cloned() {
            Some(row) => {
                let parts: Vec<Arc<Part>> = row
                    .part_ids
                    .iter()
                    .filter_map(|id| self.parts.get(id).cloned())
                    .collect();
                let entrance = self.entrance(&row.row.id, &parts, window);
                let body = if row.row.kind == TURN_LIVE_KIND {
                    self.render_turn_timeline(
                        &row.row.id,
                        row.row.turn_id.as_deref(),
                        None,
                        false,
                        true,
                        weak,
                        window,
                        cx,
                    )
                } else {
                    match parts.first() {
                        None => div().into_any_element(),
                        Some(_) if row.tool_group => {
                            self.render_tool_group(index, &row.row.id, &parts, weak, window, cx)
                        }
                        Some(part) => self.render_part(
                            index,
                            &row.row.id,
                            part,
                            content_width,
                            weak,
                            window,
                            cx,
                        ),
                    }
                };
                let activity = self.skin.root(po_ui_templates::surface::Region::Activity);
                let body = if !matches!(row.row.kind.as_str(), "user" | "assistant")
                    && activity.paint != Default::default()
                {
                    activity
                        .paint
                        .apply(div().w_full().min_w_0(), false)
                        .child(body)
                        .into_any_element()
                } else {
                    body
                };
                (body, entrance, self.row_gap(index))
            }
            None => (self.render_live_tail(weak, cx), None, 0.),
        };
        let tail_padding = if self.rows.get(index).is_none() {
            8.
        } else {
            0.
        };
        let notice = (index == 0)
            .then(|| self.render_history_notice(&self.input.projection, &a, weak))
            .flatten();
        let entering = format!("agent-row-entering:{row_id}");
        let gap = if composed { 0. } else { gap };
        let row_element = div()
            .debug_selector(move || format!("agent-row:{row_id}"))
            .w_full()
            .min_w_0()
            .pl(px(self.skin.gutter()))
            .pr(px(self.skin.gutter()))
            .when(index == 0 && !composed && !self.compact_stream(), |d| {
                d.pt(px(PAD_TOP))
            })
            .children(notice)
            .pb(px(gap
                + tail_padding
                + if last && !self.compact_stream() {
                    PAD_BOTTOM
                } else {
                    0.
                }))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .max_w(px(self.skin.width()))
                    .mx_auto()
                    .when_some(entrance, |d, opacity| {
                        d.opacity(opacity).debug_selector(move || entering)
                    })
                    .child(body),
            )
            .into_any_element();
        self.selection.wrap_row(index, row_element)
    }

    /// `TranscriptRow`'s entrance: a row whose first part was never shown
    /// (and is not the user's prompt or a turn summary) fades in once,
    /// 140ms on `cubic-bezier(0.2, 0.75, 0.25, 1)`; its opacity while it does.
    fn entrance(&mut self, row_id: &str, parts: &[Arc<Part>], window: &mut Window) -> Option<f32> {
        let first = parts.first()?;
        if !self.seen_parts.contains(&first.id)
            && !matches!(first.kind.as_str(), "user" | "turn-summary")
            && !self.reduce_motion
        {
            self.entering.insert(
                row_id.to_owned(),
                crate::ui::motion::Timeline::start(ENTRANCE),
            );
        }
        self.seen_parts
            .extend(parts.iter().map(|part| part.id.clone()));
        let timeline = self.entering.get(row_id)?;
        if timeline.finished() {
            self.entering.remove(row_id);
            return None;
        }
        window.request_animation_frame();
        Some(crate::ui::motion::cubic_bezier(
            0.2,
            0.75,
            0.25,
            1.,
            timeline.time(),
        ))
    }

    /// `AgentPartRenderer`.
    #[allow(clippy::too_many_arguments)]
    fn render_part(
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
        match part.kind.as_str() {
            "user" => self.render_user_message(row_index, row_id, part, &a, palette, weak),
            "assistant" => self.render_assistant_message(
                row_index,
                row_id,
                part,
                content_width,
                weak,
                window,
                cx,
            ),
            "turn-summary" => self.render_turn_timeline(
                row_id,
                part.turn_id.as_deref(),
                part.duration_ms,
                part.completion_quality.as_deref() == Some("degraded"),
                false,
                weak,
                window,
                cx,
            ),
            "notification" | "usage" | "permission" | "question" => div().into_any_element(),
            "unknown" => self.render_unregistered(part, &a),
            kind if [
                "reasoning",
                "plan",
                "tool",
                "command",
                "file-change",
                "warning",
                "error",
                "system",
            ]
            .contains(&kind) =>
            {
                self.render_activity(row_index, row_id, part, false, false, weak, window, cx)
            }
            _ => self.render_unregistered(part, &a),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_turn_timeline(
        &mut self,
        row_id: &str,
        turn_id: Option<&str>,
        summary_duration_ms: Option<f64>,
        degraded: bool,
        live: bool,
        weak: &WeakEntity<TranscriptView>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let tid = turn_id.unwrap_or("");
        let turn = self
            .input
            .projection
            .turns
            .iter()
            .find(|t| t.id == tid)
            .map(|t| &**t);
        let turn_parts: Vec<Arc<Part>> = if tid.is_empty() {
            Vec::new()
        } else {
            self.parts
                .values()
                .filter(|p| p.turn_id.as_deref() == Some(tid))
                .cloned()
                .collect()
        };
        let now_ms = live.then(|| crate::clock::now_ms() as f64);
        let model = build_turn_timeline(TurnTimelineInput {
            turn_id: tid,
            turn,
            summary_duration_ms,
            degraded,
            live,
            now_ms,
            parts: &turn_parts,
        });
        let header_duration = if live {
            format_timeline_duration(model.total_ms)
        } else {
            format_agent_duration(summary_duration_ms.unwrap_or(model.total_ms))
        };
        let header_label = if live && !model.clock_known {
            // The machine has not said when this turn started: no number
            // rather than a clock that starts from nothing.
            t("agent.turn.working").to_owned()
        } else if live {
            tf(
                "agent.turn.workingFor",
                &[("duration", Arg::Text(header_duration))],
            )
        } else if degraded {
            tf(
                "agent.recovery.degraded.turnSummary",
                &[("duration", Arg::Text(header_duration))],
            )
        } else {
            tf(
                "agent.turn.workedFor",
                &[("duration", Arg::Text(header_duration))],
            )
        };
        let selector = format!("agent-turn-summary:{header_label}");
        let expanded = self.open_turn_timelines.contains(row_id);
        if live && !self.reduce_motion {
            // Redraw when the picture next changes, not on every display
            // frame: an open timeline's bars grow smoothly; folded, only
            // `Working for 12.3 s` moves.
            let wait = if expanded {
                Some(LIVE_TIMELINE_FRAME)
            } else {
                model.clock_known.then(|| live_label_change(model.total_ms))
            };
            if let Some(wait) = wait {
                let when = cx.background_executor().now() + wait;
                crate::ui::motion::redraw::redraw_at(when, window, cx);
            }
        }
        let table_mode = self.turn_timeline_table.contains(row_id);
        let disclosure_key = format!("turn-timeline:{row_id}");
        let disclosure = self.disclosures.frame(&disclosure_key, expanded);
        let card_height = self.disclosures.height_slot(&disclosure_key);

        let mut lane_disclosures: HashMap<TimelineLane, (DisclosureFrame, MeasuredHeight)> =
            HashMap::new();
        if live && expanded {
            let tags: Vec<u8> = model.lanes.iter().map(|l| l.lane.tag()).collect();
            if self.disclosures.observe_live_items(
                row_id,
                TIMELINE_LIVE_LANE_KEY_PREFIX,
                &tags,
                !self.reduce_motion,
            ) {
                window.request_animation_frame();
            }
            for lane in &model.lanes {
                let key = live_lane_key(row_id, lane.lane.tag());
                let frame = self.disclosures.frame(&key, true);
                if frame.animating {
                    let height = self.disclosures.height_slot(&key);
                    lane_disclosures.insert(lane.lane, (frame, height));
                }
            }
        }

        let weak_expand = weak.clone();
        let row_expand = row_id.to_owned();
        let on_toggle_expand = Rc::new(move |_: &mut Window, cx: &mut App| {
            let _ = weak_expand.update(cx, |s, cx| {
                {
                    let mut m = s.model.borrow_mut();
                    let now_open = if m.open_turn_timelines.remove(&row_expand) {
                        m.disclosures
                            .reset_live_items(&row_expand, TIMELINE_LIVE_LANE_KEY_PREFIX);
                        false
                    } else {
                        m.open_turn_timelines.insert(row_expand.clone());
                        true
                    };
                    let animate = !m.reduce_motion;
                    m.disclosures.set_target(
                        format!("turn-timeline:{row_expand}"),
                        &row_expand,
                        now_open,
                        animate,
                    );
                }
                s.splice_row(&row_expand, cx);
                cx.notify();
            });
        });

        let weak_table = weak.clone();
        let row_table = row_id.to_owned();
        let on_toggle_table = Rc::new(move |_: &mut Window, cx: &mut App| {
            let _ = weak_table.update(cx, |s, cx| {
                {
                    let mut m = s.model.borrow_mut();
                    if !m.turn_timeline_table.remove(&row_table) {
                        m.turn_timeline_table.insert(row_table.clone());
                    }
                }
                s.splice_row(&row_table, cx);
                cx.notify();
            });
        });

        use po_ui_templates::ui::{ActivityKind, ActivityStatus};
        let status = if model.live {
            ActivityStatus::Running
        } else {
            ActivityStatus::Completed
        };
        let layout = self
            .skin
            .activity
            .as_ref()
            .and_then(|views| views.get(ActivityKind::Timeline, status));
        turn_timeline_row(
            TurnTimelineProps {
                layout,
                row_id,
                header_label,
                selector,
                model: &model,
                expanded,
                disclosure,
                card_height,
                lane_disclosures: &lane_disclosures,
                table_mode,
                on_toggle_expand,
                on_toggle_table,
            },
            &a,
        )
    }

    fn render_unregistered(&self, part: &Part, a: &AgentTheme) -> AnyElement {
        let label = if part.event_type.is_some() {
            Some(part.label.clone())
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| {
                    t(&format!(
                        "agent.part.{}",
                        part.label_code.as_deref().unwrap_or("unsupported-event")
                    ))
                    .into()
                })
        } else {
            t("agent.part.update").into()
        };
        div()
            .px(px(CONTENT_INSET))
            .text_size(px(theme::ty().left.meta))
            .text_color(a.text_subtle)
            .child(label)
            .into_any_element()
    }
}

/// An open live timeline's pace: its bars grow a few pixels a second, so 30
/// pictures a second is smooth.
const LIVE_TIMELINE_FRAME: std::time::Duration = std::time::Duration::from_micros(33_333);

/// How long until a live turn's `Working for …` label next reads differently
/// (`format_timeline_duration` rounds to tenths of a second for the first
/// minute, then to whole seconds).
fn live_label_change(total_ms: f64) -> std::time::Duration {
    let ms = if total_ms.is_finite() {
        total_ms.max(0.)
    } else {
        0.
    };
    let wait = if ms < 60_000. {
        // …and the label turns into `1m 0s` at the minute.
        (100. - (ms + 50.) % 100.).min(60_000. - ms)
    } else {
        1_000. - (ms + 500.) % 1_000.
    };
    std::time::Duration::from_secs_f64(wait.max(1.) / 1000.)
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    /// The label is redrawn right when it changes, never in between.
    #[test]
    fn a_live_label_is_redrawn_when_it_changes() {
        for ms in [0., 1_234., 59_990., 61_200., 3_599_000.] {
            let wait = live_label_change(ms).as_secs_f64() * 1000.;
            let label = format_timeline_duration(ms);
            assert_eq!(format_timeline_duration(ms + wait - 2.), label, "{ms}");
            assert_ne!(format_timeline_duration(ms + wait + 1.), label, "{ms}");
        }
    }
}
