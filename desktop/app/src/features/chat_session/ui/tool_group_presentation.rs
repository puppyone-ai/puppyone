//! `ui/agent-tool-group-presentation.ts`: groups adjacent tools only at the
//! Renderer boundary. The durable event ledger, provider ordering, and
//! individual tool identities remain untouched.
use super::activity::agent_activity_views::agent_tool_glyph_active;
use super::activity::agent_tool_steps::{
    AgentToolStepKind, agent_tool_step_kind, agent_work_summary, is_active_tool_status,
    is_exploration_step,
};
use super::transcript::transcript_rows::TimelineRow;
use crate::agent::contract::activity_semantics::is_tool_activity;
use crate::agent::contract::dto::{AgentProjection, Part};
use crate::features::chat_session::domain::activity_presentation::is_context_compaction_activity;
use std::collections::HashMap;
use std::sync::Arc;

/// `AgentTranscriptRow`.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentTranscriptRow {
    pub row: TimelineRow,
    pub part_ids: Vec<String>,
    pub tool_group: bool,
}

pub const AGENT_TOOL_GROUP_LIMIT: usize = 64;

/// A group's identity and disclosure never depend on which tool finished last.
/// Prefer actual execution to pending work and break ties in transcript order.
pub(super) fn live_preview(parts: &[Arc<Part>]) -> Option<&Part> {
    preferred_step(parts.iter().map(Arc::as_ref))
}

fn preferred_step<'a>(parts: impl DoubleEndedIterator<Item = &'a Part>) -> Option<&'a Part> {
    let mut pending = None;
    for part in parts.rev() {
        if agent_tool_glyph_active(&part.status) {
            return Some(part);
        }
        if pending.is_none() && is_active_tool_status(&part.status) {
            pending = Some(part);
        }
    }
    pending
}

/// Derive motion once per input, in the same order as the collapsed preview.
/// Pending tools can be previewed, but they are not executing yet.
pub(super) fn focused_tool(
    projection: &AgentProjection,
    rows: &[AgentTranscriptRow],
    parts: &HashMap<String, Arc<Part>>,
) -> Option<String> {
    let turn = projection.running_turn()?;
    if projection.connection_status.is_some()
        || projection
            .approvals
            .iter()
            .any(|r| r.turn_id.is_empty() || r.turn_id == turn)
        || projection
            .questions
            .iter()
            .any(|r| r.turn_id.is_empty() || r.turn_id == turn)
        || projection.presentation.as_ref().is_some_and(|p| p.stopping)
    {
        return None;
    }
    let candidates = rows
        .iter()
        .filter(|row| row.tool_group && row.row.turn_id.as_deref() == Some(turn))
        .flat_map(|row| row.part_ids.iter())
        .filter_map(|id| parts.get(id).map(Arc::as_ref));
    preferred_step(candidates)
        .filter(|part| agent_tool_glyph_active(&part.status))
        .map(|part| part.id.clone())
}

/// The outer disclosure already represents this bucket. Don't introduce a
/// nested fold when some (but not all) commands happen to finish together.
pub(super) fn single_bucket(parts: &[Arc<Part>]) -> bool {
    parts
        .iter()
        .all(|p| agent_tool_step_kind(p) == AgentToolStepKind::Command)
        || parts
            .iter()
            .all(|p| is_exploration_step(agent_tool_step_kind(p)))
}

pub(super) fn progress_summary(parts: &[Arc<Part>]) -> String {
    use crate::localization::{format_number, t};
    let settled: Vec<_> = parts
        .iter()
        .filter(|part| !is_active_tool_status(&part.status))
        .cloned()
        .collect();
    let mut text = agent_work_summary(&settled);
    let active = parts.len() - settled.len();
    if active > 1 {
        if !text.is_empty() {
            text.push_str(" · ");
        }
        text.push_str(t("agent.activity.working"));
        text.push_str(" × ");
        text.push_str(&format_number(active as i64));
    }
    text
}

/// `groupAgentToolRows(rows, parts, compactRowHeight)`.
pub fn group_agent_tool_rows(
    rows: &[TimelineRow],
    parts: &HashMap<String, Arc<Part>>,
    compact_row_height: f64,
) -> Vec<AgentTranscriptRow> {
    let mut grouped = Vec::new();
    let mut index = 0;
    while index < rows.len() {
        let row = &rows[index];
        if !is_groupable_tool_row(row, parts) {
            grouped.push(AgentTranscriptRow {
                row: row.clone(),
                part_ids: vec![row.part_id.clone()],
                tool_group: false,
            });
            index += 1;
            continue;
        }
        let mut tool_rows = vec![row];
        let mut cursor = index + 1;
        while cursor < rows.len()
            && tool_rows.len() < AGENT_TOOL_GROUP_LIMIT
            && rows[cursor].turn_id == row.turn_id
            && is_groupable_tool_row(&rows[cursor], parts)
        {
            tool_rows.push(&rows[cursor]);
            cursor += 1;
        }
        let mut group = row.clone();
        group.id = format!("tool-group:{}", row.id);
        group.updated_sequence = tool_rows
            .iter()
            .map(|entry| entry.updated_sequence.unwrap_or(entry.sequence))
            .max();
        // Estimate the collapsed presentation, not the entire hidden history.
        let preview = tool_rows.len() > 1
            && tool_rows
                .iter()
                .any(|entry| is_active_tool_status(&parts[&entry.part_id].status));
        group.estimated_height = compact_row_height * if preview { 2. } else { 1. };
        grouped.push(AgentTranscriptRow {
            row: group,
            part_ids: tool_rows
                .iter()
                .map(|entry| entry.part_id.clone())
                .collect(),
            tool_group: true,
        });
        index = cursor;
    }
    grouped
}

fn is_groupable_tool_row(row: &TimelineRow, parts: &HashMap<String, Arc<Part>>) -> bool {
    if !matches!(row.kind.as_str(), "tool" | "command" | "file-change") {
        return false;
    }
    parts
        .get(&row.part_id)
        .is_some_and(|part| is_tool_activity(&**part) && !is_context_compaction_activity(&**part))
}
