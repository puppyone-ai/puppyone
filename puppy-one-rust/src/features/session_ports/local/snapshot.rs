//! The engine's state as the session port reports it: the whole state for the
//! chat, plus the run-level view every machine shares.
use crate::agent::contract::session_port::{
    AgentControllerPhase, AgentControllerState, DraftOverride, DurableRun, DurableRunState,
    SessionBackendSnapshot, SessionBindingMode, SessionSummary,
};

/// The snapshot the port hands the session client for `state`.
pub(super) fn backend_snapshot(
    state: AgentControllerState,
    draft_override: Option<DraftOverride>,
    reference_previews: Vec<(String, String)>,
) -> SessionBackendSnapshot {
    let runtime_id = state
        .session
        .as_ref()
        .and_then(|s| s.runtime_id.clone())
        .or_else(|| state.selected_runtime_id.clone());
    let runtime = state
        .session
        .as_ref()
        .and_then(|s| s.runtime.clone())
        .or_else(|| state.inspection.as_ref().and_then(|i| i.runtime.clone()));
    let binding_mode = match (state.session.as_ref(), runtime_id.clone()) {
        (Some(session), Some(runtime_id)) => SessionBindingMode::BoundSaved {
            session_id: session.id.clone(),
            runtime_id,
        },
        (None, Some(runtime_id)) => SessionBindingMode::BoundNew { runtime_id },
        _ => SessionBindingMode::Unbound,
    };
    let interaction = state.control.as_ref().map(|c| &c.interaction);
    let running = state.running_turn_id().is_some()
        || matches!(
            state.phase,
            AgentControllerPhase::Running | AgentControllerPhase::Waiting
        );
    SessionBackendSnapshot {
        session_id: state.session.as_ref().map(|s| s.id.clone()),
        title_hint: state
            .session
            .as_ref()
            .map(|s| s.title.clone())
            .filter(|t| !t.trim().is_empty()),
        runtime_id,
        runtime_label: runtime.as_ref().map(|r| r.display_name.clone()),
        runtime_icon_key: runtime.as_ref().and_then(|r| r.icon_key.clone()),
        binding_mode,
        projection: state.projection.clone(),
        runs_empty: !state.conversation_started(),
        loading: state.phase == AgentControllerPhase::Restoring,
        submitting: state.submitting,
        running,
        stopping: state.stopping,
        pending_prompt: state.pending_prompt.clone(),
        draft_override,
        waiting_approval: interaction.is_some_and(|i| !i.approvals.is_empty()),
        waiting_question: interaction.is_some_and(|i| !i.questions.is_empty()),
        reference_previews,
        engine: Some(Box::new(state)),
        ..SessionBackendSnapshot::default()
    }
}

/// The session as a list entry.
pub(super) fn session_summary(state: &AgentControllerState) -> Option<SessionSummary> {
    let session = state.session.as_ref()?;
    Some(SessionSummary {
        id: session.id.clone(),
        title: Some(session.title.clone()).filter(|t| !t.trim().is_empty()),
        provider_id: session.runtime_id.clone(),
        updated_at: session.updated_at.clone(),
        ..SessionSummary::default()
    })
}

/// The session's turns as runs: each turn's prompt and answer, and how it
/// ended.
pub(super) fn durable_runs(state: &AgentControllerState) -> Vec<DurableRun> {
    let session_id = state.session_id().unwrap_or_default().to_owned();
    let projection = &state.projection;
    projection
        .turns
        .iter()
        .map(|turn| {
            let text = |role: &str| {
                projection
                    .messages
                    .iter()
                    .filter(|m| m.role == role && m.turn_id.as_deref() == Some(turn.id.as_str()))
                    .map(|m| m.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            DurableRun {
                id: turn.id.clone(),
                session_id: session_id.clone(),
                prompt: text("user"),
                assistant_text: text("assistant"),
                state: turn_state(&turn.status),
                provider_id: state.session.as_ref().and_then(|s| s.runtime_id.clone()),
                ..DurableRun::default()
            }
        })
        .collect()
}

fn turn_state(status: &str) -> DurableRunState {
    match status {
        "running" => DurableRunState::Running,
        "outcome-unknown" => DurableRunState::OutcomeUnknown,
        "interrupted" | "cancelled" => DurableRunState::Stopped,
        "failed" | "provider-exited" => DurableRunState::Failed,
        _ => DurableRunState::Succeeded,
    }
}
