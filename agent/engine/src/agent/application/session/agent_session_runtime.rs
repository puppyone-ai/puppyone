//! `application/session/agent-session-runtime.mjs`: owns the lifecycle of
//! one live Harness adapter and projects its callbacks into the
//! provider-neutral session model. It does not decide which persisted
//! session to open or which user command to execute.
use crate::agent::runtime::agent_runtime_port::{ProviderSessionRecord};
use crate::agent::runtime::adapter_commands::{SessionResume, SessionSelection};
use super::super::agent_event_journal::AgentEventJournal;
use super::super::agent_input_policy::{assert_authenticated, normalize_runtime_id};
use super::super::agent_reference_policy::{
    revoke_active_agent_references, scrub_private_reference_paths,
};
use super::super::agent_session_store::AgentSessionStore;
use super::super::ports::{AttachmentStore, Logger, SessionCache};
use super::super::processes::agent_process_supervisor::AgentProcessSupervisor;
use super::super::runtime_resolution::runtime_resolution_coordinator::{
    ResolvedRuntime, RuntimeResolutionCoordinator,
};
use super::title_summarizer::SessionTitleSummarizer;
use crate::agent::contract::constants::AGENT_IDLE_DISCONNECT_REASON;
use crate::agent::contract::dto::{
    AgentEventKind, EventPayload, NormalizedAdapterEvent, SessionLifecyclePayload,
    TranscriptMessage,
};
use crate::agent::contract::js::{self, Obj};
use crate::agent::contract::session_port::{
    ArtifactSource, extract_explicit_markdown_artifact_paths, normalize_artifact_rel_path,
};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use po_workspace::workspace::hosts::agent_session::{PendingArtifactSnapshot, can_scan};
use crate::agent::domain::agent_events::redact_secret_text;
use crate::agent::domain::agent_session_control::is_agent_execution_settled;
use crate::agent::domain::agent_session_model::{
    SessionRef, apply_inspection, apply_provider_session, is_placeholder_session_title,
    persisted_record_from_session,
};
use crate::agent::domain::session_title::{
    TitleSource, TitleSummaryInput, clean_provisional_title, evaluate_summary_readiness,
    is_low_signal_prompt, native_title_grace_ms, sanitize_generated_title,
};
use crate::agent::runtime::agent_runtime_port::{
    AdapterCapability, AdapterEventMessage, AdapterExitInfo, AdapterOptions, AgentRuntimeAdapter,
    BootstrapKind, PersistedSessionIdentity, SessionBootstrapRequest,
    assert_agent_runtime_inspection,
};
use crate::agent::runtime::agent_runtime_registry::AgentRuntimeRegistry;
use crate::agent::runtime::agent_session_history_port::resolve_agent_session_history_port;
use crate::agent::runtime::history_source_scope::assert_history_source_scope;
use crate::agent::runtime::tasks::{SharedTask, shared, spawn_after};
use crate::clock;
use crate::text;
use serde_json::{Value, json};
use std::rc::{Rc, Weak};
use std::time::Duration;
use tokio::task::spawn_local;

pub(crate) const INTERRUPT_CONFIRMATION_TIMEOUT_MS: u64 = 5_000;
const MAX_TURN_DURATION_MS: f64 = 30.0 * 24.0 * 60.0 * 60.0 * 1_000.0;
const MAX_TITLE_SUMMARY_ATTEMPTS: u8 = 2;

/// What `bootstrapNativeSession` reports.
pub struct Bootstrapped {
    pub inspection: Value,
    pub provider_session: ProviderSessionRecord,
}

struct Inner {
    registry: AgentRuntimeRegistry,
    coordinator: RuntimeResolutionCoordinator,
    supervisor: AgentProcessSupervisor,
    store: AgentSessionStore,
    cache: Rc<dyn SessionCache>,
    attachments: Option<Rc<dyn AttachmentStore>>,
    logger: Rc<dyn Logger>,
    journal: AgentEventJournal,
    title_summarizer: Option<Rc<dyn SessionTitleSummarizer>>,
    title_grace_override: Option<Duration>,
}

/// Names the conversation by its prompt right away (a cleaned, sidebar-sized
/// provisional title) while a native or AI summary may still replace it. A
/// low-signal first prompt ("?", "hi") is upgraded by the next substantive one.
/// Runs whichever way `turn.started` arrives (from the adapter, or emitted by
/// the start transaction), so the recorded title never stays a placeholder.
pub(crate) fn apply_provisional_title(session: &SessionRef, prompt: &str) {
    let Some(title) = clean_provisional_title(prompt) else {
        return;
    };
    let low_signal = is_low_signal_prompt(prompt);
    let mut state = session.state_mut();
    let accept_provisional = state.title_source == TitleSource::Placeholder
        || (state.title_source == TitleSource::ProvisionalPrompt
            && state.title_needs_refinement
            && !low_signal);
    if accept_provisional {
        state.title = title;
        state.title_source = TitleSource::ProvisionalPrompt;
        state.title_needs_refinement = low_signal;
    }
}

/// `createAgentSessionRuntime(...)`.
#[derive(Clone)]
pub struct AgentSessionRuntime(Rc<Inner>);

