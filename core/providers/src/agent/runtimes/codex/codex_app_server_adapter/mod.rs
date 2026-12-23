//! `runtimes/codex/codex-app-server-adapter.mjs`: Codex's native
//! app-server (`codex app-server --listen stdio://`) behind the runtime
//! port.
mod computer;
mod lifecycle;
mod turns;

use crate::agent::runtime::agent_runtime_port::{AdapterInspection, ProviderSessionRecord};
use crate::agent::runtime::adapter_commands::{
    AdapterCommand as _, ApprovalResolution, QuestionResolution, SessionResume, SessionSelection,
    TurnInterrupt, TurnStart, TurnStarted, TurnSteer,
};
use super::codex_events::normalize_codex_notification;
use super::codex_history_discovery::discover_codex_history;
use super::codex_history_projection::normalize_historical_thread;
use super::codex_history_reader::{
    CodexRequest, read_codex_history, request_codex_metadata_only_thread,
};
use super::codex_history_source::codex_history_source;
use super::codex_identity::CODEX_RUNTIME_DESCRIPTOR;
use super::codex_interactions::{
    PendingApproval, PendingQuestion, codex_clear_pending_approvals,
    codex_clear_pending_approvals_for_turn, codex_clear_pending_questions,
    codex_clear_pending_questions_for_turn, codex_handle_server_request,
    codex_handle_server_request_resolved, codex_resolve_approval, codex_resolve_question,
};
use super::codex_native_values::{
    compatible_reasoning_effort, normalize_account, normalize_models, normalize_provider_session,
    require_string,
};
use super::codex_reference_input::{CODEX_NATIVE_IMAGE_MIME_TYPES, build_codex_turn_input};
use super::codex_standby::{CodexStandbyPool, DEFAULT_FAST_MODEL_LIST_TIMEOUT_MS};
use crate::agent::application::agent_input_policy::requires_runtime_setup;
use crate::agent::contract::js::{self, Obj};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::domain::agent_events::redact_secret_text;
use crate::agent::runtime::agent_history_read_result::agent_history_read_result;
use crate::agent::runtime::agent_runtime_port::{
    AdapterFuture, AgentRuntimeAdapter, agent_provider_session_unavailable_error,
};
use crate::agent::runtime::agent_session_history_port::SessionHistoryPort;
use crate::agent::runtime::native_persistence_reporter::NativePersistenceReporter;
use crate::agent::runtime::tasks::CancelSignal;
use crate::agent::transports::jsonl_rpc_connection::{
    ConnectionEvent, ConnectionOptions, RequestOptions, Spawner,
};
use crate::agent::transports::rpc_connection::{
    ConnectionFactory, RpcConnection, jsonl_rpc_connection_factory,
};
use regex::Regex;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::LazyLock;
use tokio::sync::oneshot;
use tokio::task::spawn_local;

/// `CODEX_CAPABILITIES`.
pub static CODEX_CAPABILITIES: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "streamingText": true,
        "structuredToolEvents": true,
        "commandOutputStreaming": true,
        "fileChangeEvents": true,
        "manualApprovals": true,
        "structuredQuestions": true,
        "resume": true,
        "fork": true,
        "steer": true,
        "queue": false,
        "attachments": true,
        "contextReferences": true,
        "modelSelection": true,
        "modeSelection": true,
        "slashCommands": false,
        "sessionHistory": true,
        "history": { "discovery": "paged", "exactOpen": "supported", "hydration": "paged" },
        "recovery": {
            "strategy": "object-reconciliation",
            "activeExecution": "outcome-unknown",
            "atomicHandoff": false,
        },
        "usage": true,
        "accountState": true,
        "mcp": true,
        "skills": true,
        "compaction": true,
        "revision": "codex-app-server:1",
        "protocol": { "name": "codex-app-server", "version": 1 },
        "constraints": {
            "modelSwitch": "turn-boundary",
            "modeSwitch": "turn-boundary",
            "forkRequiresIdle": true,
            "compactionRequiresIdle": true,
        },
        "referenceInputs": {
            "schemaVersion": 1,
            "workspace": { "files": true, "directories": true, "crossRoots": true },
            "attachments": {
                "image": { "accepted": true, "mimeTypes": CODEX_NATIVE_IMAGE_MIME_TYPES },
                "text": { "accepted": true },
                "audio": { "accepted": false },
                "video": { "accepted": false },
                "binary": { "accepted": true },
            },
            "limits": {
                "maxCount": 32,
                "maxBytesPerReference": 25 * 1024 * 1024,
                "maxTotalBytes": 25 * 1024 * 1024,
            },
            "steer": false,
            "attachmentOnly": false,
        },
    })
});

