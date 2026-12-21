//! `TranscriptRow` and `AgentPartRenderer`: row wrapper, entrance motion, and
//! part-kind dispatch (user & assistant messages live in sibling modules).
use super::super::elements::{
    DisclosureFrame, MeasuredHeight, TIMELINE_LIVE_LANE_KEY_PREFIX, TurnTimelineProps,
    live_lane_key, turn_status_height, turn_timeline_row,
};
use super::super::theme::AgentTheme;
use super::super::tool_group_presentation::AgentTranscriptRow;
use crate::theme::visuals;

use super::turn_header::TURN_LIVE_KIND;
use super::view::{TranscriptModel, TranscriptView};
use crate::agent::contract::dto::Part;
use crate::features::chat_session::domain::activity_presentation::format_agent_duration;
use crate::features::chat_session::domain::turn_timeline::{
    TimelineLane, TurnTimelineInput, build_turn_timeline,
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
/// A text line carries ~5px of leading and a 26px step row ~6.5px, so this
/// reads as ~27.5pt ink to ink (~31px at 1.12x), sitting cleanly above a
/// paragraph break to match Codex's process-summary cadence.
const WORK_GAP: f32 = 16.;
/// Bottom padding under a user bubble when its own reply follows in the same
/// turn (below the reserved 26pt footer -> ~39pt visual gap).
const SAME_TURN_PROMPT_GAP: f32 = 6.;
/// Bottom padding after a finished turn with a reserved 26pt footer before
/// the next turn's user bubble (~59pt visual gap, clearly wider than same-turn
/// prompt-to-answer spacing so each Q&A pair groups visually).
const CROSS_TURN_AFTER_FOOTER_GAP: f32 = 28.;
/// Bottom padding after a finished turn ending in a step/tool row (no footer)
/// before the next turn's user bubble (~55pt visual gap).
const CROSS_TURN_AFTER_WORK_GAP: f32 = 48.;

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

    /// Whether row `index + 1` opens a new conversation turn.
    fn is_new_turn_after(&self, index: usize) -> bool {
        let (Some(row), Some(next)) = (self.rows.get(index), self.rows.get(index + 1)) else {
            return false;
        };
        if next.row.kind == "user" {
            return true;
        }
        if row.row.turn_id == next.row.turn_id {
            return false;
        }
        row.row.turn_id.is_some() || next.row.turn_id.is_some()
    }

    /// The empty slot stays collapsed while a stop is awaiting confirmation.
    pub(super) fn is_empty_assistant(&self, index: usize) -> bool {
        let Some(row) = self.rows.get(index) else {
            return false;
        };
        if row.row.kind != "assistant" || row.tool_group {
            return false;
        }
        let Some(part) = row.part_ids.first().and_then(|id| self.parts.get(id)) else {
            return false;
        };
        part.terminal_state.is_none()
            && (part.text.is_empty()
                || (part.streaming && self.stream_text.get(&part.id).is_some_and(String::is_empty)))
    }

    /// Space under row `index` (its bottom padding): the semantic timeline
    /// gap, tuned to what sits on either side so text, work, same-turn Q&A,
    /// and cross-turn breaks form a clear visual gradient.
    pub(super) fn row_gap(&self, index: usize) -> f32 {
        let Some(row) = self.rows.get(index) else {
            return 0.;
        };
        if self.is_empty_assistant(index) {
            return 0.;
        }
        if row.row.kind == "assistant"
            && row
                .part_ids
                .first()
                .and_then(|id| self.parts.get(id))
                .is_some_and(|part| {
                    part.text.is_empty() && part.terminal_state.as_deref() == Some("interrupted")
                })
            && !self.is_new_turn_after(index)
        {
            return super::transcript_layout::AGENT_TIMELINE_SPACING.work_handoff as f32;
        }
        let raw_gap = self.gaps.get(index).copied().unwrap_or(0.);
        if self.answer_follows_steps(index) {
            // A lone step keeps its own bottom margin; a group has none.
            let own = if row.tool_group {
                0.
            } else {
                visuals::tools().step_bottom
            };
            return (WORK_GAP - visuals::chat().answer_top - own).max(0.);
        }
        if self.reply_continues_after(index) {
            return WORK_GAP;
        }
        if self.is_new_turn_after(index) {
            return match row.row.kind.as_str() {
                "user" | "assistant" => CROSS_TURN_AFTER_FOOTER_GAP,
                _ if is_step_row(row) => CROSS_TURN_AFTER_WORK_GAP,
                _ => raw_gap + 16.,
            };
        }
        match row.row.kind.as_str() {
            "user" => SAME_TURN_PROMPT_GAP,
            "assistant" => (raw_gap - 14.).max(4.),
            _ if row.tool_group => raw_gap + visuals::tools().group_trailing,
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
            .when(index == 0 && !self.compact_stream(), |d| {
                d.pt(px(visuals::chat().top))
            })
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
                let entrance = if row.tool_group {
                    None
                } else {
                    self.entrance(&row.row.id, &parts, window)
                };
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
        let handoff = super::transcript_layout::AGENT_TIMELINE_SPACING.work_handoff as f32;
        let tail_padding = if self.rows.get(index).is_none() {
            handoff
        } else {
            0.
        };
        let notice = (index == 0)
            .then(|| self.render_history_notice(&self.input.projection, &a, weak))
            .flatten();
        let entering = format!("agent-row-entering:{row_id}");
        let gap = if composed { 0. } else { gap };
        let reserve_status = last
            && self.rows.get(index).is_some_and(|row| {
                row.row.kind == "assistant"
                    && row.row.turn_id.as_deref() == self.input.projection.running_turn()
                    && row.part_ids.first().is_some_and(|id| {
                        self.stream_text.get(id).is_some_and(|text| !text.is_empty())
                    })
            });
        let row_element = div()
            .debug_selector(move || format!("agent-row:{row_id}"))
            .w_full()
            .min_w_0()
            .pl(px(self.skin.gutter()))
            .pr(px(self.skin.gutter()))
            .when(index == 0 && !composed && !self.compact_stream(), |d| {
                d.pt(px(visuals::chat().top))
            })
            .children(notice)
            .pb(px(gap
                + tail_padding
                + if last && !self.compact_stream() {
                    visuals::chat().bottom
                } else {
                    0.
                }))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .max_w(px(self.skin.width()))
                    .mx_auto()
                    // The first paragraph unfolds from zero. Reserve the waiting
                    // line until the reply fills it, including each row's own gap.
                    .when(reserve_status, |d| {
                        d.min_h(px((turn_status_height() + handoff - gap).max(0.)))
                    })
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
        let active_ms = if live {
            super::live_tail::agent_run_active_elapsed_ms(turn, crate::clock::now_ms())
                .map(|ms| ms as f64)
                .unwrap_or(model.total_ms)
        } else {
            summary_duration_ms.unwrap_or(model.total_ms)
        };
        let header_label = if live && self.input.projection.presentation.as_ref().is_some_and(|p| p.stopping) {
            crate::localization::t("agent.composer.stopping").to_owned()
        } else if live {
            let status_key = match super::live_tail::agent_run_status_code(
                &self.input.projection,
                true,
            ) {
                Some(super::live_tail::RunStatus::Thinking) => "agent.activity.thinking",
                _ => "agent.activity.working",
            };
            format_live_header_label(status_key, model.clock_known, active_ms)
        } else if degraded {
            tf(
                "agent.recovery.degraded.turnSummary",
                &[("duration", Arg::Text(format_agent_duration(active_ms)))],
            )
        } else {
            tf(
                "agent.turn.workedFor",
                &[("duration", Arg::Text(format_agent_duration(active_ms)))],
            )
        };
        let selector = format!("agent-turn-summary:{header_label}");
        let expanded = self.open_turn_timelines.contains(row_id);
        if live && !self.reduce_motion {
            // Redraw when the picture next changes, not on every display
            // frame: an open timeline's bars grow smoothly; folded, the label
            // only ticks on whole seconds once past the 5s threshold.
            let wait = if expanded {
                Some(LIVE_TIMELINE_FRAME)
            } else {
                model.clock_known.then(|| live_label_change(active_ms))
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
            .px(px(visuals::chat().content_inset))
            .text_size(px(theme::ty().left.meta))
            .text_color(a.text_subtle)
            .child(label)
            .into_any_element()
    }
}

/// An open live timeline's pace: its bars grow a few pixels a second, so 30
/// pictures a second is smooth.
const LIVE_TIMELINE_FRAME: std::time::Duration = std::time::Duration::from_micros(33_333);

/// Formats the live top-of-turn status label: quiet status word alone for the
/// first 5 seconds, then whole seconds (`Thinking · 5s`, `Working · 12s`).
fn format_live_header_label(status_key: &str, clock_known: bool, active_ms: f64) -> String {
    let status = t(status_key).to_owned();
    let threshold = super::live_tail::AGENT_RUN_ELAPSED_LABEL_THRESHOLD_MS as f64;
    if clock_known && active_ms.is_finite() && active_ms >= threshold {
        let whole_secs = (active_ms / 1_000.).floor().max(1.) * 1_000.;
        tf(
            "agent.transcript.runElapsed",
            &[
                ("status", Arg::Text(status)),
                ("duration", Arg::Text(format_agent_duration(whole_secs))),
            ],
        )
    } else {
        status
    }
}

/// How long until a live turn's header label next reads differently: silent
/// until the 5s threshold, then ticking calmly once per whole second.
fn live_label_change(total_ms: f64) -> std::time::Duration {
    let ms = if total_ms.is_finite() {
        total_ms.max(0.)
    } else {
        0.
    };
    let threshold = super::live_tail::AGENT_RUN_ELAPSED_LABEL_THRESHOLD_MS as f64;
    let wait = if ms < threshold {
        threshold - ms
    } else {
        1_000. - (ms % 1_000.)
    };
    std::time::Duration::from_secs_f64(wait.max(1.) / 1000.)
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/chat/unit/po_app/ui/transcript/parts.rs"]
mod unit_tests;
