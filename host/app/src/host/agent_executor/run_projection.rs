//! Projection of stored native history into the Channel 1 wire format.
use super::*;
use crate::agent::contract::session_port::{
    text_offset_before, turn_assistant_text, turn_failure_reason, turn_reply_phase,
};

/// Projects a full `po-agent` [`AgentProjection`] snapshot (including turns
/// initiated locally on Machine A) into chronological Channel 1 [`DurableRun`]s.
pub fn project_projection_to_durable_runs(
    session_id: &str,
    provider_id: Option<&str>,
    updated_at: &str,
    last_sequence: i64,
    projection: &AgentProjection,
) -> Vec<DurableRun> {
    let mut runs = Vec::with_capacity(projection.turns.len());
    for turn in &projection.turns {
        let turn_id = turn.id.as_str();
        let prompt = projection
            .messages
            .iter()
            .find(|m| m.role == "user" && m.turn_id.as_deref() == Some(turn_id))
            .map(|m| m.text.clone())
            .unwrap_or_default();
        let in_turn = |id: Option<&str>| id == Some(turn_id);
        let assistant_text = turn_assistant_text(projection, &in_turn);
        let mut tools: Vec<DurableToolCall> = projection
            .activities
            .iter()
            .filter(|a| a.turn_id.as_deref() == Some(turn_id))
            .map(|a| DurableToolCall {
                call_id: a.item_id.clone().unwrap_or_else(|| a.id.clone()),
                name: a.label.clone(),
                input: serde_json::to_value(&a.detail).unwrap_or(Value::Null),
                state: match a.status.as_str() {
                    "running" => "executing".into(),
                    "failed" => "failed".into(),
                    "cancelled" => "rejected".into(),
                    _ => "completed".into(),
                },
                output_text: a.output.clone(),
                media: a.media.clone(),
                is_error: a.status == "failed",
                text_offset: Some(text_offset_before(projection, &in_turn, a.sequence)),
            })
            .collect();
        let mut has_pending_approval = false;
        for approval in projection
            .approvals
            .iter()
            .filter(|a| a.turn_id.as_str() == turn_id)
        {
            has_pending_approval = true;
            if let Some(existing) = tools.iter_mut().find(|t| t.call_id == approval.request_id) {
                existing.state = "waiting".into();
            } else {
                tools.push(DurableToolCall {
                    call_id: approval.request_id.clone(),
                    name: approval.title.clone(),
                    input: serde_json::json!({
                        "command": approval.command,
                        "path": approval.grant_root,
                    }),
                    state: "waiting".into(),
                    output_text: String::new(),
                    media: Vec::new(),
                    is_error: false,
                    text_offset: Some(text_offset_before(
                        projection,
                        &in_turn,
                        approval.sequence,
                    )),
                });
            }
        }
        let questions = projection
            .questions
            .iter()
            .filter(|q| q.turn_id.as_str() == turn_id)
            .map(|q| (**q).clone())
            .collect::<Vec<_>>();
        // A stored terminal outcome wins over a stale child or running pointer.
        // An unrecognized provider status is never proof of success.
        let state = match turn.status.as_str() {
            "completed" | "succeeded" => DurableRunState::Succeeded,
            "interrupted" | "cancelled" | "canceled" | "stopped" => DurableRunState::Stopped,
            "failed" => DurableRunState::Failed,
            "outcome-unknown" => DurableRunState::OutcomeUnknown,
            _ if has_pending_approval => DurableRunState::WaitingApproval,
            _ if !questions.is_empty()
                || projection.running_turn() == Some(turn_id)
                || turn.status == "running" =>
            {
                DurableRunState::Running
            }
            _ => DurableRunState::OutcomeUnknown,
        };
        // Each turn keeps its own clock: the engine's start and, once it
        // finished, start + duration. The session's last change belongs to
        // no turn in particular, so it only stands in as a live turn's
        // latest change, never as anyone's start.
        let started = turn
            .started_at_ms
            .filter(|ms| ms.is_finite() && *ms > 0.)
            .map(|ms| ms as i64);
        let ended = started
            .zip(turn.duration_ms.filter(|ms| ms.is_finite() && *ms >= 0.))
            .and_then(|(start, ms)| start.checked_add(ms as i64));
        let created_at = started.map(po_contracts::clock::iso_string).unwrap_or_default();
        let updated_at = match ended {
            Some(end) => po_contracts::clock::iso_string(end),
            None if state.is_terminal() => String::new(),
            None => updated_at.to_owned(),
        };
        runs.push(DurableRun {
            id: turn.id.clone(),
            session_id: session_id.to_owned(),
            request_id: String::new(),
            provider_id: provider_id.map(str::to_owned),
            prompt,
            state,
            sequence: last_sequence.max(0) as u64,
            assistant_text,
            reply_phase: turn_reply_phase(projection, &in_turn),
            tools,
            questions,
            error_message: (state == DurableRunState::Failed)
                .then(|| turn_failure_reason(projection, &in_turn))
                .flatten(),
            created_at,
            updated_at,
            ..DurableRun::default()
        });
    }
    runs
}

/// Projects `po-agent`'s [`AgentProjection`] for a turn into Channel 1's
/// [`HostExecutionOutput`], preserving tool [`ActivityMedia`] and pending approvals.
#[cfg(test)]
pub fn project_to_host_output(
    projection: &AgentProjection,
    turn_id: Option<&str>,
) -> HostExecutionOutput {
    let matches_turn = |tid: Option<&str>| match turn_id {
        Some(expected) => tid == Some(expected),
        None => true,
    };
    let assistant_text = turn_assistant_text(projection, &matches_turn);
    let mut tools: Vec<DurableToolCall> = projection
        .activities
        .iter()
        .filter(|a| matches_turn(a.turn_id.as_deref()))
        .map(|a| DurableToolCall {
            call_id: a.item_id.clone().unwrap_or_else(|| a.id.clone()),
            name: a.label.clone(),
            input: serde_json::to_value(&a.detail).unwrap_or(Value::Null),
            state: match a.status.as_str() {
                "running" => "executing".into(),
                "failed" => "failed".into(),
                "cancelled" => "rejected".into(),
                _ => "completed".into(),
            },
            output_text: a.output.clone(),
            media: a.media.clone(),
            is_error: a.status == "failed",
            text_offset: Some(text_offset_before(projection, &matches_turn, a.sequence)),
        })
        .collect();
    let pending_approval = projection
        .approvals
        .iter()
        .find(|a| matches_turn(Some(a.turn_id.as_str())));
    if let Some(approval) = pending_approval {
        if let Some(existing) = tools.iter_mut().find(|t| t.call_id == approval.request_id) {
            existing.state = "waiting".into();
        } else {
            tools.push(DurableToolCall {
                call_id: approval.request_id.clone(),
                name: approval.title.clone(),
                input: serde_json::json!({
                    "command": approval.command,
                    "path": approval.grant_root,
                }),
                state: "waiting".into(),
                output_text: String::new(),
                media: Vec::new(),
                is_error: false,
                text_offset: None,
            });
        }
    }
    let terminal = projection
        .presentation
        .as_ref()
        .map(|p| p.terminal_state.as_str());
    let state = if pending_approval.is_some() {
        DurableRunState::WaitingApproval
    } else {
        match terminal {
            Some("interrupted") => DurableRunState::Stopped,
            Some("failed") => DurableRunState::Failed,
            _ => DurableRunState::Succeeded,
        }
    };
    HostExecutionOutput {
        assistant_text,
        tools,
        state,
        error_code: (state == DurableRunState::Failed).then(|| "host_runtime_failed".into()),
    }
}
