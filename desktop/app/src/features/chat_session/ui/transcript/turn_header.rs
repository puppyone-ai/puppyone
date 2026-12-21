//! Renderer-layer turn header hoisting (`timeline-v2.html`): moves each settled
//! turn's `turn-summary` row to the top of its turn (right after the user prompt,
//! before tool steps and the answer) and inserts a live `turn-live` header at
//! the top of an actively running turn once work has begun — leaving the durable
//! event ledger completely untouched.
use super::super::tool_group_presentation::AgentTranscriptRow;
use super::transcript_rows::TimelineRow;
use crate::agent::contract::dto::AgentProjection;
use crate::features::chat_session::domain::turn_feedback::{TurnFeedback, turn_feedback};
use std::collections::HashSet;

pub(super) const TURN_LIVE_KIND: &str = "turn-live";

impl super::view::TranscriptModel {
    /// A durable feed has no settled timeline row. Hand its temporary
    /// indicator to the reply footer at the first *displayed* paragraph.
    /// Native timelines and an explicitly expanded inspector stay mounted.
    pub(super) fn reply_owns_progress(&self) -> bool {
        let display = &self.input.projection;
        let Some(turn) = display.running_turn() else {
            return false;
        };
        if !display.parts.is_empty()
            || (!self.open_turn_timelines.is_empty()
                && self
                    .open_turn_timelines
                    .contains(&format!("row:turn-live:{turn}")))
        {
            return false;
        }
        match turn_feedback(display) {
            TurnFeedback::Streaming(id) => self.stream_text.get(id).is_some_and(|s| !s.is_empty()),
            TurnFeedback::Answered => true,
            _ => false,
        }
    }
}

/// Reorders grouped transcript rows so every turn's summary header sits at the
/// very start of the agent's work for that turn, and inserts a live `turn-live`
/// header for an in-flight turn that already has visible work rows.
pub(super) fn hoist_turn_headers(
    rows: Vec<AgentTranscriptRow>,
    projection: &AgentProjection,
    compact_row_height: f64,
    show_live: bool,
) -> Vec<AgentTranscriptRow> {
    let mut summaries: Vec<(usize, AgentTranscriptRow)> = Vec::new();
    let mut body: Vec<AgentTranscriptRow> = Vec::with_capacity(rows.len());
    let mut summary_turns: HashSet<String> = HashSet::new();

    for (orig_idx, row) in rows.into_iter().enumerate() {
        if row.row.kind == "turn-summary" {
            if let Some(tid) = &row.row.turn_id {
                summary_turns.insert(tid.clone());
            }
            summaries.push((orig_idx, row));
        } else {
            body.push(row);
        }
    }

    // Re-insert settled `turn-summary` rows at the top of their turn (before
    // the first non-`user` row with the same `turn_id`).
    for (orig_idx, summary) in summaries {
        let insert_at = if let Some(tid) = summary.row.turn_id.as_deref() {
            if let Some(first_work) = body
                .iter()
                .position(|r| r.row.turn_id.as_deref() == Some(tid) && r.row.kind != "user")
            {
                first_work
            } else if let Some(user_pos) = body
                .iter()
                .position(|r| r.row.turn_id.as_deref() == Some(tid) && r.row.kind == "user")
            {
                user_pos + 1
            } else {
                orig_idx.min(body.len())
            }
        } else {
            orig_idx.min(body.len())
        };
        body.insert(insert_at, summary);
    }

    // For an actively running turn that has started producing steps or text,
    // place a live status header in the exact same top-of-turn slot — unless
    // a connection warning (`Reconnecting…`) is currently replacing status.
    if show_live
        && projection.connection_status.is_none()
        && let Some(running_tid) = projection.running_turn()
        && !summary_turns.contains(running_tid)
        && let Some(first_work) = body
            .iter()
            .position(|r| r.row.turn_id.as_deref() == Some(running_tid) && r.row.kind != "user")
    {
        let seq = body[first_work].row.sequence;
        let id = format!("turn-live:{running_tid}");
        let live_row = AgentTranscriptRow {
            row: TimelineRow {
                id: format!("row:{id}"),
                part_id: id,
                turn_id: Some(running_tid.to_owned()),
                kind: TURN_LIVE_KIND.into(),
                sequence: seq,
                updated_sequence: body[first_work].row.updated_sequence,
                estimated_height: compact_row_height,
            },
            part_ids: Vec::new(),
            tool_group: false,
        };
        body.insert(first_work, live_row);
    }

    body
}
