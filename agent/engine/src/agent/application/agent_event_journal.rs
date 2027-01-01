//! `application/agent-event-journal.mjs`: commits canonical facts,
//! appends durable chat records (`chats.sqlite`), and schedules
//! process-local recovery snapshots.
use super::ports::{
    ChatRecordStoreHealth, ChatRecords, ChatSessionPatch, ChatSessionRecord, Logger, SessionCache,
};
use crate::agent::contract::dto::{AgentEvent, NormalizedAdapterEvent};
use crate::agent::contract::js::Obj;
use crate::agent::contract::types::AgentEventView;
use crate::agent::domain::agent_event_checkpoint::{
    bound_record_event_payload, is_stream_delta_event, merge_record_stream_delta,
};
use crate::agent::domain::agent_event_workspace_paths::normalize_agent_event_workspace_paths;
use crate::agent::domain::agent_events::redact_secret_text;
use crate::agent::domain::agent_session_actor::EventInput;
use crate::agent::domain::agent_session_model::{RecordBatch, SessionRef, terminal_state_from_control};
use crate::agent::runtime::tasks::spawn_after;
use crate::text;
use serde_json::{Value, json};
use std::rc::Rc;
use std::time::Duration;
use tokio::task::spawn_local;

pub const PERSIST_DEBOUNCE_MS: u64 = 750;

/// Periodic flush interval for coalesced streaming deltas written to
/// `chats.sqlite`. Keeps crash loss bounded to ~2 seconds while coalescing
/// high-frequency token/output bursts into one row per item.
pub const RECORD_FLUSH_INTERVAL_MS: u64 = 2_000;

/// Safety cap on buffered unmerged events before forcing an immediate flush.
const RECORD_FLUSH_BUFFER_LIMIT: usize = 64;

/// `createAgentEventJournal({ sessionCache, chatRecords, logger })`.
#[derive(Clone)]
pub struct AgentEventJournal {
    cache: Rc<dyn SessionCache>,
    records: Option<Rc<dyn ChatRecords>>,
    logger: Rc<dyn Logger>,
}

impl AgentEventJournal {
    pub fn new(cache: Rc<dyn SessionCache>, logger: Rc<dyn Logger>) -> Self {
        Self {
            cache,
            records: None,
            logger,
        }
    }

    pub fn with_records(
        cache: Rc<dyn SessionCache>,
        records: Option<Rc<dyn ChatRecords>>,
        logger: Rc<dyn Logger>,
    ) -> Self {
        Self {
            cache,
            records,
            logger,
        }
    }

    pub fn chat_records(&self) -> Option<&Rc<dyn ChatRecords>> {
        self.records.as_ref()
    }

    /// Marks a newly started conversation as recorded in `chats.sqlite`; from
    /// then on it never enters the metadata catalog (`conversations.json`).
    /// The `sessions` row itself is written by the first flush that carries a
    /// prompt, so a tab that never gets one leaves nothing behind.
    ///
    /// When the database is unavailable or read-only the conversation stays
    /// on the catalog path instead: chat is never blocked and its metadata is
    /// still saved there.
    pub fn register_session(&self, session: &SessionRef) {
        let Some(records) = self.records.clone() else {
            return;
        };
        let health = records.health();
        if !health.is_ready() && !records.can_reconnect() {
            self.warn_records_unavailable(session, &health, None);
            return;
        }
        let mut state = session.state_mut();
        state.record_backed = true;
        if state.record_next_sequence < 1 {
            state.record_next_sequence = 1;
        }
    }

