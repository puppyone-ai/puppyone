//! The live tail (`AgentRunStatus`, `AgentConnectionStatus`) and
//! `AgentHistoryNotice`, with the run-status rules they follow.
use super::super::elements::run_feedback;
use super::super::theme::AgentTheme;
use super::view::{TranscriptInput, TranscriptModel, TranscriptView, on_transcript_click};
use crate::agent::contract::dto::{AgentProjection, ConnectionStatus, Part, Turn};
use crate::agent::contract::session_port::AgentSubmissionStage;
use crate::features::chat_session::domain::activity_presentation::{
    format_agent_duration, output_for_activity,
};
use crate::features::chat_session::domain::history_presentation::agent_history_notice;
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::text;
use crate::theme;
use crate::theme::visuals;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use std::sync::Arc;

/// `AGENT_RUN_ELAPSED_LABEL_THRESHOLD_MS`.
pub const AGENT_RUN_ELAPSED_LABEL_THRESHOLD_MS: i64 = 5_000;
const MAX_VISIBLE_RUN_DURATION_MS: i64 = 30 * 24 * 60 * 60 * 1_000;

/// `agentRunStatusCode(projection, working)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunStatus {
    Thinking,
    Working,
}

/// The parts the transcript reads (`projection.parts`, or the original
/// message/activity shape).
fn typed_parts(projection: &AgentProjection) -> Vec<Arc<Part>> {
    if !projection.parts.is_empty() {
        return projection.parts.clone();
    }
    projection
        .messages
        .iter()
        .map(|message| Arc::new(Part::of_message(message)))
        .chain(
            projection
                .activities
                .iter()
                .map(|activity| Arc::new(Part::of_activity(activity))),
        )
        .collect()
}

fn updated(part: &Arc<Part>) -> i64 {
    part.updated_sequence.unwrap_or(part.sequence)
}

/// `agentRunStatusCode(projection, working)`: presentation only; it never
/// fabricates model content or Harness history.
pub fn agent_run_status_code(projection: &AgentProjection, working: bool) -> Option<RunStatus> {
    if !working || !projection.approvals.is_empty() || !projection.questions.is_empty() {
        return None;
    }
    let turn_id = projection.running_turn()?;
    let mut visible: Vec<Arc<Part>> = typed_parts(projection)
        .into_iter()
        .filter(|part| {
            part.turn_id.as_deref() == Some(turn_id)
                // A durable run reserves an empty streaming reply before the
                // first token (also after a tool). It is not visible output.
                && !(part.kind == "assistant" && part.streaming && part.text.trim().is_empty())
                && !["user", "usage", "permission", "question"].contains(&part.kind.as_str())
        })
        .collect();
    visible.sort_by_key(updated);
    let Some(latest) = visible.last() else {
        return Some(RunStatus::Thinking);
    };
    match latest.kind.as_str() {
        "assistant" => return (!latest.streaming).then_some(RunStatus::Working),
        "error" | "warning" => return None,
        _ => {}
    }
    if [
        "running",
        "pending",
        "in-progress",
        "waiting-for-user",
        "blocked",
    ]
    .contains(&latest.status.as_str())
    {
        return Some(if latest.kind == "reasoning" {
            RunStatus::Thinking
        } else {
            RunStatus::Working
        });
    }
    // A completed tool/reasoning item while the turn is still active means
    // the native harness has resumed work and needs a fresh pulse.
    Some(RunStatus::Working)
}

/// `currentAgentReasoningSummary(projection)`.
pub fn current_agent_reasoning_summary(projection: &AgentProjection) -> Option<(String, String)> {
    let turn_id = projection.running_turn()?;
    let parts: Vec<Arc<Part>> = if projection.parts.is_empty() {
        projection
            .activities
            .iter()
            .map(|a| Arc::new(Part::of_activity(a)))
            .collect()
    } else {
        projection.parts.clone()
    };
    let mut reasoning: Vec<Arc<Part>> = parts
        .into_iter()
        .filter(|part| part.kind == "reasoning" && part.turn_id.as_deref() == Some(turn_id))
        .collect();
    reasoning.sort_by_key(updated);
    let latest = reasoning.pop()?;
    let summary = match latest.detail.text("delta") {
        Some(delta) => delta.to_string(),
        None => output_for_activity(&*latest),
    };
    let summary = text::head16(text::trim(&summary), 2_048).to_string();
    (!summary.is_empty()).then(|| (latest.id.clone(), summary))
}

