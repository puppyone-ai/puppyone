//! `application/session/agent-history-hydration.mjs`: opening a
//! conversation uses its existing Actor and its own adapter connection.
use super::super::agent_event_journal::AgentEventJournal;
use crate::agent::contract::dto::NormalizedAdapterEvent;
use crate::agent::domain::agent_error::{AgentError, AgentErrorCode, AgentResult};
use crate::agent::domain::agent_session_model::SessionRef;
use crate::agent::runtime::agent_history_read_result::TypedHistoryReadResult;
use crate::agent::runtime::agent_runtime_port::is_agent_provider_session_unavailable_error;
use crate::agent::runtime::agent_session_history_port::{
    HistoryCapability, resolve_agent_session_history_port,
};
use crate::agent::runtime::tasks::Canceller;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::Duration;

fn distinct_turn_ids(events: &[NormalizedAdapterEvent]) -> HashSet<String> {
    events
        .iter()
        .filter_map(|event| {
            event
                .turn_id
                .as_deref()
                .filter(|id| !id.is_empty())
                .map(str::to_string)
        })
        .collect()
}

/// `hydrateAgentSession(session, emit, { timeoutMs })`.
pub async fn hydrate_agent_session(
    session: &SessionRef,
    journal: &AgentEventJournal,
    timeout_ms: Option<u64>,
) -> AgentResult<()> {
    let timeout_ms = timeout_ms.unwrap_or(30_000);
    let result = async {
        let adapter = session
            .adapter()
            .ok_or_else(|| AgentError::new("The Agent session closed while opening history."))?;
        let history = resolve_agent_session_history_port(adapter.as_ref())?;
        let read = match history.filter(|h| h.supports(HistoryCapability::Hydrate)) {
            Some(history) => {
                let controller = Canceller::new();
                tokio::select! {
                    result = history.hydrate_typed(session.provider_session_id(), controller.signal()) => result?,
                    _ = tokio::time::sleep(Duration::from_millis(timeout_ms)) => {
                        let error = AgentError::new("Opening native history timed out.");
                        controller.cancel(error.clone());
                        return Err(error);
                    }
                }
            }
            None => TypedHistoryReadResult::unsupported(session.provider_session_id().as_deref()),
        };
        if session.closing() || session.adapter().is_none() {
            return Err(AgentError::new("The Agent session closed while opening history."));
        }
        let existing_turns: HashSet<String> = session
            .actor
            .typed_events()
            .into_iter()
            .filter_map(|event| event.turn_id.filter(|id| !id.is_empty()))
            .collect();
        let incoming_turns = distinct_turn_ids(&read.events);
        let control = session.actor.typed_control();
        let has_unconfirmed_or_active = control.execution.uncertain_turn_id.is_some()
            || control.execution.active_turn_id.is_some()
            || control.execution.status == "starting";
        let disjoint_snapshot = !existing_turns.is_empty()
            && !incoming_turns.is_empty()
            && existing_turns.is_disjoint(&incoming_turns);
        let emit_incoming = if disjoint_snapshot && !has_unconfirmed_or_active {
            if incoming_turns.len() <= existing_turns.len() {
                // Replayed in-memory cache already has confirmed live turns
                // matching this session; do not duplicate them with
                // history-prefixed synthetic turn IDs.
                false
            } else {
                // Native history contains newer turns (e.g. from external CLI
                // usage); replace stale replayed turns cleanly.
                session
                    .actor
                    .reset_turns_for_hydration()
                    .map_err(|error| AgentError::new(error.to_string()))?;
                true
            }
        } else {
            true
        };
        if emit_incoming {
            for event in read.events {
                journal.emit_typed(session, event);
            }
        }
        let coverage = read.coverage.as_str();
        let reason = read.reason.map(|r| r.as_str());
        session.state_mut().history_coverage = Some(coverage.to_string());
        session.actor.dispatch(json!({ "type": "history.loaded", "coverage": coverage, "reason": reason }))?;
        Ok::<(), AgentError>(())
    }
    .await;
    result.map_err(|error| {
        if is_agent_provider_session_unavailable_error(&error) {
            return error;
        }
        let mut wrapped = error.clone();
        wrapped.code = Some(
            error
                .code
                .clone()
                .unwrap_or_else(|| AgentErrorCode::HistoryReadFailed.as_str().into()),
        );
        wrapped.stage = Some("history-read".into());
        wrapped.retryable = Some(true);
        wrapped.name = None;
        wrapped.extra = Some(Value::from(error.message.clone()));
        wrapped
    })
}
