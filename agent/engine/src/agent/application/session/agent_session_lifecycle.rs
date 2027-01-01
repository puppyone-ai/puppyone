//! `application/session/agent-session-lifecycle.mjs`: allocation, durable
//! restore, exact History open and shutdown semantics.
use super::super::agent_input_policy::{
    normalize_optional_id, normalize_optional_string, normalize_required_id, normalize_runtime_id,
    require_matching_workspace, require_sender_id, require_workspace_root,
};
use super::super::ports::{ListChatSessionsQuery, LoadedChatRecord};
use super::super::runtime_resolution::runtime_resolution_coordinator::ResolvedRuntime;
use super::agent_history_hydration::hydrate_agent_session;
use super::agent_session_open_errors::{classify_session_open_failure, session_open_failure};
use super::agent_session_runtime::AgentSessionRuntime;
use crate::agent::contract::constants::AGENT_IDLE_DISCONNECT_REASON;
use crate::agent::contract::js::{self, Obj};
use crate::agent::domain::agent_error::{AgentError, AgentErrorCode, AgentResult};
use crate::agent::domain::agent_events::redact_secret_text;
use crate::agent::domain::agent_session_model::{
    SessionRecordInput, SessionRef, apply_provider_session, create_agent_session_record,
    persisted_record_from_session, session_metadata, session_snapshot,
};
use crate::agent::runtime::agent_operation_error::sanitize_agent_operation_error;
use crate::agent::runtime::agent_runtime_port::is_agent_provider_session_unavailable_error;
use crate::agent::runtime::sender::Sender;
use crate::agent::runtime::tasks::shared;
use crate::agent::storage::legacy_session_format::resolve_persisted_runtime_id;
use futures_util::future::join_all;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Weak};
use tokio::sync::{Mutex, OwnedMutexGuard};

#[derive(Clone)]
pub struct AgentSessionLifecycle {
    runtime: AgentSessionRuntime,
    openings: Rc<RefCell<HashMap<String, Weak<Mutex<()>>>>>,
}

impl AgentSessionLifecycle {
    pub fn new(runtime: AgentSessionRuntime) -> Self {
        Self {
            runtime,
            openings: Rc::default(),
        }
    }

    // A read can install a record-backed actor too. Serialize both paths by
    // business ID, not by sender. Waiters re-check identity and permissions;
    // cancellation releases the guard, and unrelated chats never wait.
    async fn opening(&self, key: String) -> OwnedMutexGuard<()> {
        let gate = {
            let mut openings = self.openings.borrow_mut();
            openings.retain(|_, gate| gate.strong_count() != 0);
            let slot = openings.entry(key).or_default();
            slot.upgrade().unwrap_or_else(|| {
                let gate = Arc::new(Mutex::new(()));
                *slot = Arc::downgrade(&gate);
                gate
            })
        };
        gate.lock_owned().await
    }

    /// `lifecycle.createSession(sender, request, workspaceRoot)`.
    pub async fn create_session(
        &self,
        sender: &Sender,
        request: &Value,
        workspace_root: &str,
    ) -> AgentResult<Value> {
        let owner_id = require_sender_id(sender)?;
        require_workspace_root(Some(workspace_root))?;
        let selected = self
            .runtime
            .resolve_runtime_for_operation(request.get("runtimeId"), workspace_root, "create")
            .await?;
        let selected_runtime_id = selected.descriptor["id"].as_str().unwrap_or("");
        let lease_owner = normalize_optional_id(request.get("itemId"))
            .or_else(|| normalize_optional_id(request.get("controllerId")));
        let store = self.runtime.store();
        // A paired channel serves many independent chats and has no implicit
        // tab lease. Creating a sibling must not evict an idle actor while
        // another viewer is reading it or resolving its native runtime.
        if !sender.is_owner_channel() || lease_owner.is_some() {
            store.discard_retired(
                owner_id,
                workspace_root,
                (!selected_runtime_id.is_empty()).then_some(selected_runtime_id),
                lease_owner.as_deref(),
            );
        }
        let session = create_agent_session_record(SessionRecordInput {
            id: uuid::Uuid::new_v4().to_string(),
            owner_id,
            sender: sender.clone(),
            workspace_root: workspace_root.to_string(),
            runtime_id: selected.descriptor["id"].as_str().unwrap_or("").to_string(),
            runtime: Some(selected.descriptor.clone()),
            model: normalize_optional_string(request.get("model")),
            effort: normalize_optional_string(request.get("effort")),
            mode: normalize_optional_string(request.get("mode")),
            events: Vec::new(),
            sequence: 0,
            created_at: None,
            title: None,
            terminal_state: None,
        })?;
        session.set_lease_owner(lease_owner);
        if store.is_remote_guest(owner_id) {
            session.state_mut().sandboxed = true;
        }
        store.add(&session)?;
        // Before the native bootstrap: a recorded conversation never binds
        // its native identity into the metadata catalog.
        self.runtime.journal().register_session(&session);
        let result = async {
            let adapter = self
                .runtime
                .create_adapter_for_session(&session, &selected.readiness)?;
            session.state_mut().adapter = Some(adapter);
            let booted = self
                .runtime
                .bootstrap_native_session(&session, &selected, "create", None)
                .await?;
            apply_provider_session(&session, &booted.provider_session);
            self.runtime.finish_native_session(&session)?;
            self.record_runtime_success(&session, &selected, &booted.inspection);
            if !session.state().lifecycle_event_seen {
                self.runtime.journal().emit(
                    &session,
                    json!({
                        "type": "session.started",
                        "providerSessionId": session.provider_session_id(),
                        "payload": session_metadata(&session, None),
                    }),
                );
            }
            self.runtime.journal().persist_soon(&session);
            Ok(session_snapshot(&session))
        }
        .await;
        match result {
            Ok(snapshot) => Ok(snapshot),
            Err(error) => {
                self.record_runtime_failure(&session, &error);
                let _ = self
                    .runtime
                    .close_session_record(&session, false, false)
                    .await;
                Err(sanitize_agent_operation_error(error))
            }
        }
    }