    /// Surfaces a non-blocking warning in the session timeline (at most once)
    /// when `chats.sqlite` cannot be written to, and logs a diagnostic.
    pub fn warn_records_unavailable(
        &self,
        session: &SessionRef,
        health: &ChatRecordStoreHealth,
        detail: Option<&str>,
    ) {
        let detail_text = detail
            .map(redact_secret_text)
            .unwrap_or_else(|| match health {
                ChatRecordStoreHealth::ReadOnlyNewerSchema {
                    db_version,
                    app_version,
                } => {
                    format!("database schema v{db_version} is newer than app schema v{app_version}")
                }
                ChatRecordStoreHealth::Unavailable { reason } => redact_secret_text(reason),
                ChatRecordStoreHealth::Ready => "chat records store write failed".into(),
            });
        self.logger.warn(
            &format!("Chat records unavailable: {detail_text}"),
            json!({ "sessionId": session.id() }),
        );
        {
            let mut state = session.state_mut();
            if state.record_warning_emitted || state.closing || state.closed {
                return;
            }
            state.record_warning_emitted = true;
        }
        let message = match health {
            ChatRecordStoreHealth::ReadOnlyNewerSchema { .. } => {
                "Chat records are unavailable for writing because the local database was created by a newer version of PuppyOne. Update PuppyOne to resume saving conversations."
            }
            ChatRecordStoreHealth::Unavailable { .. } | ChatRecordStoreHealth::Ready => {
                "Chat records are unavailable; this conversation will continue normally but may not be saved locally."
            }
        };
        let _ = session.actor.append_event(EventInput {
            session_id: session.id(),
            runtime_id: session.runtime_id(),
            provider_session_id: session.provider_session_id(),
            event: json!({
                "type": "provider.warning",
                "turnId": session.active_turn_id(),
                "itemId": "chat-records-unavailable",
                "payload": {
                    "code": "CHAT_RECORDS_UNAVAILABLE",
                    "message": message,
                    "recoverable": true,
                    "diagnostic": text::head16(&detail_text, 400),
                },
            }),
        });
    }

    /// Typed equivalent of [`Self::emit`] accepting a [`NormalizedAdapterEvent`]
    /// and returning the committed typed [`AgentEvent`].
    pub fn emit_typed(
        &self,
        session: &SessionRef,
        adapter_event: NormalizedAdapterEvent,
    ) -> Option<AgentEvent> {
        self.emit(session, adapter_event.to_value())
            .and_then(|committed| AgentEvent::from_value(&committed).ok())
    }

