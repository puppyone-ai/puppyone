//! `TranscriptRow` and `AgentPartRenderer`: row wrapper, entrance motion, and
//! part-kind dispatch (user & assistant messages live in sibling modules).
use super::super::agent_theme::AgentTheme;
use super::super::elements::run_feedback;
use super::view::{CONTENT_INSET, CONTENT_MAX, INSET, PAD_BOTTOM, PAD_TOP, TranscriptView};
use crate::agent::contract::dto::Part;
use crate::features::desktop_agent::domain::agent_activity_presentation::format_agent_duration;
use crate::localization::{Arg, t, tf};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use std::sync::Arc;

/// `desktop-agent-part-in`'s duration.
const ENTRANCE: std::time::Duration = std::time::Duration::from_millis(140);

impl TranscriptView {
    pub(super) fn render_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let last = index + 1 == self.row_signatures.len();
        let content_width = (self.width - 2. * INSET).clamp(0., CONTENT_MAX + 2. * CONTENT_INSET);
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
                let body = match parts.first() {
                    None => div().into_any_element(),
                    Some(_) if row.tool_group => {
                        self.render_tool_group(index, &row.row.id, &parts, cx)
                    }
                    Some(part) => {
                        self.render_part(index, &row.row.id, part, content_width, window, cx)
                    }
                };
                (body, entrance, self.gaps.get(index).copied().unwrap_or(0.))
            }
            None => (self.render_live_tail(cx), None, 0.),
        };
        let tail_padding = if self.rows.get(index).is_none() {
            8.
        } else {
            0.
        };
        let notice = (index == 0)
            .then(|| self.render_history_notice(&self.input.projection, &a, cx))
            .flatten();
        let entering = format!("agent-row-entering:{row_id}");
        let row_element = div()
            .debug_selector(move || format!("agent-row:{row_id}"))
            .w_full()
            .min_w_0()
            .pl(px(INSET))
            .pr(px(INSET))
            .when(index == 0, |d| d.pt(px(PAD_TOP)))
            .children(notice)
            .pb(px(gap + tail_padding + if last { PAD_BOTTOM } else { 0. }))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .max_w(px(CONTENT_MAX + 2. * CONTENT_INSET))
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
    fn render_part(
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
        match part.kind.as_str() {
            "user" => self.render_user_message(row_index, part, &a, palette),
            "assistant" => {
                self.render_assistant_message(row_index, row_id, part, content_width, window, cx)
            }
            "turn-summary" => {
                let duration = format_agent_duration(part.duration_ms.unwrap_or(0.));
                let label = if part.completion_quality.as_deref() == Some("degraded") {
                    tf(
                        "agent.recovery.degraded.turnSummary",
                        &[("duration", Arg::Text(duration))],
                    )
                } else {
                    tf("agent.turn.workedFor", &[("duration", Arg::Text(duration))])
                };
                let selector = format!("agent-turn-summary:{label}");
                div()
                    .debug_selector(move || selector)
                    .child(run_feedback(label.into(), None, &a))
                    .into_any_element()
            }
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
                self.render_activity(row_index, row_id, part, false, cx)
            }
            _ => self.render_unregistered(part, &a),
        }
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