impl AgentSessionRuntime {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        registry: AgentRuntimeRegistry,
        coordinator: RuntimeResolutionCoordinator,
        supervisor: AgentProcessSupervisor,
        store: AgentSessionStore,
        cache: Rc<dyn SessionCache>,
        attachments: Option<Rc<dyn AttachmentStore>>,
        logger: Rc<dyn Logger>,
        journal: AgentEventJournal,
    ) -> Self {
        Self::with_title_summarizer(
            registry,
            coordinator,
            supervisor,
            store,
            cache,
            attachments,
            logger,
            journal,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_title_summarizer(
        registry: AgentRuntimeRegistry,
        coordinator: RuntimeResolutionCoordinator,
        supervisor: AgentProcessSupervisor,
        store: AgentSessionStore,
        cache: Rc<dyn SessionCache>,
        attachments: Option<Rc<dyn AttachmentStore>>,
        logger: Rc<dyn Logger>,
        journal: AgentEventJournal,
        title_summarizer: Option<Rc<dyn SessionTitleSummarizer>>,
        title_grace_override: Option<Duration>,
    ) -> Self {
        Self(Rc::new(Inner {
            registry,
            coordinator,
            supervisor,
            store,
            cache,
            attachments,
            logger,
            journal,
            title_summarizer,
            title_grace_override,
        }))
    }

    pub fn store(&self) -> &AgentSessionStore {
        &self.0.store
    }

    pub fn attachments(&self) -> Option<&Rc<dyn AttachmentStore>> {
        self.0.attachments.as_ref()
    }

    fn emit(&self, session: &SessionRef, event: Value) {
        self.0.journal.emit(session, event);
    }

    async fn run_runtime_start<T, F: std::future::Future<Output = AgentResult<T>>>(
        &self,
        session: &SessionRef,
        start: impl FnOnce() -> F,
    ) -> AgentResult<T> {
        self.0
            .supervisor
            .run_start(None, || async {
                if session.closing() {
                    return Err(AgentError::new("Agent session closed during startup."));
                }
                start().await
            })
            .await
    }

    /// `runtimeSession.resolveRuntimeForOperation(value, workspaceRoot, operation)`.
    pub async fn resolve_runtime_for_operation(
        &self,
        value: Option<&Value>,
        workspace_root: &str,
        operation: &str,
    ) -> AgentResult<ResolvedRuntime> {
        let requested = normalize_runtime_id(value);
        if value
            .and_then(Value::as_str)
            .is_some_and(|v| !text::trim(v).is_empty())
            && requested.is_none()
        {
            return Err(AgentError::new("Agent runtime id is invalid."));
        }
        let Some(requested) = requested else {
            return Err(AgentError::new(
                "Choose an Agent before starting an Agent session.",
            ));
        };
        // Reuse warm ready discovery instead of unconditionally clearing the
        // readiness cache and re-probing login shells on every session start
        // (ADR-024). Non-ready or missing-binary entries still trigger a
        // scoped refresh inside `resolve_for_operation`.
        self.0
            .coordinator
            .resolve_for_operation(Some(&requested), workspace_root, operation, false)
            .await
    }

    /// `runtimeSession.createAdapterForSession(session, internalReadiness)`.
    pub fn create_adapter_for_session(
        &self,
        session: &SessionRef,
        internal_readiness: &Value,
    ) -> AgentResult<Rc<dyn AgentRuntimeAdapter>> {
        session.state_mut().bootstrap_events = Some(Vec::new());
        let generation = session.actor.control()["adapterGeneration"]
            .as_i64()
            .unwrap_or(0)
            + 1;
        let workspace_root = session.workspace_root();
        let weak: Weak<_> = Rc::downgrade(session);
        let on_event = {
            let runtime = self.clone();
            let weak = weak.clone();
            Rc::new(move |event: AdapterEventMessage| {
                if let Some(session) = weak.upgrade() {
                    runtime.handle_adapter_event(&session, generation, event);
                }
            }) as Rc<dyn Fn(AdapterEventMessage)>
        };
        let on_exit = {
            let runtime = self.clone();
            let weak = weak.clone();
            Rc::new(move |info: AdapterExitInfo| {
                if let Some(session) = weak.upgrade() {
                    runtime.handle_adapter_exit(&session, generation, &info);
                }
            }) as Rc<dyn Fn(AdapterExitInfo)>
        };
        let on_session_persisted = {
            let runtime = self.clone();
            Rc::new(move |identity: PersistedSessionIdentity| {
                let Some(session) = weak.upgrade() else {
                    return;
                };
                let control_generation = session.actor.typed_control().adapter_generation;
                let current = runtime.0.store.is_current(&session)
                    && !session.closing()
                    && control_generation == generation;
                let state = session.state();
                let matches = identity.provider_session_id.as_deref()
                    == state.provider_session_id.as_deref()
                    && identity.source_scope_id.as_deref() == state.source_scope_id.as_deref();
                drop(state);
                if !current || !matches {
                    return;
                }
                session.state_mut().native_persistence_confirmed = true;
                let journal = runtime.0.journal.clone();
                spawn_local(async move { journal.persist_now(&session).await });
            }) as Rc<dyn Fn(PersistedSessionIdentity)>
        };
        let mut readiness = Obj::from(internal_readiness)
            .set("workspaceRoot", workspace_root.as_str())
            .build();
        let sandbox_folder_root = session
            .is_sandboxed()
            .then(|| std::path::PathBuf::from(&workspace_root));
        // Bind the child process to this Chat only. An absent sibling must
        // not prevent ordinary chat startup or enable personal CLI access.
        let cli = if sandbox_folder_root.is_none() && crate::platform::process::supports_chat_cli() {
            po_workspace::workspace::hosts::computer::cli::ChatSession::open(&mut readiness).ok()
        } else {
            None
        };
        let adapter = self.0.registry.create_adapter(
            &session.runtime_id(),
            AdapterOptions::with_typed_callbacks(
                readiness,
                workspace_root,
                on_event,
                on_exit,
                Some(on_session_persisted),
            )
            .with_sandbox_folder_root(sandbox_folder_root),
        )?;
        session
            .actor
            .dispatch(json!({ "type": "adapter.attached" }))?;
        *session.computer_cli.borrow_mut() = cli;
        Ok(adapter)
    }

    /// `runtimeSession.bootstrapNativeSession(session, selected, { kind, threadId })`.
    pub async fn bootstrap_native_session(
        &self,
        session: &SessionRef,
        selected: &ResolvedRuntime,
        kind: &str,
        thread_id: Option<String>,
    ) -> AgentResult<Bootstrapped> {
        let adapter = session
            .adapter()
            .ok_or_else(|| AgentError::new("Agent session closed during startup."))?;
        let history = resolve_agent_session_history_port(adapter.as_ref())?;
        let source_scope_id = history
            .and_then(|h| h.source_scope_id())
            .unwrap_or_else(|| "default".into());
        if let Some(existing) = session.state().source_scope_id.clone() {
            assert_history_source_scope(&source_scope_id, &existing)?;
        }
        session.state_mut().source_scope_id = Some(source_scope_id);
        let (selected_model, selected_effort, selected_mode) = {
            let state = session.state();
            (
                state.selected_model.clone(),
                state.selected_effort.clone(),
                // Approvals apply only at validated turn start, not at native
                // session creation or when resuming another sender's turn.
                state.selected_mode.clone().filter(|m| {
                    !crate::agent::contract::session_port::permission::is_permission(m)
                }),
            )
        };
        let selection = SessionSelection {
            model: selected_model.clone(),
            effort: selected_effort.clone(),
            mode: selected_mode.clone(),
        };
        let runtime_id = session.runtime_id();
        let bootstrap_kind = BootstrapKind::parse(kind).unwrap_or(BootstrapKind::Create);
        let (inspection, mut provider_session) = if adapter.supports(AdapterCapability::BootstrapSession) {
            let request = SessionBootstrapRequest {
                kind: bootstrap_kind,
                thread_id: thread_id.clone(),
                model: selected_model,
                effort: selected_effort,
                mode: selected_mode,
            };
            let result = self
                .run_runtime_start(session, || adapter.bootstrap_session_typed(request))
                .await?;
            let inspection = assert_agent_runtime_inspection(
                adapter.as_ref(),
                &result.inspection,
                &runtime_id,
            )?;
            (inspection, result.provider_session)
        } else {
            let inspected = self
                .run_runtime_start(session, || adapter.inspect())
                .await?;
            (
                assert_agent_runtime_inspection(adapter.as_ref(), &inspected, &runtime_id)?,
                None,
            )
        };
        let read_only_resume = kind == "resume"
            && provider_session.is_some()
            && inspection["capabilities"]["readOnly"] == true;
        if !read_only_resume {
            let name = selected.descriptor["displayName"]
                .as_str()
                .unwrap_or("Agent runtime")
                .to_string();
            assert_authenticated(&inspection["account"], &name)?;
        }
        apply_inspection(session, &inspection);
        if !read_only_resume {
            let (model, effort) = {
                let state = session.state();
                (state.selected_model.clone(), state.selected_effort.clone())
            };
            self.require_available_model(session, model.as_deref())?;
            self.require_available_effort(session, model.as_deref(), effort.as_deref())?;
        }
        if provider_session.is_none() {
            provider_session = Some(if kind == "resume" {
                let request = SessionResume {
                    thread_id: thread_id.clone(),
                    selection: selection.clone(),
                };
                self.run_runtime_start(session, || adapter.resume_session(request))
                    .await?
            } else {
                self.run_runtime_start(session, || adapter.create_session(selection.clone()))
                    .await?
            });
        }
        let provider_session = provider_session.unwrap_or_default();
        if !self.0.store.is_current(session) || session.closing() || session.sender.is_destroyed() {
            return Err(AgentError::new("Agent session closed during startup."));
        }
        if kind == "resume"
            && provider_session.provider_session_id.as_deref() != thread_id.as_deref()
        {
            return Err(AgentError::new(
                "Agent resumed a different native conversation.",
            ));
        }
        apply_provider_session(session, &provider_session);
        // A recorded conversation is identified by its `chats.sqlite` row; it
        // never registers in the metadata catalog.
        if session.provider_session_id().is_some()
            && !session.state().record_backed
            && self.0.cache.supports("bindNative")
        {
            let bound = self
                .0
                .cache
                .bind_native(persisted_record_from_session(session))
                .await?;
            if !self.0.store.is_current(session) || session.closing() {
                return Err(AgentError::new(
                    "Agent session closed while registering its identity.",
                ));
            }
            if let Some(id) = bound["sessionId"].as_str() {
                self.0.store.adopt_identity(session, id)?;
            }
        }
        // Exact native resume is provider evidence; merely allocating an id is not.
        if kind == "resume" {
            session.state_mut().native_persistence_confirmed = true;
        }
        Ok(Bootstrapped {
            inspection,
            provider_session,
        })
    }

    /// `runtimeSession.finishNativeSession(session)`.
    pub fn finish_native_session(&self, session: &SessionRef) -> AgentResult<()> {
        if let Some(error) = session.state().bootstrap_error.clone() {
            return Err(error);
        }
        if !self.0.store.is_current(session) || session.closing() || session.provider_exited() {
            return Err(AgentError::new("Agent session closed during startup."));
        }
        let events = session
            .state_mut()
            .bootstrap_events
            .take()
            .unwrap_or_default();
        let generation = session.actor.control()["adapterGeneration"]
            .as_i64()
            .unwrap_or(0);
        for event in events {
            self.handle_adapter_event(session, generation, event);
        }
        Ok(())
    }

    fn handle_adapter_event(
        &self,
        session: &SessionRef,
        adapter_generation: i64,
        adapter_event: AdapterEventMessage,
    ) {
        if !self.0.store.is_current(session)
            || session.closing()
            || session.provider_exited()
            || session.actor.typed_control().adapter_generation != adapter_generation
        {
            return;
        }
        {
            let mut state = session.state_mut();
            if let Some(buffer) = state.bootstrap_events.as_mut() {
                if buffer.len() >= 1000 {
                    state.bootstrap_error = Some(AgentError::new(
                        "Native Agent startup replay exceeded its limit.",
                    ));
                } else {
                    buffer.push(adapter_event);
                }
                return;
            }
        }
        let mut event = match adapter_event {
            AdapterEventMessage::Typed(event) => event,
            AdapterEventMessage::RawInvalid(mut raw) => {
                if let (Some(native), Some(current)) = (
                    raw.get("providerSessionId")
                        .and_then(Value::as_str)
                        .filter(|v| !v.is_empty()),
                    session.provider_session_id(),
                ) && native != current
                {
                    self.retire_provider_session(
                        session,
                        Some("The native Agent changed conversation identity unexpectedly."),
                        "Native conversation identity mismatch.",
                        "provider-exited",
                    );
                    return;
                }
                let paths = session.state().private_reference_paths.clone();
                if let Some(payload) = raw.get("payload") {
                    raw["payload"] = scrub_private_reference_paths(payload, &paths);
                }
                self.emit(session, raw);
                return;
            }
        };
        if let (Some(native), Some(current)) = (
            event
                .provider_session_id
                .as_deref()
                .filter(|v| !v.is_empty()),
            session.provider_session_id(),
        ) && native != current
        {
            self.retire_provider_session(
                session,
                Some("The native Agent changed conversation identity unexpectedly."),
                "Native conversation identity mismatch.",
                "provider-exited",
            );
            return;
        }
        let paths = session.state().private_reference_paths.clone();
        if !paths.is_empty() {
            let scrubbed = scrub_private_reference_paths(&event.payload.to_value(), &paths);
            event.payload = EventPayload::from_kind_and_value(event.kind, &scrubbed);
        }
        let mut schedule_auto_title = false;
        match &event.payload {
            EventPayload::SessionStarted(p) | EventPayload::SessionResumed(p) => {
                if session.state().lifecycle_event_seen {
                    return;
                }
                let display_name = session.runtime_display_name();
                let mut state = session.state_mut();
                state.lifecycle_event_seen = true;
                if let Some(id) = event
                    .provider_session_id
                    .as_deref()
                    .filter(|v| !v.is_empty())
                {
                    state.provider_session_id = Some(id.to_string());
                }
                if let Some(title) = p.title.as_deref().filter(|t| !t.trim().is_empty()) {
                    let is_placeholder = is_placeholder_session_title(title, &display_name);
                    if is_placeholder {
                        if state.title_source == TitleSource::Placeholder {
                            state.title = title.to_string();
                        }
                    } else if state.title_source != TitleSource::UserCustom {
                        state.title = text::head16(title, 200).to_string();
                        state.title_source = TitleSource::AutoSummary;
                        state.title_needs_refinement = false;
                    }
                }
            }
            EventPayload::SessionUpdated(p) => {
                let display_name = session.runtime_display_name();
                if let Some(title) = p
                    .title
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty() && !is_placeholder_session_title(t, &display_name))
                {
                    let mut state = session.state_mut();
                    if state.title_source != TitleSource::UserCustom {
                        state.title = text::head16(title, 200).to_string();
                        state.title_source = TitleSource::AutoSummary;
                        state.title_needs_refinement = false;
                    }
                }
            }
            EventPayload::TurnStarted(_) => {
                // The one walk of this turn's workspace before it runs; it
                // goes on its own thread so the engine (every session's
                // events, the receipt) never waits for it. The home folder
                // and personal libraries are never walked (`can_scan`).
                let workspace_root = session.workspace_root();
                let root = std::path::Path::new(&workspace_root);
                // Some adapters confirm the same start twice. Keep the original
                // baseline so a repeated notice cannot hide files already written.
                let repeated = session.state().active_turn_artifact_snapshot.is_some()
                    && session.active_turn_id().as_deref() == event.turn_id.as_deref();
                if !repeated {
                    session.state_mut().active_turn_artifact_snapshot =
                        (!workspace_root.is_empty() && can_scan(root))
                            .then(|| PendingArtifactSnapshot::start(root));
                }
                let pending_prompt = session.pending_prompt();
                if let Some(prompt) = pending_prompt.as_deref() {
                    apply_provisional_title(session, prompt);
                }
                let pending_references = session.pending_reference_displays();
                if pending_prompt.as_deref().is_some_and(|p| !p.is_empty())
                    || pending_references.as_array().is_some_and(|r| !r.is_empty())
                {
                    let state = session.state();
                    let payload = Obj::from(&event.payload.to_value())
                        .set("prompt", pending_prompt)
                        .set("promptMentions", session.pending_prompt_mentions())
                        .set("model", state.selected_model.clone())
                        .set("effort", state.selected_effort.clone())
                        .set("referenceDisplays", pending_references)
                        .build();
                    drop(state);
                    event.payload = EventPayload::from_kind_and_value(event.kind, &payload);
                }
            }
            EventPayload::TurnCompleted(_)
            | EventPayload::TurnFailed(_)
            | EventPayload::TurnInterrupted(_) => {
                let is_completed = matches!(event.payload, EventPayload::TurnCompleted(_));
                let control = session.actor.typed_control();
                let turn = event
                    .turn_id
                    .as_deref()
                    .filter(|t| !t.is_empty())
                    .map(str::to_string);
                let active_turn_ended = turn.as_deref().is_some_and(|turn| {
                    control.execution.active_turn_id.as_deref() == Some(turn)
                        || control.execution.uncertain_turn_id.as_deref() == Some(turn)
                });
                let started = if active_turn_ended {
                    if let Some(cli) = session.computer_cli.borrow().as_ref() {
                        let _ = cli.clear();
                    }
                    session.active_turn_started_at_ms()
                } else {
                    None
                };
                let payload = with_turn_duration(&event.payload.to_value(), started);
                event.payload = EventPayload::from_kind_and_value(event.kind, &payload);
                self.fail_pending_for_turn(session, "approvals", turn.as_deref(), "turn-ended");
                self.fail_pending_for_turn(session, "questions", turn.as_deref(), "turn-ended");
                if active_turn_ended {
                    let pre_snapshot = session.state_mut().active_turn_artifact_snapshot.take();
                    if is_completed
                        && let Some(before) = pre_snapshot
                        && let Some(turn_id) = turn.as_deref()
                    {
                        self.emit_turn_fs_diff_artifacts(session, turn_id, before);
                    }
                    if is_completed {
                        schedule_auto_title = true;
                    }
                    self.clear_interrupt_fallback(session);
                    session.state_mut().private_reference_paths.clear();
                    spawn_local(revoke_active_agent_references(
                        session,
                        self.0.attachments.as_ref(),
                    ));
                }
            }
            EventPayload::ApprovalRequested(p) => {
                let pending = !p.request_id.is_empty()
                    && session
                        .pending_blockers("approvals")
                        .iter()
                        .any(|b| b["requestId"] == p.request_id.as_str());
                if p.request_id.is_empty() || pending {
                    return;
                }
            }
            EventPayload::ApprovalResolved(p) => {
                let pending = !p.request_id.is_empty()
                    && session
                        .pending_blockers("approvals")
                        .iter()
                        .any(|b| b["requestId"] == p.request_id.as_str());
                if !pending {
                    return;
                }
            }
            EventPayload::QuestionRequested(p) => {
                let pending = !p.request_id.is_empty()
                    && session
                        .pending_blockers("questions")
                        .iter()
                        .any(|b| b["requestId"] == p.request_id.as_str());
                if p.request_id.is_empty()
                    || event.turn_id.as_deref().is_none_or(str::is_empty)
                    || pending
                {
                    return;
                }
            }
            EventPayload::QuestionResolved(p) => {
                let pending = !p.request_id.is_empty()
                    && session
                        .pending_blockers("questions")
                        .iter()
                        .any(|b| b["requestId"] == p.request_id.as_str());
                if !pending {
                    return;
                }
            }
            _ => {}
        }
        self.emit_typed(session, event);
        if schedule_auto_title {
            self.maybe_schedule_auto_title(session);
        }
    }

    fn emit_typed(&self, session: &SessionRef, event: NormalizedAdapterEvent) {
        self.0.journal.emit_typed(session, event);
    }

    /// Asynchronously summarizes the conversation into a concise sidebar title
    /// after a completed turn when no native runtime or user custom title has
    /// settled yet. Low-signal Turn 1 exchanges (e.g. `"?"` -> greeting) defer
    /// summarization until a substantive turn completes.
    fn maybe_schedule_auto_title(&self, session: &SessionRef) {
        let Some(summarizer) = self.0.title_summarizer.clone() else {
            return;
        };
        let (runtime_id, runtime_source, display_name, preferred_model_route) = {
            let state = session.state();
            if state.closing
                || state.closed
                || state.title_summary_in_flight
                || state.title_summary_attempts >= MAX_TITLE_SUMMARY_ATTEMPTS
                || !state
                    .title_source
                    .can_accept(TitleSource::AutoSummary, state.title_needs_refinement)
            {
                return;
            }
            (
                state.runtime_id.clone(),
                state.runtime["source"].as_str().map(str::to_owned),
                session.runtime_display_name(),
                state.selected_model.clone(),
            )
        };
        let pairs = extract_turn_pairs(&session.actor.typed_projection().messages);
        let (should_summarize, _) = evaluate_summary_readiness(&pairs);
        if !should_summarize {
            session.state_mut().title_needs_refinement = true;
            return;
        }
        {
            let mut state = session.state_mut();
            state.title_summary_in_flight = true;
            state.title_summary_attempts = state.title_summary_attempts.saturating_add(1);
        }
        let grace = self
            .0
            .title_grace_override
            .unwrap_or_else(|| Duration::from_millis(native_title_grace_ms(runtime_source.as_deref())));
        let runtime = self.clone();
        let weak_session = Rc::downgrade(session);
        spawn_local(async move {
            if !grace.is_zero() {
                tokio::time::sleep(grace).await;
            }
            let Some(session) = weak_session.upgrade() else {
                return;
            };
            // Re-check after the grace window: if a native runtime title
            // (`thread/name/updated`, `post_turn_summary`, `session_info_update`)
            // or user rename arrived, cancel without making an LLM request.
            let should_continue = {
                let state = session.state();
                !state.closing
                    && !state.closed
                    && state
                        .title_source
                        .can_accept(TitleSource::AutoSummary, state.title_needs_refinement)
            };
            if !should_continue {
                session.state_mut().title_summary_in_flight = false;
                return;
            }
            let latest_pairs = extract_turn_pairs(&session.actor.typed_projection().messages);
            let (_, still_needs_refinement) = evaluate_summary_readiness(&latest_pairs);
            let input = TitleSummaryInput::from_turns(
                runtime_id,
                display_name.clone(),
                preferred_model_route,
                &latest_pairs,
            );
            let generated = if input.turns.is_empty() {
                None
            } else {
                summarizer.summarize(input).await
            };
            let Some(session) = weak_session.upgrade() else {
                return;
            };
            let sanitized = generated
                .as_deref()
                .and_then(|raw| sanitize_generated_title(raw, &display_name));
            let commit_title = {
                let mut state = session.state_mut();
                state.title_summary_in_flight = false;
                if state.closing
                    || state.closed
                    || !state
                        .title_source
                        .can_accept(TitleSource::AutoSummary, state.title_needs_refinement)
                {
                    None
                } else if let Some(title) = sanitized {
                    state.title = title.clone();
                    state.title_source = TitleSource::AutoSummary;
                    state.title_needs_refinement = still_needs_refinement;
                    Some((title, state.provider_session_id.clone()))
                } else {
                    None
                }
            };
            if let Some((title, provider_session_id)) = commit_title {
                runtime.emit_typed(
                    &session,
                    NormalizedAdapterEvent {
                        kind: AgentEventKind::SessionUpdated,
                        provider_session_id,
                        turn_id: None,
                        item_id: None,
                        payload: EventPayload::SessionUpdated(SessionLifecyclePayload {
                            title: Some(title),
                            status: None,
                            raw: Default::default(),
                        }),
                    },
                );
            }
        });
    }

    /// Provider-agnostic Turn FS-Diff discovery: diffs the workspace artifact
    /// snapshot captured at `turn.started` against the post-turn filesystem so
    /// visual/document outputs created via shell commands (`cat > demo.html`,
    /// `python plot.py`, `tee`, etc.) surface reliably without duplicating
    /// files already reported by structured tools or explicitly linked in the
    /// assistant's Markdown reply.
    fn emit_turn_fs_diff_artifacts(
        &self,
        session: &SessionRef,
        turn_id: &str,
        before: PendingArtifactSnapshot,
    ) {
        const DISCOVERY_BUDGET: Duration = Duration::from_millis(100);
        let projection = session.actor.typed_projection();
        let mut excluded = std::collections::HashSet::new();
        for msg in &projection.messages {
            if msg.role == "assistant" && msg.turn_id.as_deref() == Some(turn_id) {
                excluded.extend(extract_explicit_markdown_artifact_paths(
                    &msg.text,
                    Some(before.root()),
                ));
            }
        }
        for act in &projection.activities {
            if act.turn_id.as_deref() != Some(turn_id)
                || !matches!(act.kind.as_str(), "tool" | "file-change")
            {
                continue;
            }
            if let Some(p) = act.detail.text("path")
                && let Some(rel) = normalize_artifact_rel_path(p, Some(before.root()))
            {
                excluded.insert(rel);
            }
            for change in act.detail.records("changes") {
                if let Some(p) = change.text("path")
                    && let Some(rel) = normalize_artifact_rel_path(p, Some(before.root()))
                {
                    excluded.insert(rel);
                }
            }
        }
        let discovered = before.finish_within(turn_id.to_owned(), excluded, DISCOVERY_BUDGET);
        for artifact in discovered {
            let ArtifactSource::WorkspacePath { relative_path } = artifact.source else {
                continue;
            };
            self.emit(
                session,
                json!({
                    "type": "file.change.updated",
                    "providerSessionId": session.provider_session_id(),
                    "turnId": turn_id,
                    "itemId": artifact.id,
                    "payload": {
                        "status": "completed",
                        "path": relative_path,
                        "title": artifact.title,
                        "artifactId": artifact.id,
                        "artifactKind": artifact.kind.as_str(),
                        "artifactTitle": artifact.title,
                        "artifactRevision": artifact.content_revision,
                        "discoveredBy": "workspace_fs_diff",
                        "changes": [{ "path": relative_path, "kind": "update" }],
                    },
                }),
            );
        }
    }

    fn handle_adapter_exit(
        &self,
        session: &SessionRef,
        adapter_generation: i64,
        info: &AdapterExitInfo,
    ) {
        if !self.0.store.is_current(session)
            || session.closing()
            || session.provider_exited()
            || info.expected
            || session.provider_session_id().is_none()
        {
            return;
        }
        let control = session.actor.control();
        if control["adapterGeneration"].as_i64() != Some(adapter_generation) {
            return;
        }
        let diagnostic = info.diagnostic_text().to_string();
        if is_agent_execution_settled(&control) {
            self.retire_provider_session(session, None, &diagnostic, AGENT_IDLE_DISCONNECT_REASON);
            return;
        }
        self.0
            .coordinator
            .record_operation_failure(&session.runtime_id(), &session.workspace_root());
        let message = format!(
            "{} exited. Files already changed on disk were not reverted.",
            session.runtime_display_name()
        );
        self.retire_provider_session(session, Some(&message), &diagnostic, "provider-exited");
    }

    fn resolve_blocker(&self, session: &SessionRef, key: &str, pending: &Value, reason: &str) {
        let (event_type, resolution) = if key == "approvals" {
            (
                "approval.resolved",
                json!({ "requestId": pending["requestId"], "decision": "cancel", "reason": reason }),
            )
        } else {
            (
                "question.resolved",
                json!({ "requestId": pending["requestId"], "resolution": "rejected", "reason": reason }),
            )
        };
        self.emit(
            session,
            json!({
                "type": event_type,
                "providerSessionId": session.provider_session_id(),
                "turnId": pending["turnId"],
                "itemId": pending["itemId"],
                "payload": resolution,
            }),
        );
    }

    /// `failPendingApprovalsClosed` / `failPendingQuestionsClosed`.
    pub fn fail_pending_closed(&self, session: &SessionRef, key: &str, reason: &str) {
        for pending in session.pending_blockers(key) {
            self.resolve_blocker(session, key, &pending, reason);
        }
    }

    /// `failPendingApprovalsForTurn` / `failPendingQuestionsForTurn`.
    pub fn fail_pending_for_turn(
        &self,
        session: &SessionRef,
        key: &str,
        turn_id: Option<&str>,
        reason: &str,
    ) {
        let Some(turn_id) = turn_id.filter(|t| !t.is_empty()) else {
            return;
        };
        for pending in session.pending_blockers(key) {
            if pending["turnId"] == turn_id {
                self.resolve_blocker(session, key, &pending, reason);
            }
        }
    }

    /// `runtimeSession.scheduleInterruptFallback(session, turnId)`.
    pub fn schedule_interrupt_fallback(&self, session: &SessionRef, turn_id: &str) {
        self.clear_interrupt_fallback(session);
        let runtime = self.clone();
        let target = Rc::downgrade(session);
        let turn = turn_id.to_string();
        let timer = spawn_after(
            Duration::from_millis(INTERRUPT_CONFIRMATION_TIMEOUT_MS),
            move || {
                let Some(session) = target.upgrade() else {
                    return;
                };
                session.state_mut().interrupt_fallback_timer = None;
                if !runtime.0.store.is_current(&session)
                    || session.closing()
                    || session.active_turn_id().as_deref() != Some(turn.as_str())
                {
                    return;
                }
                let name = session.runtime_display_name();
                runtime.emit(
                    &session,
                    json!({
                        "type": "provider.warning",
                        "providerSessionId": session.provider_session_id(),
                        "turnId": turn,
                        "payload": {
                            "message": format!("{name} has not confirmed that the turn stopped. You can end the execution from the execution manager."),
                            "code": "INTERRUPT_UNCONFIRMED",
                            "recoverable": true,
                        },
                    }),
                );
                // A provider may verify a lost final notification. Its result
                // must use the normal, generation-checked native event path.
                if let Some(adapter) = session.adapter() {
                    spawn_local(async move {
                        let _ = tokio::time::timeout(
                            Duration::from_millis(INTERRUPT_CONFIRMATION_TIMEOUT_MS),
                            adapter.reconcile_turn(turn),
                        )
                        .await;
                    });
                }
            },
        );
        session.state_mut().interrupt_fallback_timer = Some(timer);
    }

    /// `runtimeSession.clearInterruptFallback(session)`.
    pub fn clear_interrupt_fallback(&self, session: &SessionRef) {
        if let Some(timer) = session.state_mut().interrupt_fallback_timer.take() {
            timer.abort();
        }
    }

    fn retire_provider_session(
        &self,
        session: &SessionRef,
        provider_message: Option<&str>,
        diagnostic: &str,
        reason: &str,
    ) {
        if !self.0.store.is_current(session) || session.closing() || session.provider_exited() {
            return;
        }
        let generation = session.actor.control()["adapterGeneration"].clone();
        self.clear_interrupt_fallback(session);
        self.fail_pending_closed(session, "approvals", "provider-exited");
        self.fail_pending_closed(session, "questions", "provider-exited");
        let active_turn_id = session.active_turn_id();
        spawn_local(revoke_active_agent_references(
            session,
            self.0.attachments.as_ref(),
        ));
        // Process death proves that the connection ended, not that the native turn
        // failed. Only a correlated native terminal event may settle execution.
        if let Some(message) = provider_message {
            self.emit(
                session,
                json!({
                    "type": "provider.error",
                    "providerSessionId": session.provider_session_id(),
                    "turnId": active_turn_id,
                    "payload": { "message": message, "diagnostic": redact_secret_text(diagnostic), "recoverable": true },
                }),
            );
        }
        let _ = session.actor.dispatch(
            json!({ "type": "adapter.exited", "adapterGeneration": generation, "reason": reason }),
        );
        if let Some(timer) = session.state_mut().persist_timer.take() {
            timer.abort();
        }
        if let Some(timer) = session.state_mut().record_flush_timer.take() {
            timer.abort();
        }
        let journal = self.0.journal.clone();
        let target = session.clone();
        spawn_local(async move { journal.persist_now(&target).await });
        if let Some(adapter) = session.state_mut().adapter.take() {
            let logger = self.0.logger.clone();
            spawn_local(async move {
                if let Err(error) = adapter.dispose().await {
                    logger.warn(
                        &format!(
                            "Unable to release exited Agent adapter: {}",
                            redact_secret_text(&error.message)
                        ),
                        Value::Null,
                    );
                }
            });
        }
    }

    /// `runtimeSession.closeSessionRecord(session, { persist, removePersistence })`.
    pub fn close_session_record(
        &self,
        session: &SessionRef,
        persist: bool,
        remove_persistence: bool,
    ) -> SharedTask<AgentResult<()>> {
        if let Some(pending) = session.state().close_promise.clone() {
            return pending;
        }
        if session.state().closed {
            return shared(async { Ok(()) });
        }
        {
            let mut state = session.state_mut();
            state.closing = true;
            if let Some(timer) = state.persist_timer.take() {
                timer.abort();
            }
            if let Some(timer) = state.record_flush_timer.take() {
                timer.abort();
            }
        }
        self.clear_interrupt_fallback(session);
        self.fail_pending_closed(session, "approvals", "session-closed");
        self.fail_pending_closed(session, "questions", "session-closed");
        let runtime = self.clone();
        let target = session.clone();
        let task = shared(async move {
            let result = async {
                // Keep the record on failure so the project can retry actual cleanup.
                if let Some(adapter) = target.adapter() {
                    adapter.dispose().await?;
                }
                revoke_active_agent_references(&target, runtime.0.attachments.as_ref()).await;
                if remove_persistence {
                    if !target.state().record_backed {
                        runtime.0.cache.remove(target.id()).await?;
                    }
                    if target.state().record_backed
                        && let Some(records) = runtime.0.journal.chat_records()
                        && let Err(error) = records.purge_session(target.id()).await
                    {
                        runtime.0.logger.warn(
                            &format!(
                                "Unable to remove uncommitted chat record: {}",
                                redact_secret_text(&error.message)
                            ),
                            Value::Null,
                        );
                    }
                } else if persist {
                    runtime.0.journal.persist_now(&target).await;
                }
                if runtime.0.store.is_current(&target) {
                    target.state_mut().closing = false;
                    let terminal = target.terminal_state();
                    runtime.emit(
                        &target,
                        json!({
                            "type": "session.closed",
                            "providerSessionId": target.provider_session_id(),
                            "payload": { "terminalState": terminal },
                        }),
                    );
                    target.state_mut().closing = true;
                    runtime.0.store.remember_closed(&target);
                    runtime.0.store.remove(&target);
                }
                target.state_mut().closed = true;
                Ok(())
            }
            .await;
            target.state_mut().close_promise = None;
            result
        });
        session.state_mut().close_promise = Some(task.clone());
        task
    }

    /// `runtimeSession.requireOwnedSession(sender, id)`.
    pub fn require_owned_session(
        &self,
        sender: &crate::agent::runtime::sender::Sender,
        id: Option<&Value>,
    ) -> AgentResult<SessionRef> {
        self.0.store.require_owned(sender, id)
    }

    pub fn require_accessible_session(
        &self,
        sender: &crate::agent::runtime::sender::Sender,
        id: Option<&Value>,
    ) -> AgentResult<SessionRef> {
        self.0.store.require_accessible(sender, id)
    }

    /// `runtimeSession.requireAvailableModel(session, model)`.
    pub fn require_available_model(
        &self,
        session: &SessionRef,
        model: Option<&str>,
    ) -> AgentResult<String> {
        let Some(model) = model.filter(|m| !m.is_empty()) else {
            return Err(AgentError::new(
                "Choose a connected model provider and model before sending a message.",
            ));
        };
        if !session
            .state()
            .models
            .iter()
            .any(|candidate| candidate["model"] == model)
        {
            return Err(AgentError::new(
                "The selected model is no longer available from a connected provider. Refresh Agent providers and choose again.",
            ));
        }
        Ok(model.to_string())
    }

    /// `runtimeSession.requireAvailableEffort(session, model, effort)`.
    pub fn require_available_effort(
        &self,
        session: &SessionRef,
        model: Option<&str>,
        effort: Option<&str>,
    ) -> AgentResult<Option<String>> {
        let available: Vec<String> = session
            .state()
            .models
            .iter()
            .find(|candidate| model.is_some_and(|m| candidate["model"] == m))
            .and_then(|m| m["variants"].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        let effort = effort.filter(|e| !e.is_empty());
        if effort.is_none() && available.is_empty() {
            return Ok(None);
        }
        match effort {
            Some(effort) if available.iter().any(|a| a == effort) => Ok(Some(effort.to_string())),
            _ => Err(AgentError::new(
                "The selected reasoning effort is no longer available for this model. Refresh Agent models and choose again.",
            )),
        }
    }

    /// `runtimeSession.isCurrent(session)`.
    pub fn is_current(&self, session: &SessionRef) -> bool {
        self.0.store.is_current(session)
    }

    pub fn journal(&self) -> &AgentEventJournal {
        &self.0.journal
    }

    pub fn chat_records(&self) -> Option<&Rc<dyn crate::agent::application::ports::ChatRecords>> {
        self.0.journal.chat_records()
    }

    pub fn coordinator(&self) -> &RuntimeResolutionCoordinator {
        &self.0.coordinator
    }

    pub fn cache(&self) -> &Rc<dyn SessionCache> {
        &self.0.cache
    }

    pub fn logger(&self) -> &Rc<dyn Logger> {
        &self.0.logger
    }

    pub fn registry(&self) -> &AgentRuntimeRegistry {
        &self.0.registry
    }
}

fn extract_turn_pairs(
    messages: &[std::sync::Arc<TranscriptMessage>],
) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for msg in messages {
        let mut text = msg.text.trim().to_owned();
        if msg.role == "user" {
            if let Some(refs) = msg.references.as_ref().filter(|r| !r.is_empty()) {
                let names: Vec<&str> = refs
                    .iter()
                    .map(|r| r.display_name.trim())
                    .filter(|n| !n.is_empty())
                    .take(3)
                    .collect();
                if !names.is_empty() {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.push_str(&format!("[Attached: {}]", names.join(", ")));
                }
            }
            if !text.is_empty() {
                pairs.push((text, String::new()));
            }
        } else if msg.role == "assistant" && !text.is_empty() {
            if let Some(last) = pairs.last_mut() {
                if !last.1.is_empty() {
                    last.1.push('\n');
                }
                last.1.push_str(&text);
            } else {
                pairs.push((String::new(), text));
            }
        }
    }
    pairs
}

fn with_turn_duration(payload: &Value, started_at_ms: Option<i64>) -> Value {
    let candidate = match payload.get("durationMs") {
        Some(Value::String(s)) => s.trim().parse::<f64>().ok(),
        Some(value) => value.as_f64(),
        None => None,
    };
    let duration = match candidate {
        Some(value) if value.is_finite() && value >= 0.0 => Some(value),
        _ => started_at_ms.map(|started| (clock::now_ms() - started) as f64),
    };
    let base = if payload.is_object() {
        payload.clone()
    } else {
        json!({})
    };
    match duration.filter(|d| d.is_finite() && *d >= 0.0) {
        Some(duration) => js::with(
            &base,
            "durationMs",
            js::number(MAX_TURN_DURATION_MS.min(duration.round())),
        ),
        None => base,
    }
}