    /// `journal.emit(session, adapterEvent)`: the committed envelope.
    pub fn emit(&self, session: &SessionRef, adapter_event: Value) -> Option<Value> {
        let workspace_root = session.workspace_root();
        let normalized = normalize_agent_event_workspace_paths(&adapter_event, &workspace_root);
        let provider_session_id = normalized
            .get("providerSessionId")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| session.provider_session_id());
        let committed = session.actor.append_event(EventInput {
            session_id: session.id(),
            runtime_id: session.runtime_id(),
            provider_session_id,
            event: normalized,
        });
        let mut extra_recorded: Option<Value> = None;
        let envelope = match committed {
            Ok(envelope) => Some(envelope),
            Err(error) => {
                // A bad display item must not terminate the native stream consumer. Keep
                // the failure visible and let later, valid native objects continue.
                let event_type = text::head16(adapter_event.event_type(), 80).to_string();
                let event_type = if adapter_event.get("type").is_some_and(Value::is_string) {
                    event_type
                } else {
                    "unknown".into()
                };
                self.logger.warn(
                    "Agent display translation rejected an item",
                    json!({ "type": event_type, "stage": "main-commit" }),
                );
                let diagnostic = text::head16(&redact_secret_text(&error.0), 1_000).to_string();
                let envelope = session
                    .actor
                    .append_event(EventInput {
                        session_id: session.id(),
                        runtime_id: session.runtime_id(),
                        provider_session_id: session.provider_session_id(),
                        event: json!({
                            "type": "provider.error",
                            "turnId": session.active_turn_id(),
                            "itemId": null,
                            "payload": {
                                "code": "AGENT_DISPLAY_ITEM_INVALID", "stage": "main-commit", "recoverable": true,
                                "message": "An Agent content item could not be displayed.", "diagnostic": diagnostic,
                            },
                        }),
                    })
                    .ok();
                if matches!(
                    event_type.as_str(),
                    "turn.completed" | "turn.failed" | "turn.interrupted"
                ) {
                    let terminal = session.actor.append_event(EventInput {
                        session_id: session.id(),
                        runtime_id: session.runtime_id(),
                        provider_session_id: session.provider_session_id(),
                        event: json!({
                            "type": event_type,
                            "turnId": adapter_event.get("turnId").cloned().unwrap_or(Value::Null),
                            "payload": { "status": &event_type[5..] },
                        }),
                    });
                    match terminal {
                        Ok(terminal_envelope) => extra_recorded = Some(terminal_envelope),
                        Err(_) => {
                            let _ = session.actor.dispatch(json!({
                                "type": "recovery.unconfirmed", "reason": "invalid-native-terminal-identity",
                            }));
                        }
                    }
                } else if event_type == "approval.requested" || event_type == "question.requested" {
                    let _ = session.actor.dispatch(json!({
                        "type": "recovery.unconfirmed", "reason": "invalid-native-request-identity",
                    }));
                }
                envelope
            }
        };
        if let Some(emitted_at) = envelope.as_ref().and_then(|e| e["emittedAt"].as_str()) {
            session.state_mut().updated_at = emitted_at.to_string();
        }
        if let Some(committed_envelope) = envelope.as_ref() {
            self.enqueue_record_event(session, committed_envelope);
        }
        if let Some(terminal_envelope) = extra_recorded.as_ref() {
            self.enqueue_record_event(session, terminal_envelope);
        }
        self.persist_soon(session);
        envelope
    }

    fn enqueue_record_event(&self, session: &SessionRef, envelope: &Value) {
        if self.records.is_none() || !session.state().record_backed {
            return;
        }
        // `session.closed` is an in-process feed detach signal; persisting it
        // would mark the replayed display `sessionState: "closed"` on reopen.
        if envelope.event_type() == "session.closed" {
            return;
        }
        let bounded = bound_record_event_payload(envelope);
        let should_flush_now = {
            let mut state = session.state_mut();
            let merged = if is_stream_delta_event(&bounded) {
                state
                    .record_pending_events
                    .last()
                    .and_then(|last| merge_record_stream_delta(last, &bounded))
            } else {
                None
            };
            if let Some(merged) = merged {
                *state.record_pending_events.last_mut().expect("pending") = merged;
            } else {
                state.record_pending_events.push(bounded.clone());
            }
            should_flush_immediately(&bounded)
                || state.record_pending_events.len() >= RECORD_FLUSH_BUFFER_LIMIT
        };
        if should_flush_now {
            self.flush_records_soon(session);
        } else {
            self.schedule_record_flush(session);
        }
    }

    fn schedule_record_flush(&self, session: &SessionRef) {
        if session.closing() || session.state().record_flush_timer.is_some() {
            return;
        }
        let journal = self.clone();
        let target = session.clone();
        let timer = spawn_after(Duration::from_millis(RECORD_FLUSH_INTERVAL_MS), move || {
            target.state_mut().record_flush_timer = None;
            let journal = journal.clone();
            spawn_local(async move {
                journal.flush_records(&target).await;
            });
        });
        session.state_mut().record_flush_timer = Some(timer);
    }

    fn flush_records_soon(&self, session: &SessionRef) {
        if let Some(timer) = session.state_mut().record_flush_timer.take() {
            timer.abort();
        }
        let journal = self.clone();
        let target = session.clone();
        spawn_local(async move {
            journal.flush_records(&target).await;
        });
    }

    /// Flushes all buffered coalesced events and the latest session metadata
    /// for `session` to `chats.sqlite`. The first flush that carries a prompt
    /// writes the `sessions` row; later flushes rewrite the row whenever its
    /// metadata (title, routing, sandbox, …) changed, even without new events.
    pub async fn flush_records(&self, session: &SessionRef) {
        let Some(records) = self.records.clone() else {
            return;
        };
        if !session.state().record_backed {
            return;
        }
        if let Some(timer) = session.state_mut().record_flush_timer.take() {
            timer.abort();
        }
        let gate = session.state().record_flush_gate.clone();
        let _serialized = gate.lock().await;
        // At most one replay and one new batch. Deltas arriving during a
        // request must never merge into an already submitted event.
        let replaying = session.state().record_in_flight.is_some();
        for _ in 0..=usize::from(replaying) {
            let meta = record_row_metadata(session);
            let (session_id, row_written, start_sequence) = {
                let state = session.state();
                if state.record_in_flight.is_none()
                    && ((!state.record_row_written && !state.record_pending_events.iter().any(is_prompt_event))
                        || (state.record_pending_events.is_empty()
                            && state.record_written_meta.as_ref() == Some(&meta)))
                {
                    return;
                }
                (state.id.clone(), state.record_row_written, state.record_next_sequence)
            };
            let health = records.health();
            if !health.is_ready() && !records.can_reconnect() {
                self.warn_records_unavailable(session, &health, None);
                return;
            }
            if !row_written {
                let row = session_record_from_live(session, &meta, start_sequence - 1);
                if let Err(error) = records.create_session(row).await {
                    self.warn_records_unavailable(session, &records.health(), Some(&error.message));
                    return;
                }
                session.state_mut().record_row_written = true;
            }
            let batch = {
                let mut state = session.state_mut();
                if state.record_in_flight.is_none() {
                    state.record_in_flight = Some(RecordBatch {
                        events: std::mem::take(&mut state.record_pending_events),
                        meta,
                        updated_at: state.updated_at.clone(),
                    });
                }
                state.record_in_flight.as_ref().expect("prepared batch").clone()
            };
            let count = batch.events.len() as i64;
            let patch = record_row_patch(&batch.meta, batch.updated_at);
            let result = if count == 0 {
                records.update_session(session_id, patch).await
            } else {
                records.append_events(session_id, start_sequence, batch.events, Some(patch)).await.map(drop)
            };
            if let Err(error) = result {
                self.warn_records_unavailable(session, &records.health(), Some(&error.message));
                return;
            }
            let mut state = session.state_mut();
            state.record_next_sequence = start_sequence + count;
            state.record_written_meta = Some(batch.meta);
            state.record_in_flight = None;
        }
    }

    /// `journal.persistSoon(session)`.
    pub fn persist_soon(&self, session: &SessionRef) {
        if session.closing() || session.state().persist_timer.is_some() {
            return;
        }
        let journal = self.clone();
        let target = session.clone();
        let timer = spawn_after(Duration::from_millis(PERSIST_DEBOUNCE_MS), move || {
            target.state_mut().persist_timer = None;
            let journal = journal.clone();
            spawn_local(async move { journal.persist_now(&target).await });
        });
        session.state_mut().persist_timer = Some(timer);
    }

    /// `journal.persistNow(session)`.
    pub async fn persist_now(&self, session: &SessionRef) {
        self.flush_records(session).await;
        // A recorded conversation lives only in `chats.sqlite` (ADR-026).
        if session.state().record_backed {
            return;
        }
        let Some(provider_session_id) = session.provider_session_id() else {
            return;
        };
        let record = {
            let state = session.state();
            Obj::new()
                .set("sessionId", state.id.as_str())
                .set("workspaceRoot", state.workspace_root.as_str())
                .set("runtimeId", state.runtime_id.as_str())
                .set("runtime", state.runtime.clone())
                .set("providerSessionId", provider_session_id)
                .set(
                    "sourceScopeId",
                    state
                        .source_scope_id
                        .clone()
                        .unwrap_or_else(|| "default".into()),
                )
                .set("title", state.title.as_str())
                .set("titleSource", state.title_source.as_str())
                .set("createdAt", state.created_at.as_str())
                .set("updatedAt", state.updated_at.as_str())
                .set(
                    "terminalState",
                    terminal_state_from_control(&session.actor.control()),
                )
                .set("selectedModel", state.selected_model.clone())
                .set("selectedEffort", state.selected_effort.clone())
                .set("selectedMode", state.selected_mode.clone())
                // Once started for another computer, always started in the sandbox.
                .opt("sandboxed", state.sandboxed.then_some(true))
                .set(
                    "capabilityRevision",
                    state
                        .capabilities
                        .as_ref()
                        .and_then(|c| c.get("revision"))
                        .cloned()
                        .unwrap_or(Value::Null),
                )
                .set("lastSequence", session.sequence())
                .set("events", session.events())
                .build()
        };
        // Only adapter/native-store evidence can make a locator reopenable.
        let promote = session.state().native_persistence_confirmed;
        if let Err(error) = self.cache.save(record, promote).await {
            self.logger.warn(
                &format!(
                    "Unable to update the Agent conversation metadata catalog: {}",
                    redact_secret_text(&error.message)
                ),
                Value::Null,
            );
        }
    }
}