    /// `lifecycle.resumeSession(sender, request, workspaceRoot)`.
    pub async fn resume_session(
        &self,
        sender: &Sender,
        request: &Value,
        workspace_root: &str,
    ) -> AgentResult<Value> {
        let owner_id = require_sender_id(sender)?;
        require_workspace_root(Some(workspace_root))?;
        let store = self.runtime.store();
        let requested_session_id = normalize_optional_id(request.get("sessionId"));
        let requested_runtime = normalize_runtime_id(request.get("runtimeId"));
        let lease_owner = normalize_optional_id(request.get("itemId"))
            .or_else(|| normalize_optional_id(request.get("controllerId")));
        let key = match requested_session_id.as_deref() {
            Some(id) => format!("id:{id}"),
            None => format!(
                "latest:{owner_id}\0{workspace_root}\0{}\0{}",
                requested_runtime.as_deref().unwrap_or(""),
                lease_owner.as_deref().unwrap_or("")
            ),
        };
        let _opening = self.opening(key).await;
        let requested_live = requested_session_id.as_deref().and_then(|id| store.get(id));
        if let Some(live) = &requested_live {
            let owned = self
                .runtime
                .require_accessible_session(sender, Some(&Value::from(live.id())))?;
            require_matching_workspace(&owned.workspace_root(), Some(workspace_root))?;
            if let Some(expected_runtime) = requested_runtime.as_deref()
                && expected_runtime != owned.runtime_id().as_str()
            {
                return Err(AgentError::new("Agent runtime does not match the session."));
            }
            if !owned.provider_exited() {
                return Ok(session_snapshot(&owned));
            }
            store.require_resume_owner(sender, &owned)?;
            if owned.provider_session_id().is_none() {
                return Err(AgentError::new(
                    "This chat has no native conversation to resume.",
                ));
            }
        }
        if requested_session_id.is_none()
            && let Some(connected) = store.find_owned(
                owner_id,
                workspace_root,
                requested_runtime.as_deref(),
                lease_owner.as_deref(),
                true,
            )
        {
            return Ok(session_snapshot(&connected));
        }
        let cache = self.runtime.cache().clone();
        // Keep the retired actor registered until runtime resolution succeeds.
        // Even a paired caller must retain its original sender and lease.
        let retired = if requested_session_id.is_some() {
            requested_live
        } else {
            store
                .find_owned(
                    owner_id,
                    workspace_root,
                    requested_runtime.as_deref(),
                    lease_owner.as_deref(),
                    false,
                )
                .filter(|s| s.provider_exited() && s.provider_session_id().is_some())
        };
        let mut record_backed = false;
        let mut record_next_sequence = 1i64;
        let mut record_row_written = false;
        let mut record_written_meta = None;
        let mut record_pending_events = Vec::new();
        let mut record_in_flight = None;
        let persisted = match &retired {
            Some(retired) => {
                record_backed = retired.state().record_backed;
                Some(persisted_record_from_session(retired))
            }
            None => {
                let from_catalog = match &requested_session_id {
                    Some(_) => None,
                    None => {
                        cache
                            .find_latest(workspace_root.to_string(), requested_runtime.clone())
                            .await?
                    }
                };
                // By id: the record wins. Latest: the newer of the newest
                // recorded conversation and the catalog's latest.
                let recorded_id = match &requested_session_id {
                    Some(id) => Some(id.clone()),
                    None => {
                        self.latest_recorded_id(
                            workspace_root,
                            requested_runtime.as_deref(),
                            from_catalog.as_ref(),
                        )
                        .await
                    }
                };
                let from_records = match recorded_id {
                    Some(id) => self.load_recorded(&id, workspace_root).await,
                    None => None,
                };
                if let Some(loaded) = from_records {
                    record_backed = true;
                    record_row_written = true;
                    record_next_sequence = loaded.session.last_sequence + 1;
                    Some(persisted_value_from_chat_record(
                        &loaded,
                        self.static_runtime_descriptor(&loaded.session.provider_id),
                    ))
                } else if let Some(id) = &requested_session_id {
                    cache
                        .find_by_id(id.clone(), Some(workspace_root.to_string()))
                        .await?
                } else {
                    from_catalog
                }
            }
        };
        let Some(persisted) = persisted else {
            return Ok(Value::Null);
        };
        let session_id = persisted["sessionId"].as_str().unwrap_or("").to_string();
        let _resolved_id = if requested_session_id.is_none() {
            Some(self.opening(format!("id:{session_id}")).await)
        } else {
            None
        };
        // A concurrent explicit open may have installed the catalog candidate
        // while we looked up "latest". Never turn an implicit lookup into a
        // cross-owner takeover, or install a second actor over a retired one.
        if requested_session_id.is_none()
            && let Some(current) = store.get(&session_id)
            && (current.owner_id != owner_id || (current.provider_exited() && retired.is_none()))
        {
            return Ok(Value::Null);
        }
        if let Some(existing) = store.get(&session_id).filter(|s| !s.provider_exited()) {
            let owned = self
                .runtime
                .require_accessible_session(sender, Some(&Value::from(existing.id())))?;
            require_matching_workspace(&owned.workspace_root(), Some(workspace_root))?;
            if let Some(expected_runtime) = requested_runtime.as_deref()
                && expected_runtime != owned.runtime_id().as_str()
            {
                return if requested_session_id.is_some() {
                    Err(AgentError::new("Agent runtime does not match the session."))
                } else {
                    Ok(Value::Null)
                };
            }
            if requested_session_id.is_none()
                && let Some(expected_lease) = lease_owner.as_deref()
                && owned.lease_owner().as_deref() != Some(expected_lease)
            {
                return Ok(Value::Null);
            }
            return Ok(session_snapshot(&owned));
        }
        let runtime_id = resolve_persisted_runtime_id(&persisted, requested_runtime.as_deref());
        if let Some(expected_runtime) = requested_runtime.as_deref()
            && expected_runtime != runtime_id.as_str()
        {
            return if requested_session_id.is_some() {
                Err(AgentError::new("Agent runtime does not match the session."))
            } else {
                Ok(Value::Null)
            };
        }
        let selected = self
            .runtime
            .resolve_runtime_for_operation(
                Some(&Value::from(runtime_id.as_str())),
                workspace_root,
                "resume",
            )
            .await?;
        let text = |key: &str| normalize_optional_string(persisted.get(key));
        if sender.is_destroyed() || (record_backed && text("providerSessionId").is_none()) {
            return Err(AgentError::new(
                "This saved conversation cannot be resumed.",
            ));
        }
        let owner = retired.as_ref().map_or(sender, |old| &old.sender);
        let session = create_agent_session_record(SessionRecordInput {
            id: session_id.clone(),
            owner_id: owner.id(),
            sender: owner.clone(),
            workspace_root: workspace_root.to_string(),
            runtime_id: runtime_id.clone(),
            runtime: Some(selected.descriptor.clone()),
            model: text("selectedModel"),
            effort: text("selectedEffort"),
            mode: text("selectedMode"),
            events: persisted["events"].as_array().cloned().unwrap_or_default(),
            sequence: persisted["lastSequence"].as_i64().unwrap_or(0),
            created_at: persisted["createdAt"].as_str().map(str::to_string),
            title: persisted["title"].as_str().map(str::to_string),
            terminal_state: Some(
                persisted["terminalState"]
                    .as_str()
                    .filter(|t| !t.is_empty())
                    .unwrap_or("idle")
                    .to_string(),
            ),
        })?;
        if let Some(old) = &retired {
            // Join an in-flight final flush before inheriting its sequence.
            self.runtime.journal().flush_records(old).await;
            store.require_resume_owner(sender, old)?;
            if !store.is_current(old) || !old.provider_exited() {
                return Err(AgentError::new("The conversation changed while reopening."));
            }
            let previous = old.state();
            record_next_sequence = previous.record_next_sequence;
            record_row_written = previous.record_row_written;
            record_written_meta = previous.record_written_meta.clone();
            record_pending_events = previous.record_pending_events.clone();
            record_in_flight = previous.record_in_flight.clone();
        }
        session.set_lease_owner(match &retired {
            Some(old) if old.owner_id != owner_id => old.lease_owner(),
            Some(old) => lease_owner.or_else(|| old.lease_owner()),
            None => lease_owner,
        });
        {
            let display_name = session.runtime_display_name();
            let mut state = session.state_mut();
            state.title_source = crate::agent::domain::session_title::TitleSource::from_persisted(
                persisted["titleSource"].as_str(),
                &state.title,
                &display_name,
            );
            state.title_needs_refinement = state.title_source
                == crate::agent::domain::session_title::TitleSource::Placeholder
                || (state.title_source
                    == crate::agent::domain::session_title::TitleSource::ProvisionalPrompt
                    && crate::agent::domain::session_title::is_low_signal_prompt(&state.title));
            state.provider_session_id = persisted["providerSessionId"].as_str().map(str::to_string);
            state.model_binding_revision = persisted["modelBindingRevision"]
                .as_str()
                .map(str::to_string);
            state.source_scope_id = Some(
                persisted["sourceScopeId"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("default")
                    .to_string(),
            );
            // A conversation started for another computer stays sandboxed for
            // good, and anything reopened on another computer's behalf starts
            // sandboxed: a native process outside the sandbox never takes its turns.
            state.sandboxed =
                persisted["sandboxed"] == Value::Bool(true) || store.is_remote_guest(owner_id);
            state.record_backed = record_backed;
            state.record_next_sequence = record_next_sequence.max(1);
            state.record_row_written = record_row_written;
            state.record_written_meta = record_written_meta;
            state.record_pending_events = record_pending_events;
            state.record_in_flight = record_in_flight;
        }
        if let Some(old) = &retired {
            // No await between removing this exact actor and installing its replacement.
            store
                .take_retired(
                    old.owner_id,
                    workspace_root,
                    Some(&session_id),
                    Some(&runtime_id),
                    None,
                )
                .ok_or_else(|| AgentError::new("The conversation changed while reopening."))?;
        }
        store.add(&session)?;
        let thread_id = session.provider_session_id();
        let result = async {
            let adapter = self
                .runtime
                .create_adapter_for_session(&session, &selected.readiness)?;
            session.state_mut().adapter = Some(adapter);
            let booted = self
                .runtime
                .bootstrap_native_session(&session, &selected, "resume", thread_id.clone())
                .await?;
            apply_provider_session(&session, &booted.provider_session);
            self.record_runtime_success(&session, &selected, &booted.inspection);
            if record_backed {
                // Record-backed conversations already loaded their canonical
                // events from `chats.sqlite`; do not re-hydrate from the native
                // CLI and duplicate recorded turns.
                session.state_mut().history_coverage = Some("complete".into());
                session.actor.dispatch(json!({
                    "type": "history.loaded",
                    "coverage": "complete",
                    "reason": null,
                }))?;
            } else {
                // Legacy conversations still reconcile against native objects.
                hydrate_agent_session(&session, self.runtime.journal(), None).await?;
            }
            self.runtime.finish_native_session(&session)?;
            if !session.state().lifecycle_event_seen {
                self.runtime.journal().emit(
                    &session,
                    json!({
                        "type": "session.resumed",
                        "providerSessionId": session.provider_session_id(),
                        "payload": session_metadata(&session, None),
                    }),
                );
            }
            self.runtime.journal().persist_soon(&session);
            Ok(session_snapshot(&session))
        }
        .await;
        match result {
            Ok(snapshot) => Ok(snapshot),
            Err(error) => {
                self.record_runtime_failure(&session, &error);
                let _ = self
                    .runtime
                    .close_session_record(&session, false, false)
                    .await;
                if let Some(old) = retired.filter(|old| {
                    !old.sender.is_destroyed()
                        && store.get(&session_id).is_none()
                        && !old.closing()
                        && (record_backed || !is_agent_provider_session_unavailable_error(&error))
                }) {
                    store.add(&old)?;
                    if old.state().record_in_flight.is_some() || !old.state().record_pending_events.is_empty() {
                        self.runtime.journal().persist_soon(&old);
                    }
                }
                if is_agent_provider_session_unavailable_error(&error) && !record_backed {
                    if cache.supports("markUnavailable") {
                        cache.mark_unavailable(session_id.clone()).await?;
                    } else {
                        cache.remove(session_id.clone()).await?;
                    }
                    self.runtime.logger().warn(
                        &format!(
                            "Discarded unavailable {runtime_id} session metadata; a new native session will be created on demand."
                        ),
                        Value::Null,
                    );
                    return Ok(Value::Null);
                }
                Err(sanitize_agent_operation_error(error))
            }
        }
    }

    /// `lifecycle.openSession(sender, request, workspaceRoot)`.
    pub async fn open_session(
        &self,
        sender: &Sender,
        request: &Value,
        workspace_root: &str,
    ) -> AgentResult<Value> {
        require_workspace_root(Some(workspace_root))?;
        let session_id = normalize_required_id(request.get("sessionId"), "Agent session id")?;
        let _opening = self.opening(format!("id:{session_id}")).await;
        let runtime_id = normalize_runtime_id(request.get("runtimeId"));
        let lease_owner = normalize_optional_id(request.get("itemId"))
            .or_else(|| normalize_optional_id(request.get("controllerId")));
        let store = self.runtime.store();
        // An idle actor still owns its transcript, even before its first
        // record flush. Reading it must neither register a copy nor wake a CLI.
        if let Some(live) = store.get(&session_id) {
            let opened = (|| {
                let owned = self
                    .runtime
                    .require_accessible_session(sender, Some(&Value::from(live.id())))?;
                require_matching_workspace(&owned.workspace_root(), Some(workspace_root))?;
                Ok::<_, AgentError>(owned)
            })();
            return Ok(match opened {
                Ok(owned) if Some(owned.runtime_id()) != runtime_id => session_open_failure(
                    "SESSION_NOT_FOUND",
                    "Agent runtime does not match the session.",
                    false,
                ),
                Ok(owned) => json!({ "status": "opened", "snapshot": session_snapshot(&owned) }),
                Err(error) => classify_session_open_failure(&error),
            });
        }
        if let Some(records) = self.runtime.chat_records() {
            match records
                .load_session_with_events(session_id.clone(), Some(workspace_root.to_string()))
                .await
            {
                Ok(Some(loaded)) => {
                    if let Some(expected_runtime) = runtime_id.as_deref()
                        && expected_runtime != loaded.session.provider_id.as_str()
                    {
                        return Ok(session_open_failure(
                            "SESSION_NOT_FOUND",
                            "Agent runtime does not match the session.",
                            false,
                        ));
                    }
                    return match self.open_record_backed_session(sender, loaded, lease_owner) {
                        Ok(snapshot) => Ok(json!({ "status": "opened", "snapshot": snapshot })),
                        Err(error) => Ok(classify_session_open_failure(&error)),
                    };
                }
                Ok(None) => {}
                Err(error) => {
                    self.runtime.logger().warn(
                        &format!(
                            "Unable to read chat records while opening session: {}",
                            error.message
                        ),
                        Value::Null,
                    );
                }
            }
        }
        let persisted = self
            .runtime
            .cache()
            .find_by_id(session_id.clone(), Some(workspace_root.to_string()))
            .await?;
        let unavailable = || {
            session_open_failure(
                "SESSION_NOT_FOUND",
                "This saved Agent session is no longer available.",
                false,
            )
        };
        let Some(persisted) = persisted else {
            return Ok(unavailable());
        };
        if persisted["availability"] != "available"
            || Some(resolve_persisted_runtime_id(
                &persisted,
                runtime_id.as_deref(),
            )) != runtime_id
        {
            return Ok(unavailable());
        }
        let request = json!({ "sessionId": session_id, "runtimeId": runtime_id });
        drop(_opening); // Legacy opening delegates to the same ID gate.
        match self.resume_session(sender, &request, workspace_root).await {
            Ok(snapshot) if !snapshot.is_null() => {
                Ok(json!({ "status": "opened", "snapshot": snapshot }))
            }
            Ok(_) => Ok(unavailable()),
            Err(error) => Ok(classify_session_open_failure(&error)),
        }
    }

    /// `lifecycle.closeSession(sender, request, workspaceRoot)`.
    pub async fn close_session(
        &self,
        sender: &Sender,
        request: &Value,
        workspace_root: Option<&str>,
    ) -> AgentResult<Value> {
        let store = self.runtime.store();
        if store.was_closed(sender, request, workspace_root) {
            return Ok(json!({ "sessionId": request["sessionId"], "closed": true }));
        }
        let session = self
            .runtime
            .require_owned_session(sender, request.get("sessionId"))?;
        if request["instanceId"]
            .as_str()
            .is_some_and(|i| !i.is_empty())
        {
            store.assert_instance(sender, request, workspace_root, false)?;
        }
        require_matching_workspace(&session.workspace_root(), workspace_root)?;
        let remove = crate::agent::contract::js::truthy_opt(request.get("removePersistence"));
        self.runtime
            .close_session_record(&session, !remove, remove)
            .await?;
        Ok(json!({ "sessionId": session.id(), "closed": true }))
    }

    async fn close_all_of(&self, sessions: Vec<SessionRef>) -> Vec<AgentResult<()>> {
        join_all(
            sessions
                .iter()
                .map(|session| self.runtime.close_session_record(session, true, false)),
        )
        .await
    }

    /// `lifecycle.closeSessionsForWindow(webContentsId)`.
    pub async fn close_sessions_for_window(&self, owner_id: u64) -> AgentResult<()> {
        let sessions: Vec<SessionRef> = self
            .runtime
            .store()
            .values()
            .into_iter()
            .filter(|s| s.owner_id == owner_id)
            .collect();
        for result in self.close_all_of(sessions).await {
            result?;
        }
        if let Some(store) = self
            .runtime
            .attachments()
            .filter(|a| a.supports("revokeOwner"))
        {
            store.revoke_owner(owner_id).await?;
        }
        Ok(())
    }

    /// `lifecycle.closeSessionsForWorkspaceRoot(webContentsId, workspaceRoot)`.
    #[cfg(test)]
    pub async fn close_sessions_for_workspace_root(
        &self,
        owner_id: u64,
        workspace_root: &str,
    ) -> AgentResult<usize> {
        require_workspace_root(Some(workspace_root))?;
        let matching: Vec<SessionRef> = self
            .runtime
            .store()
            .values()
            .into_iter()
            .filter(|s| s.owner_id == owner_id && s.workspace_root() == workspace_root)
            .collect();
        let count = matching.len();
        for result in self.close_all_of(matching).await {
            result?;
        }
        if let Some(store) = self
            .runtime
            .attachments()
            .filter(|a| a.supports("revokeWorkspace"))
        {
            store
                .revoke_workspace(owner_id, workspace_root.to_string())
                .await?;
        }
        Ok(count)
    }

    /// `lifecycle.closeAll()`.
    pub async fn close_all(&self) -> AgentResult<()> {
        let sessions = self.close_all_of(self.runtime.store().values()).await;
        self.runtime.coordinator().clear();
        let attachments = match self.runtime.attachments() {
            Some(store) => store.close().await,
            None => Ok(()),
        };
        let chat_records = match self.runtime.chat_records() {
            Some(records) => records.close().await,
            None => Ok(()),
        };
        let registry = shared(self.runtime.registry().dispose()).await;
        let failed = sessions.iter().any(Result::is_err)
            || attachments.is_err()
            || chat_records.is_err()
            || registry.is_err();
        if failed {
            return Err(AgentError::new(
                "Agent shutdown could not release every resource.",
            ));
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn get_retained_session_count(&self) -> usize {
        self.runtime.store().size()
    }

    #[cfg(test)]
    pub fn get_session_count(&self) -> usize {
        self.runtime.store().active_count()
    }

    fn record_runtime_success(
        &self,
        session: &SessionRef,
        selected: &ResolvedRuntime,
        inspection: &Value,
    ) {
        self.runtime.coordinator().record_operation_success(
            &session.runtime_id(),
            &session.workspace_root(),
            &selected.readiness,
            &selected.descriptor,
            inspection,
        );
    }

    fn record_runtime_failure(&self, session: &SessionRef, error: &AgentError) {
        if is_agent_provider_session_unavailable_error(error)
            || error.is_code(AgentErrorCode::HistorySourceChanged)
        {
            return;
        }
        self.runtime
            .coordinator()
            .record_operation_failure(&session.runtime_id(), &session.workspace_root());
    }

    /// Reads one recorded conversation. A read failure is logged and treated
    /// as "not recorded" so the catalog path still works.
    async fn load_recorded(
        &self,
        session_id: &str,
        workspace_root: &str,
    ) -> Option<LoadedChatRecord> {
        let records = self.runtime.chat_records()?;
        match records
            .load_session_with_events(session_id.to_string(), Some(workspace_root.to_string()))
            .await
        {
            Ok(found) => found,
            Err(error) => {
                self.runtime.logger().warn(
                    &format!(
                        "Unable to read chat records during resume: {}",
                        redact_secret_text(&error.message)
                    ),
                    Value::Null,
                );
                None
            }
        }
    }

    /// The newest recorded conversation in `workspace_root` (for `runtime_id`)
    /// when it is newer than the catalog's latest.
    async fn latest_recorded_id(
        &self,
        workspace_root: &str,
        runtime_id: Option<&str>,
        catalog_latest: Option<&Value>,
    ) -> Option<String> {
        let records = self.runtime.chat_records()?;
        let newest = records
            .list_sessions(ListChatSessionsQuery {
                workspace_root: Some(workspace_root.to_string()),
                provider_id: runtime_id.map(str::to_string),
                limit: Some(1),
                ..Default::default()
            })
            .await
            .ok()?
            .into_iter()
            .next()?;
        let catalog_updated = catalog_latest
            .and_then(|latest| latest["updatedAt"].as_str())
            .unwrap_or("");
        (newest.updated_at.as_str() > catalog_updated).then_some(newest.id)
    }

    fn static_runtime_descriptor(&self, provider_id: &str) -> Value {
        self.runtime
            .registry()
            .descriptors()
            .into_iter()
            .find(|descriptor| descriptor["id"].as_str() == Some(provider_id))
            .unwrap_or_else(|| {
                json!({
                    "id": provider_id,
                    "displayName": provider_id,
                    "kind": "native-cli",
                })
            })
    }

    /// Opens a recorded conversation directly from `chats.sqlite` without
    /// running discovery or launching any native CLI process. The session
    /// enters the settled idle-disconnect state so the UI renders its complete
    /// transcript immediately and lazily attaches the CLI only when the user
    /// submits a follow-up turn.
    fn open_record_backed_session(
        &self,
        sender: &Sender,
        loaded: LoadedChatRecord,
        lease_owner: Option<String>,
    ) -> AgentResult<Value> {
        let owner_id = require_sender_id(sender)?;
        let store = self.runtime.store();
        let descriptor = self.static_runtime_descriptor(&loaded.session.provider_id);
        let replay_events = replay_envelopes_from_chat_record(&loaded);
        let session = create_agent_session_record(SessionRecordInput {
            id: loaded.session.id.clone(),
            owner_id,
            sender: sender.clone(),
            workspace_root: loaded.session.workspace_root.clone(),
            runtime_id: loaded.session.provider_id.clone(),
            runtime: Some(descriptor),
            model: loaded.session.model.clone(),
            effort: selection_text(&loaded.session.selection, "selectedEffort"),
            mode: selection_text(&loaded.session.selection, "selectedMode"),
            events: replay_events,
            sequence: loaded.session.last_sequence,
            created_at: Some(loaded.session.created_at.clone()),
            title: Some(loaded.session.title.clone()),
            terminal_state: Some(loaded.session.last_state.clone()),
        })?;
        session.set_lease_owner(lease_owner);
        {
            let display_name = session.runtime_display_name();
            let mut state = session.state_mut();
            state.title_source = crate::agent::domain::session_title::TitleSource::from_persisted(
                Some(loaded.session.title_source.as_str()),
                &state.title,
                &display_name,
            );
            state.title_needs_refinement = state.title_source
                == crate::agent::domain::session_title::TitleSource::Placeholder
                || (state.title_source
                    == crate::agent::domain::session_title::TitleSource::ProvisionalPrompt
                    && crate::agent::domain::session_title::is_low_signal_prompt(&state.title));
            state.provider_session_id = loaded.session.provider_session_id.clone();
            state.updated_at = loaded.session.updated_at.clone();
            state.model_binding_revision =
                selection_text(&loaded.session.selection, "modelBindingRevision");
            state.source_scope_id = Some(
                loaded
                    .session
                    .source_scope_id
                    .clone()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "default".into()),
            );
            state.history_coverage = Some("complete".into());
            state.native_persistence_confirmed = loaded.session.provider_session_id.is_some();
            // A conversation started for another computer stays sandboxed for
            // good, and anything reopened on another computer's behalf starts
            // sandboxed: a native process outside the sandbox never takes its turns.
            state.sandboxed = loaded.session.sandboxed || store.is_remote_guest(owner_id);
            state.record_backed = true;
            state.record_row_written = true;
            state.record_next_sequence = loaded.session.last_sequence + 1;
            if let Some(model) = loaded.session.model.as_deref().filter(|m| !m.is_empty()) {
                state.models = vec![json!({
                    "id": model,
                    "model": model,
                    "displayName": model,
                    "isDefault": true,
                })];
            }
        }
        session.actor.dispatch(json!({
            "type": "history.loaded",
            "coverage": "complete",
            "reason": null,
        }))?;
        // A record that ends inside a turn was cut off: the app closed or
        // crashed mid-turn. The host that ran that turn is gone, so nothing
        // will ever finish it. Record it as interrupted; otherwise its outcome
        // stays unknown and the conversation can never continue.
        // It worked until its last recorded event, not until this reopening.
        let execution = session.typed_control().execution;
        let cut_off = execution.active_turn_id.or(execution.uncertain_turn_id);
        if let Some(turn_id) = cut_off.filter(|t| !t.is_empty()) {
            let at = |event: &crate::agent::application::ports::ChatEventRecord| {
                crate::clock::date_parse(&event.emitted_at)
            };
            let started = loaded
                .events
                .iter()
                .find(|e| e.kind == "turn.started" && e.turn_id.as_deref() == Some(&turn_id))
                .and_then(at);
            let last = loaded.events.last().and_then(at);
            let worked = started.zip(last).map(|(a, b)| (b - a).max(0));
            self.runtime.journal().emit(
                &session,
                json!({
                    "type": "turn.interrupted",
                    "turnId": turn_id,
                    "payload": { "status": "interrupted", "durationMs": worked },
                }),
            );
        }
        session.actor.dispatch(json!({
            "type": "adapter.exited",
            "reason": AGENT_IDLE_DISCONNECT_REASON,
        }))?;
        // Opening alone rewrites nothing: the row already holds this metadata.
        let opened_meta =
            crate::agent::application::agent_event_journal::record_row_metadata(&session);
        session.state_mut().record_written_meta = Some(opened_meta);
        if let Some(records) = self.runtime.chat_records() {
            let health = records.health();
            if !health.is_ready() {
                self.runtime
                    .journal()
                    .warn_records_unavailable(&session, &health, None);
            }
        }
        store.add(&session)?;
        Ok(session_snapshot(&session))
    }
}

fn replay_envelopes_from_chat_record(loaded: &LoadedChatRecord) -> Vec<Value> {
    loaded
        .events
        .iter()
        .map(|row| js::with(&row.envelope, "sequence", row.sequence))
        .collect()
}

fn selection_text(selection: &Value, key: &str) -> Option<String> {
    selection[key]
        .as_str()
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// The catalog-shaped record the resume path reads. Every routing and safety
/// field the catalog carries comes from the `sessions` row.
fn persisted_value_from_chat_record(loaded: &LoadedChatRecord, runtime: Value) -> Value {
    let s = &loaded.session;
    Obj::new()
        .set("sessionId", s.id.as_str())
        .set("workspaceRoot", s.workspace_root.as_str())
        .set("runtimeId", s.provider_id.as_str())
        .set("runtime", runtime)
        .set("provider", s.provider_id.as_str())
        .set("providerSessionId", s.provider_session_id.clone())
        .set("sourceScopeId", s.source_scope_id.clone())
        .set("title", s.title.as_str())
        .set("titleSource", s.title_source.as_str())
        .set("createdAt", s.created_at.as_str())
        .set("updatedAt", s.updated_at.as_str())
        .set("terminalState", s.last_state.as_str())
        .set("selectedModel", s.model.clone())
        .set(
            "selectedEffort",
            selection_text(&s.selection, "selectedEffort"),
        )
        .set("selectedMode", selection_text(&s.selection, "selectedMode"))
        .opt(
            "modelBindingRevision",
            selection_text(&s.selection, "modelBindingRevision"),
        )
        .opt(
            "capabilityRevision",
            selection_text(&s.selection, "capabilityRevision"),
        )
        .opt("sandboxed", s.sandboxed.then_some(true))
        .set("lastSequence", s.last_sequence)
        .set("events", replay_envelopes_from_chat_record(loaded))
        .set("availability", "available")
        .build()
}