/// `agentSubmissionStatusLabel(stage, runtimeLabel, palette)`.
pub fn agent_submission_status_label(
    stage: Option<AgentSubmissionStage>,
    runtime_label: &str,
) -> Option<String> {
    match stage? {
        AgentSubmissionStage::PreparingSession => Some(tf(
            "agent.transcript.preparing",
            &[("agent", Arg::Text(bidi_isolate(runtime_label)))],
        )),
        AgentSubmissionStage::StartingTurn => Some(t("agent.transcript.startingTurn").into()),
    }
}

/// `agentRunActiveElapsedMs(turn, nowMs)`: active Agent work time from
/// event timestamps.
pub fn agent_run_active_elapsed_ms(turn: Option<&Turn>, now_ms: i64) -> Option<i64> {
    let turn = turn?;
    if turn.status != "running" {
        return None;
    }
    let started = turn.started_at_ms? as i64;
    let wall = (now_ms - started).max(0);
    let settled_wait = turn.user_wait_duration_ms.unwrap_or(0.).max(0.) as i64;
    let open_wait = turn
        .user_wait_started_at_ms
        .map_or(0, |at| (now_ms - at as i64).max(0));
    Some(MAX_VISIBLE_RUN_DURATION_MS.min((wall - settled_wait - open_wait).max(0)))
}

/// The live tail (`hasLiveTail`): the label and a running reasoning summary.
pub(super) struct LiveTail {
    pub connection: Option<ConnectionStatus>,
    pub working: Option<(String, Option<(String, String)>)>,
}

pub(super) fn live_tail(input: &TranscriptInput) -> LiveTail {
    live_tail_for(input, false)
}

/// Computes the live tail row. When the active turn already mounts a top-of-turn
/// `turn-live` status header (`has_turn_live == true`), `live-tail` never draws
/// a duplicate `Thinking` / `Working` pulse below it; it only carries connection
/// or pre-turn submission status.
pub(super) fn live_tail_for(input: &TranscriptInput, has_turn_live: bool) -> LiveTail {
    let projection = &input.projection;
    let connection = projection.connection_status.clone();
    let submission = agent_submission_status_label(input.submission_stage, &input.runtime_label);
    let run_status = if connection.is_none() && submission.is_none() && !has_turn_live {
        agent_run_status_code(projection, input.working)
    } else {
        None
    };
    let running_turn = projection
        .turns
        .iter()
        .find(|turn| projection.running_turn_id.as_deref() == Some(turn.id.as_str()))
        .map(|turn| (**turn).clone());
    let elapsed = run_status
        .and_then(|_| agent_run_active_elapsed_ms(running_turn.as_ref(), crate::clock::now_ms()))
        .filter(|ms| *ms >= AGENT_RUN_ELAPSED_LABEL_THRESHOLD_MS);
    let status_label = run_status.map(|status| {
        t(match status {
            RunStatus::Thinking => "agent.activity.thinking",
            RunStatus::Working => "agent.activity.working",
        })
        .to_string()
    });
    let working = if connection.is_some() {
        None
    } else {
        submission.or_else(|| {
            status_label.map(|label| match elapsed {
                Some(ms) => tf(
                    "agent.transcript.runElapsed",
                    &[
                        ("status", Arg::Text(label.clone())),
                        (
                            "duration",
                            Arg::Text(format_agent_duration((ms / 1_000 * 1_000) as f64)),
                        ),
                    ],
                ),
                None => label,
            })
        })
    };
    let summary = (run_status == Some(RunStatus::Thinking))
        .then(|| current_agent_reasoning_summary(projection))
        .flatten();
    LiveTail {
        connection,
        working: working.map(|label| (label, summary)),
    }
}