fn should_flush_immediately(event: &Value) -> bool {
    match event.event_type() {
        "session.started"
        | "session.resumed"
        | "session.updated"
        | "turn.started"
        | "turn.completed"
        | "turn.failed"
        | "turn.interrupted"
        | "user.message"
        | "assistant.completed"
        | "tool.completed"
        | "approval.requested"
        | "approval.resolved"
        | "question.requested"
        | "question.resolved" => true,
        "file.change.updated" => event.field("status").and_then(Value::as_str) == Some("completed"),
        "plan.updated" => event.field("completed") == Some(&Value::Bool(true)),
        _ => false,
    }
}

/// A conversation has content once a turn starts; only then is it recorded.
fn is_prompt_event(event: &Value) -> bool {
    matches!(event.event_type(), "turn.started" | "user.message")
}

/// The `sessions` row metadata a flush keeps in step with the live session.
pub fn record_row_metadata(session: &SessionRef) -> Value {
    let last_state = terminal_state_from_control(&session.actor.control());
    let state = session.state();
    let mut selection = serde_json::Map::new();
    let mut put = |key: &str, value: Option<String>| {
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            selection.insert(key.into(), Value::String(value));
        }
    };
    put("selectedEffort", state.selected_effort.clone());
    put("selectedMode", state.selected_mode.clone());
    put("modelBindingRevision", state.model_binding_revision.clone());
    put(
        "capabilityRevision",
        state
            .capabilities
            .as_ref()
            .and_then(|c| c.get("revision"))
            .and_then(Value::as_str)
            .map(str::to_string),
    );
    json!({
        "providerSessionId": state.provider_session_id,
        "title": state.title,
        "titleSource": state.title_source.as_str(),
        "model": state.selected_model,
        "selection": Value::Object(selection),
        "sandboxed": state.sandboxed,
        "sourceScopeId": state.source_scope_id,
        "lastState": last_state,
    })
}