static NO_ROLLOUT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bno rollout found for thread id\b").expect("pattern"));

/// `new CodexAppServerAdapter({ … })`.
pub struct CodexAdapterOptions {
    pub executable_path: String,
    /// The readiness environment (`{ NAME: value }`); `None` inherits ours.
    pub environment: Option<Value>,
    pub workspace_root: String,
    pub app_version: String,
    pub spawner: Option<Spawner>,
    pub connection_factory: Option<ConnectionFactory>,
    pub on_event: Rc<dyn Fn(Value)>,
    pub on_exit: Rc<dyn Fn(Value)>,
    pub on_session_persisted: Option<Rc<dyn Fn(Value)>>,
    /// Optional per-workspace single-slot standby handover pool + model cache (ADR-024).
    pub standby: Option<CodexStandbyPool>,
    /// Override for the fast `model/list` wait when a cached model catalog exists.
    pub fast_model_list_timeout_ms: Option<u64>,
}

/// One `turn/start` awaiting its native correlation.
struct PendingTurnStart {
    computer: RefCell<Option<crate::agent::contract::session_port::ComputerReferences>>,
    resolve: RefCell<Option<oneshot::Sender<String>>>,
    uncertain: Cell<bool>,
    client_user_message_id: String,
}

/// The adapter's state, shared with its interaction handlers.
pub struct Inner {
    computer: Option<computer::Computer>,
    executable_path: String,
    environment: Option<Value>,
    source_scope_id: String,
    workspace_root: String,
    app_version: String,
    spawner: Option<Spawner>,
    connection_factory: ConnectionFactory,
    on_event: Rc<dyn Fn(Value)>,
    on_exit: Rc<dyn Fn(Value)>,
    standby: Option<CodexStandbyPool>,
    fast_model_list_timeout_ms: u64,
    persistence_reporter: NativePersistenceReporter,
    connection: RefCell<Option<Rc<dyn RpcConnection>>>,
    listener_id: Cell<Option<u64>>,
    park_on_dispose: Cell<bool>,
    pub(super) thread_id: RefCell<Option<String>>,
    // turn/start overrides persist in the native thread. Keep the actual initial
    // policy (including a granular policy), not an assumed product default.
    initial_approval: RefCell<Option<Value>>,
    approval_overridden: Cell<bool>,
    active_turn_id: RefCell<Option<String>>,
    terminal_turn_ids: RefCell<Vec<String>>,
    pending_turn_start: RefCell<Option<Rc<PendingTurnStart>>>,
    pub(super) pending_approvals: RefCell<Vec<PendingApproval>>,
    pub(super) pending_questions: RefCell<Vec<PendingQuestion>>,
    model_profiles: RefCell<HashMap<String, Value>>,
    session_lifecycle_type: Cell<Option<&'static str>>,
    disposed: Cell<bool>,
    last_connection_error: RefCell<Option<String>>,
}

/// Set by the sandboxed launch path only: the whole Codex process tree already
/// runs inside the operating-system folder sandbox.
pub const OUTER_SANDBOX_MARKER: &str = "PUPPYONE_OUTER_SANDBOX";

impl Inner {
    /// Codex's own sandbox stays on unless this process already runs inside the
    /// folder sandbox on macOS, which forbids nesting `sandbox-exec`. Only the
    /// sandboxed launch path sets both a spawner and the marker; the marker
    /// alone (say, from the owner's own environment) never turns it off.
    pub(super) fn outer_seatbelt(&self) -> bool {
        self.spawner.is_some()
            && self
                .environment
                .as_ref()
                .and_then(|e| e.get(OUTER_SANDBOX_MARKER))
                .and_then(Value::as_str)
                == Some("seatbelt")
    }

    pub(super) fn connection(&self) -> Option<Rc<dyn RpcConnection>> {
        self.connection.borrow().clone()
    }