impl TranscriptModel {
    /// `AgentHistoryNotice`.
    pub(super) fn render_history_notice(
        &self,
        projection: &AgentProjection,
        a: &AgentTheme,
        weak: &WeakEntity<TranscriptView>,
    ) -> Option<AnyElement> {
        let notice = agent_history_notice(projection)?;
        let m = theme::ty();
        let open = self.history_notice_open;
        let label = t(notice.message_key);
        Some(
            div()
                .w_full()
                .max_w(px(self.skin.width()))
                .mx_auto()
                .mb(px(visuals::spacing().section))
                .px(px(visuals::chat().content_inset))
                .py(px(visuals::spacing().mark))
                .text_color(a.text_subtle)
                .text_size(px(m.right.caption))
                .line_height(px(m.right.meta_line_height))
                .child(
                    h_flex()
                        .id("agent-history-notice")
                        .debug_selector(|| "agent-history-notice".into())
                        .gap(px(visuals::spacing().control))
                        .cursor(theme::clickable_cursor())
                        .on_click(on_transcript_click(weak, |s, _, _, cx| {
                            {
                                let mut m = s.model.borrow_mut();
                                m.history_notice_open = !m.history_notice_open;
                            }
                            s.refresh();
                            cx.notify();
                        }))
                        .child(
                            Icon::new("info")
                                .with_size(px(14.))
                                .stroke(2.)
                                .color(a.text_subtle),
                        )
                        .child(
                            div()
                                .debug_selector(move || format!("agent-history-summary:{label}"))
                                .child(label),
                        ),
                )
                .when(open, |d| {
                    d.children(notice.reason_keys.iter().map(|key| {
                        let label = t(key);
                        div()
                            .debug_selector(move || format!("agent-history-reason:{label}"))
                            .mt(px(visuals::spacing().inline))
                            .whitespace_normal()
                            .child(label)
                    }))
                })
                .into_any_element(),
        )
    }

    /// `desktop-agent-live-tail`: the connection status and the run status
    /// with its running reasoning summary.
    pub(super) fn render_live_tail(
        &mut self,
        weak: &WeakEntity<TranscriptView>,
        cx: &App,
    ) -> AnyElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();
        let has_turn_live = self
            .rows
            .iter()
            .any(|row| row.row.kind == super::turn_header::TURN_LIVE_KIND);
        let tail = live_tail_for(&self.input, has_turn_live);
        let mut column = v_flex().gap(px(visuals::spacing().inline));
        if let Some(status) = tail.connection {
            // `AgentConnectionStatus`.
            let reconnecting = status.state == "reconnecting";
            let fallback = if reconnecting {
                t("agent.connection.reconnecting")
            } else {
                t("agent.connection.fallback")
            };
            let attempt = match (status.attempt, status.max_attempts) {
                (Some(attempt), Some(max)) if attempt > 0 && max > 0 => format!(" {attempt}/{max}"),
                _ => String::new(),
            };
            let label = Some(status.message.clone())
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| format!("{fallback}{attempt}"));
            column = column.child(
                h_flex()
                    .px(px(visuals::chat().content_inset))
                    .gap(px(visuals::spacing().inline))
                    .text_size(px(m.left.meta))
                    .text_color(a.text_subtle)
                    .child(
                        Icon::new(if reconnecting {
                            "loader-circle"
                        } else {
                            "arrow-left-right"
                        })
                        .with_size(px(12.))
                        .color(a.text_subtle),
                    )
                    .child(label),
            );
        }
        if let Some((label, summary)) = tail.working {
            let indicator = run_feedback(label.into(), Some("agent-live-tail".into()), &a);
            match summary {
                None => column = column.child(indicator),
                Some((_, summary)) => {
                    let open = self.run_summary_open;
                    column = column.child(
                        v_flex()
                            .max_w(px(520.))
                            .items_start()
                            .child(
                                div()
                                    .id("agent-run-status-toggle")
                                    .debug_selector(|| "agent-run-status-toggle".into())
                                    .rounded(px(visuals::corners().button))
                                    .cursor(theme::clickable_cursor())
                                    .hover(move |s| s.bg(a.row_hover))
                                    .child(indicator)
                                    .on_click(on_transcript_click(weak, |s, _, _, cx| {
                                        {
                                            let mut m = s.model.borrow_mut();
                                            m.run_summary_open = !m.run_summary_open;
                                        }
                                        s.refresh();
                                        cx.notify();
                                    })),
                            )
                            .when(open, |d| {
                                d.child(
                                    div()
                                        .debug_selector(|| "agent-reasoning-summary".into())
                                        .mt(px(visuals::spacing().tight))
                                        .px(px(visuals::chat().content_inset))
                                        .text_size(px(m.left.meta))
                                        .line_height(px(m.left.meta * 1.5))
                                        .italic()
                                        .text_color(a.text_muted)
                                        .whitespace_normal()
                                        .child(summary),
                                )
                            }),
                    );
                }
            }
        }
        column.into_any_element()
    }
}