fn meta_text(meta: &Value, key: &str) -> Option<String> {
    meta[key].as_str().map(str::to_string)
}

fn record_row_patch(meta: &Value, updated_at: String) -> ChatSessionPatch {
    // Only an explicit rename writes a custom title. A replayed snapshot
    // of an older custom name must not undo a newer rename.
    let automatic = meta["titleSource"] != "custom";
    ChatSessionPatch {
        provider_session_id: meta_text(meta, "providerSessionId").map(Some),
        title: automatic.then(|| meta_text(meta, "title")).flatten(),
        title_source: automatic.then(|| meta_text(meta, "titleSource")).flatten(),
        model: Some(meta_text(meta, "model")),
        selection: Some(meta["selection"].clone()),
        sandboxed: Some(meta["sandboxed"] == Value::Bool(true)),
        source_scope_id: meta_text(meta, "sourceScopeId").map(Some),
        last_state: meta_text(meta, "lastState"),
        updated_at: Some(updated_at),
        archived_at: None,
        deleted_at: None,
    }
}

fn session_record_from_live(
    session: &SessionRef,
    meta: &Value,
    last_sequence: i64,
) -> ChatSessionRecord {
    let state = session.state();
    ChatSessionRecord {
        id: state.id.clone(),
        workspace_root: state.workspace_root.clone(),
        provider_id: state.runtime_id.clone(),
        provider_session_id: meta_text(meta, "providerSessionId"),
        title: meta_text(meta, "title").unwrap_or_default(),
        title_source: meta_text(meta, "titleSource").unwrap_or_else(|| "placeholder".into()),
        model: meta_text(meta, "model"),
        selection: meta["selection"].clone(),
        sandboxed: meta["sandboxed"] == Value::Bool(true),
        source_scope_id: meta_text(meta, "sourceScopeId"),
        last_state: meta_text(meta, "lastState").unwrap_or_else(|| "idle".into()),
        last_sequence: last_sequence.max(0),
        created_at: state.created_at.clone(),
        updated_at: state.updated_at.clone(),
        archived_at: None,
        deleted_at: None,
    }
}