    pub(super) fn require_connection(&self) -> AgentResult<Rc<dyn RpcConnection>> {
        self.connection()
            .ok_or_else(|| AgentError::new("The Codex app-server is not connected."))
    }

    /// `this.onEvent(event)`.
    pub(super) fn emit(&self, event: Value) {
        (self.on_event)(event);
    }

    /// `(method, params) => this.connection.request(method, params)`.
    fn history_request(&self) -> AgentResult<Rc<CodexRequest>> {
        let connection = self.require_connection()?;
        Ok(Rc::new(move |method: &str, params: Value| {
            connection.request(method, params, RequestOptions::default())
        }))
    }

    fn require_thread(&self) -> AgentResult<String> {
        self.thread_id
            .borrow()
            .clone()
            .ok_or_else(|| AgentError::new("No Codex thread is active."))
    }

    /// `#handleNotification(message)`.
    fn handle_notification(&self, message: &Value) {
        if message.get("method").and_then(Value::as_str) == Some("serverRequest/resolved") {
            let empty = json!({});
            let params = message
                .get("params")
                .filter(|p| !p.is_null())
                .unwrap_or(&empty);
            codex_handle_server_request_resolved(self, params);
            return;
        }
        for mut event in normalize_codex_notification(message) {
            if event["type"] == "session.started"
                && self.session_lifecycle_type.get() == Some("session.resumed")
            {
                event["type"] = Value::from("session.resumed");
            }
            let kind = js::str_or_empty(event.get("type")).to_string();
            let turn_id = event["turnId"]
                .as_str()
                .filter(|t| !t.is_empty())
                .map(str::to_string);
            // A late notification may arrive after completion or on a reused
            // server connection. Never attach its step to the current turn.
            if event["payload"]["kind"] == "hook" {
                let Some(id) = turn_id.as_ref() else { continue };
                if self.thread_id.borrow().as_deref() != event["providerSessionId"].as_str()
                    || self.terminal_turn_ids.borrow().contains(id)
                    || match self.active_turn_id.borrow().as_ref() {
                        Some(active) => active != id,
                        // UserPromptSubmit can precede the turn/start receipt.
                        None => self.pending_turn_start.borrow().is_none(),
                    }
                {
                    continue;
                }
            }
            if let Some(turn_id) = turn_id.filter(|_| kind.starts_with("turn.")) {
                let terminal = self.terminal_turn_ids.borrow().contains(&turn_id);
                if kind == "turn.started" && !terminal {
                    *self.active_turn_id.borrow_mut() = Some(turn_id.clone());
                    let pending = self.pending_turn_start.borrow_mut().take();
                    if let Some(pending) = pending {
                        self.bind_computer(&turn_id, &pending);
                        event["payload"] = js::with(
                            &event["payload"],
                            "clientUserMessageId",
                            pending.client_user_message_id.as_str(),
                        );
                        if let Some(resolve) = pending.resolve.borrow_mut().take() {
                            let _ = resolve.send(turn_id.clone());
                        }
                    }
                }
                if matches!(
                    kind.as_str(),
                    "turn.completed" | "turn.failed" | "turn.interrupted"
                ) {
                    drop(self.persistence_reporter.confirm());
                    {
                        let mut terminal = self.terminal_turn_ids.borrow_mut();
                        if !terminal.contains(&turn_id) {
                            terminal.push(turn_id.clone());
                        }
                        while terminal.len() > 128 {
                            terminal.remove(0);
                        }
                    }
                    if self.active_turn_id.borrow().as_deref() == Some(turn_id.as_str()) {
                        *self.active_turn_id.borrow_mut() = None;
                        self.clear_computer();
                    }
                    codex_clear_pending_approvals_for_turn(
                        self,
                        Some(&turn_id),
                        "turn-ended",
                        false,
                    );
                    codex_clear_pending_questions_for_turn(self, &turn_id, false);
                }
            }
            self.emit(event);
        }
    }
}

/// `CodexAppServerAdapter`.
#[derive(Clone)]
pub struct CodexAppServerAdapter(Rc<Inner>);

impl CodexAppServerAdapter {
    pub fn new(options: CodexAdapterOptions) -> Self {
        let environment = options.environment.clone();
        let read_env = |key: &str| match environment.as_ref() {
            Some(environment) => environment
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_string),
            None => std::env::var(key).ok(),
        };
        let (source_scope_id, _root): (String, PathBuf) = codex_history_source(&read_env);
        let report = options
            .on_session_persisted
            .clone()
            .unwrap_or_else(|| Rc::new(|_| {}));
        Self(Rc::new_cyclic(|weak: &Weak<Inner>| {
            let verifier = weak.clone();
            let closed = weak.clone();
            let reporter = NativePersistenceReporter::new(
                Rc::new(move || {
                    let weak = verifier.clone();
                    Box::pin(async move {
                        let Some(inner) = weak.upgrade() else {
                            return Ok(None);
                        };
                        let Some(id) = inner.thread_id.borrow().clone() else {
                            return Ok(None);
                        };
                        let request = inner.history_request()?;
                        let page = discover_codex_history(
                            &*request,
                            &inner.workspace_root,
                            None,
                            Some(&json!(100)),
                            None,
                        )
                        .await?;
                        let verified = page["sessions"].as_array().is_some_and(|sessions| {
                            sessions
                                .iter()
                                .any(|entry| entry["providerSessionId"] == id)
                        });
                        let current = inner.thread_id.borrow().as_deref() == Some(id.as_str());
                        Ok((verified && current).then(|| {
                            json!({ "providerSessionId": id, "sourceScopeId": inner.source_scope_id })
                        }))
                    })
                }),
                report,
                Rc::new(move || closed.upgrade().is_none_or(|inner| inner.disposed.get())),
            );
            Inner {
                computer: options.spawner.is_none().then(computer::Computer::open).flatten(),
                executable_path: options.executable_path,
                environment: options.environment,
                source_scope_id,
                workspace_root: options.workspace_root,
                app_version: options.app_version,
                spawner: options.spawner,
                connection_factory: options
                    .connection_factory
                    .unwrap_or_else(jsonl_rpc_connection_factory),
                on_event: options.on_event,
                on_exit: options.on_exit,
                standby: options.standby,
                fast_model_list_timeout_ms: options
                    .fast_model_list_timeout_ms
                    .unwrap_or(DEFAULT_FAST_MODEL_LIST_TIMEOUT_MS),
                persistence_reporter: reporter,
                connection: RefCell::default(),
                listener_id: Cell::new(None),
                park_on_dispose: Cell::new(false),
                thread_id: RefCell::default(),
                initial_approval: RefCell::default(),
                approval_overridden: Cell::new(false),
                active_turn_id: RefCell::default(),
                terminal_turn_ids: RefCell::default(),
                pending_turn_start: RefCell::default(),
                pending_approvals: RefCell::default(),
                pending_questions: RefCell::default(),
                model_profiles: RefCell::default(),
                session_lifecycle_type: Cell::new(None),
                disposed: Cell::new(false),
                last_connection_error: RefCell::default(),
            }
        }))
    }

    /// `adapter.activeTurnId`.
    #[cfg(test)]
    pub fn active_turn_id(&self) -> Option<String> {
        self.0.active_turn_id.borrow().clone()
    }

    #[cfg(test)]
    pub(crate) fn set_thread_id(&self, id: Option<&str>) {
        *self.0.thread_id.borrow_mut() = id.map(str::to_string);
    }

    #[cfg(test)]
    pub(crate) fn set_active_turn_id(&self, id: Option<&str>) {
        *self.0.active_turn_id.borrow_mut() = id.map(str::to_string);
    }

    #[cfg(test)]
    pub(crate) fn has_pending_turn_start(&self) -> bool {
        self.0.pending_turn_start.borrow().is_some()
    }
}

impl AgentRuntimeAdapter for CodexAppServerAdapter {
    fn inspect(&self) -> AdapterFuture<'_, AdapterInspection> {
        let raw: AdapterFuture<'_, Value> = {
            Box::pin(self.inspect_inner())
        };
        Box::pin(async move { AdapterInspection::from_value(&raw.await?) })
    }
    fn create_session(&self, selection: SessionSelection) -> AdapterFuture<'_, ProviderSessionRecord> {
        let raw: AdapterFuture<'_, Value> = {
            let selection = selection.to_value();
            Box::pin(self.create_session_inner(selection))
        };
        Box::pin(async move { ProviderSessionRecord::from_value(&raw.await?) })
    }
    fn resume_session(&self, request: SessionResume) -> AdapterFuture<'_, ProviderSessionRecord> {
        let raw: AdapterFuture<'_, Value> = {
            let request = request.to_value();
            Box::pin(self.resume_session_inner(request))
        };
        Box::pin(async move { ProviderSessionRecord::from_value(&raw.await?) })
    }
    fn start_turn(&self, request: TurnStart) -> AdapterFuture<'_, TurnStarted> {
        let request = request.to_value();
        let raw: AdapterFuture<'_, Value> = {
            Box::pin(self.start_turn_inner(request))
        };
        Box::pin(async move { TurnStarted::from_value(&raw.await?) })
    }
    fn interrupt_turn(&self, request: TurnInterrupt) -> AdapterFuture<'_, ()> {
        let request = request.to_value();
        let raw: AdapterFuture<'_, Value> = {
            Box::pin(self.interrupt_turn_inner(request))
        };
        Box::pin(async move { raw.await.map(|_| ()) })
    }
    fn reconcile_turn(&self, turn_id: String) -> AdapterFuture<'_, ()> {
        Box::pin(async move { self.reconcile_native_turn(&turn_id).await })
    }
    fn dispose(&self) -> AdapterFuture<'_, ()> {
        Box::pin(self.dispose_with("Codex app-server adapter closed."))
    }
    fn implements(&self, name: &str) -> bool {
        // A missing helper must fail the selection, never fall back to
        // asking the model to run a local command in the sandbox.
        matches!(
            name,
            "computerTool"
                | "bootstrapSession"
                | "steerTurn"
                | "resolveApproval"
                | "resolveQuestion"
                | "forkSession"
                | "compactSession"
                | "referenceMentionDelivery"
                | "getSessionHistoryPort"
        )
    }
    fn bootstrap_session(&self, request: Value) -> AdapterFuture<'_, Value> {
        Box::pin(self.bootstrap_session_inner(request))
    }
    fn steer_turn(&self, request: TurnSteer) -> AdapterFuture<'_, ()> {
        let request = request.to_value();
        let raw: AdapterFuture<'_, Value> = {
            Box::pin(self.steer_turn_inner(request))
        };
        Box::pin(async move { raw.await.map(|_| ()) })
    }
    fn resolve_approval(&self, request: ApprovalResolution) -> AdapterFuture<'_, ()> {
        let request = request.to_value();
        let raw: AdapterFuture<'_, Value> = {
            let result = self.resolve_approval_now(&request).map(|()| Value::Null);
            Box::pin(async move { result })
        };
        Box::pin(async move { raw.await.map(|_| ()) })
    }
    fn resolve_question(&self, request: QuestionResolution) -> AdapterFuture<'_, ()> {
        let request = request.to_value();
        let raw: AdapterFuture<'_, Value> = {
            let result = self.resolve_question_now(&request).map(|()| Value::Null);
            Box::pin(async move { result })
        };
        Box::pin(async move { raw.await.map(|_| ()) })
    }
    fn fork_session(&self, request: Value) -> AdapterFuture<'_, Value> {
        Box::pin(self.fork_session_inner(request))
    }
    fn compact_session(&self) -> AdapterFuture<'_, Value> {
        Box::pin(self.compact_session_inner())
    }
    fn reference_mention_delivery(&self, _reference: &Value) -> Option<&'static str> {
        Some("path")
    }
    fn session_history_port(&self) -> Option<Rc<dyn SessionHistoryPort>> {
        Some(Rc::new(CodexHistoryPort(self.clone())))
    }
}

/// `adapter.getSessionHistoryPort()`.
struct CodexHistoryPort(CodexAppServerAdapter);

impl SessionHistoryPort for CodexHistoryPort {
    fn source_scope_id(&self) -> Option<String> {
        Some(self.0.0.source_scope_id.clone())
    }
    fn implements(&self, method: &str) -> bool {
        matches!(method, "discover" | "hydrate")
    }
    fn discover(
        &self,
        cursor: Option<String>,
        limit: usize,
        signal: CancelSignal,
    ) -> AdapterFuture<'_, Value> {
        Box::pin(
            self.0
                .discover_sessions(cursor, Some(Value::from(limit)), Some(signal)),
        )
    }
    fn hydrate(&self, _signal: CancelSignal) -> AdapterFuture<'_, Value> {
        Box::pin(self.0.read_history_result())
    }
}
