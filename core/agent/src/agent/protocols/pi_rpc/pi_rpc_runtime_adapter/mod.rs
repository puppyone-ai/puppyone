//! `protocols/pi-rpc/pi-rpc-runtime-adapter.mjs`: the shared adapter for a
//! user-owned Pi CLI or a product-owned Pi SDK worker.
mod lifecycle;
mod protocol;
mod turns;

pub use protocol::normalize_pi_models;
use crate::agent::runtime::agent_runtime_port::{AdapterInspection, ProviderSessionRecord};
use crate::agent::runtime::adapter_commands::{
    AdapterCommand as _, ApprovalResolution, QuestionResolution, SessionResume, SessionSelection,
    TurnInterrupt, TurnStart, TurnStarted, TurnSteer,
};
use protocol::{
    dialog_method, normalize_pi_commands, normalize_pi_providers, parse_model,
    pi_account_state, pi_capabilities_for_runtime, provider_session, qualified_model,
};

use super::pi_event_normalizer::{PiEventState, normalize_pi_history, normalize_pi_rpc_event};
use super::pi_prompt_input::{
    PI_NATIVE_IMAGE_MAX_BYTES, PI_NATIVE_IMAGE_MIME_TYPES, build_pi_turn_input,
};
use super::pi_rpc_client::{
    PiClient, PiClientEvent, PiClientFactory, PiClientOptions, pi_rpc_client_factory,
};
use crate::agent::domain::agent_error::{AgentError, AgentErrorCode, AgentResult};
use crate::agent::domain::agent_events::{bound_renderer_value, redact_secret_text, redact_secrets};
use crate::agent::application::agent_input_policy::requires_runtime_setup;
use crate::agent::contract::js::{self, Obj};
use crate::agent::runtime::agent_history_read_result::agent_history_read_result;
use crate::agent::runtime::agent_runtime_port::{
    AdapterFuture, AgentRuntimeAdapter, agent_provider_session_unavailable_error,
};
use crate::agent::runtime::agent_session_history_port::SessionHistoryPort;
use crate::agent::runtime::native_persistence_reporter::NativePersistenceReporter;
use crate::agent::runtime::tasks::CancelSignal;
use crate::agent::transports::jsonl_rpc_connection::{RequestOptions, Spawner};
use crate::clock;
use crate::text;
use regex::Regex;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::sync::LazyLock;

const PI_REASONING_LEVELS: &[&str] = &["off", "minimal", "low", "medium", "high"];

static SESSION_UNAVAILABLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)session.+(?:not found|unavailable|does not exist)").expect("pattern")
});
static CONFIRMED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:yes|true|confirm|continue)$").expect("pattern"));
static SAFE_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9:._-]{1,256}$").expect("pattern"));
static NAMESPACE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9-]{1,80}$").expect("pattern"));

/// `PI_CAPABILITIES`.
pub static PI_CAPABILITIES: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "streamingText": true,
        "structuredToolEvents": true,
        "commandOutputStreaming": true,
        "fileChangeEvents": true,
        "manualApprovals": false,
        "structuredQuestions": true,
        "resume": true,
        "fork": false,
        "steer": true,
        "queue": true,
        "attachments": true,
        "contextReferences": true,
        "modelSelection": true,
        "modeSelection": false,
        "slashCommands": true,
        "sessionHistory": true,
        "history": { "discovery": "unsupported", "exactOpen": "supported", "hydration": "snapshot" },
        "recovery": { "strategy": "snapshot-reload", "activeExecution": "outcome-unknown", "atomicHandoff": false },
        "usage": true,
        "accountState": true,
        "mcp": false,
        "skills": true,
        "compaction": true,
        "revision": "pi-rpc:1",
        "protocol": { "name": "pi-rpc", "version": 1 },
        "constraints": {
            "modelSwitch": "turn-boundary",
            "modeSwitch": "unsupported",
            "forkRequiresIdle": true,
            "compactionRequiresIdle": true,
        },
        "referenceInputs": {
            "schemaVersion": 1,
            "workspace": { "files": true, "directories": true, "crossRoots": true },
            "attachments": {
                "image": {
                    "accepted": true,
                    "mimeTypes": PI_NATIVE_IMAGE_MIME_TYPES,
                    "maxBytes": PI_NATIVE_IMAGE_MAX_BYTES,
                },
                "text": { "accepted": true },
                "audio": { "accepted": false },
                "video": { "accepted": false },
                // Non-media binaries are delivered only as authorized native
                // path mentions; PuppyOne never parses or embeds them.
                "binary": { "accepted": true },
            },
            "limits": {
                "maxCount": 32,
                // Path references are not materialized into the RPC frame.
                // Images keep their narrower limits inside pi-prompt-input.
                "maxBytesPerReference": 25 * 1024 * 1024,
                "maxTotalBytes": 25 * 1024 * 1024,
            },
            "steer": true,
            "attachmentOnly": false,
        },
    })
});

/// `projectInstructionLoader(workspaceRoot)`.
pub type PiInstructionLoader = Rc<dyn Fn(&str) -> AgentResult<Option<Value>>>;
/// `projectInstructionFormatter(value)`.
pub type PiInstructionFormatter = Rc<dyn Fn(&Value) -> Option<String>>;
/// `approvalRequestParser(message)`.
pub type ApprovalRequestParser = Rc<dyn Fn(&Value) -> Option<Value>>;

/// `new PiRpcRuntimeAdapter({ … })`.
#[derive(Clone)]
pub struct PiAdapterOptions {
    pub readiness: Value,
    pub workspace_root: String,
    pub on_event: Rc<dyn Fn(Value)>,
    pub on_exit: Rc<dyn Fn(Value)>,
    pub on_session_persisted: Option<Rc<dyn Fn(Value)>>,
    pub spawner: Option<Spawner>,
    pub client_factory: Option<PiClientFactory>,
    pub on_dispose: Option<Rc<dyn Fn()>>,
    pub runtime_descriptor: Value,
    /// `historySource.sourceScopeId`.
    pub source_scope_id: String,
    pub runtime_label: Option<String>,
    pub runtime_namespace: Option<String>,
    pub provider_source: Option<String>,
    pub account_type: Option<String>,
    pub capabilities: Option<Value>,
    pub runtime_setup_message: Option<String>,
    pub project_instruction_loader: Option<PiInstructionLoader>,
    pub project_instruction_formatter: Option<PiInstructionFormatter>,
    pub approval_request_parser: Option<ApprovalRequestParser>,
    pub sensitive_values: Vec<String>,
}

impl PiAdapterOptions {
    pub fn new(
        readiness: Value,
        workspace_root: &str,
        runtime_descriptor: Value,
        source_scope_id: String,
    ) -> Self {
        Self {
            readiness,
            workspace_root: workspace_root.into(),
            on_event: Rc::new(|_| {}),
            on_exit: Rc::new(|_| {}),
            on_session_persisted: None,
            spawner: None,
            client_factory: None,
            on_dispose: None,
            runtime_descriptor,
            source_scope_id,
            runtime_label: None,
            runtime_namespace: None,
            provider_source: None,
            account_type: None,
            capabilities: None,
            runtime_setup_message: None,
            project_instruction_loader: None,
            project_instruction_formatter: None,
            approval_request_parser: None,
            sensitive_values: Vec::new(),
        }
    }
}

struct PendingApproval {
    request_id: String,
    rpc_id: String,
    turn_id: String,
    scope_key: Option<String>,
    available_decisions: Vec<&'static str>,
}

struct PendingQuestion {
    request_id: String,
    rpc_id: String,
    method: String,
    turn_id: String,
    item_id: String,
}

type ActiveState = Rc<RefCell<PiEventState>>;

/// The adapter's state.
pub struct Inner {
    readiness: Value,
    workspace_root: String,
    on_event: Rc<dyn Fn(Value)>,
    on_exit: Rc<dyn Fn(Value)>,
    persistence_reporter: NativePersistenceReporter,
    spawner: Option<Spawner>,
    client_factory: PiClientFactory,
    on_dispose: Option<Rc<dyn Fn()>>,
    runtime_descriptor: Value,
    source_scope_id: String,
    runtime_label: String,
    runtime_namespace: String,
    provider_source: String,
    account_type: String,
    capabilities: Value,
    runtime_setup_message: String,
    project_instruction_loader: Option<PiInstructionLoader>,
    project_instruction_formatter: PiInstructionFormatter,
    approval_request_parser: Option<ApprovalRequestParser>,
    sensitive_values: Vec<String>,
    clients: RefCell<Vec<Rc<dyn PiClient>>>,
    client: RefCell<Option<Rc<dyn PiClient>>>,
    session_id: RefCell<Option<String>>,
    session_state: RefCell<Option<Value>>,
    active_state: RefCell<Option<ActiveState>>,
    pending_approvals: RefCell<Vec<PendingApproval>>,
    pending_questions: RefCell<Vec<PendingQuestion>>,
    session_approval_scopes: RefCell<HashSet<String>>,
    disposed: Cell<bool>,
    dispose_notified: Cell<bool>,
    last_protocol_error: RefCell<Option<String>>,
}

fn bounded(value: Option<&Value>, limit: usize) -> String {
    value
        .and_then(Value::as_str)
        .map(|s| text::head16(s.trim(), limit).to_string())
        .unwrap_or_default()
}

fn bounded_str(value: &str, limit: usize) -> String {
    bounded(Some(&Value::from(value)), limit)
}

fn non_empty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

fn safe_id(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|v| SAFE_ID.is_match(v))
        .map(str::to_string)
}

fn error_text(error: &AgentError) -> String {
    redact_secret_text(&error.message)
}

fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// `PiRpcRuntimeAdapter`.
#[derive(Clone)]
pub struct PiRpcRuntimeAdapter(Rc<Inner>);

impl PiRpcRuntimeAdapter {
    pub fn new(options: PiAdapterOptions) -> AgentResult<Self> {
        if !js::truthy_opt(options.runtime_descriptor.get("id")) {
            return Err(
                AgentError::new("A Pi RPC runtime descriptor is required.").with_name("TypeError")
            );
        }
        if options.source_scope_id.is_empty() {
            return Err(
                AgentError::new("A Pi RPC history source is required.").with_name("TypeError")
            );
        }
        let descriptor_text = |key: &str| {
            options
                .runtime_descriptor
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        let runtime_label = non_empty(bounded_str(
            &options
                .runtime_label
                .clone()
                .or_else(|| descriptor_text("displayName"))
                .unwrap_or_else(|| "Pi".into()),
            80,
        ))
        .unwrap_or_else(|| "Pi".into());
        let namespace_input = options
            .runtime_namespace
            .clone()
            .or_else(|| descriptor_text("id"))
            .unwrap_or_else(|| "pi".into());
        let runtime_namespace = if NAMESPACE.is_match(&namespace_input) {
            namespace_input
        } else {
            "pi".into()
        };
        let provider_source = non_empty(bounded_str(
            &options
                .provider_source
                .clone()
                .or_else(|| descriptor_text("id"))
                .unwrap_or_else(|| "pi".into()),
            80,
        ))
        .unwrap_or_else(|| runtime_namespace.clone());
        let account_type = non_empty(bounded_str(
            &options
                .account_type
                .clone()
                .or_else(|| descriptor_text("id"))
                .unwrap_or_else(|| "pi".into()),
            80,
        ))
        .unwrap_or_else(|| runtime_namespace.clone());
        let setup_message = bounded_str(
            &options.runtime_setup_message.clone().unwrap_or_else(|| {
                format!("{runtime_label} has no authenticated model providers. Configure one, then refresh.")
            }),
            2_000,
        );
        let report = options
            .on_session_persisted
            .clone()
            .unwrap_or_else(|| Rc::new(|_| {}));
        Ok(Self(Rc::new_cyclic(|weak: &Weak<Inner>| {
            let verifier = weak.clone();
            let closed = weak.clone();
            let reporter = NativePersistenceReporter::new(
                Rc::new(move || {
                    let weak = verifier.clone();
                    Box::pin(async move {
                        let Some(inner) = weak.upgrade() else {
                            return Ok(None);
                        };
                        let (Some(id), Some(client)) = (inner.session(), inner.client()) else {
                            return Ok(None);
                        };
                        let state = client
                            .request("get_state", json!({}), RequestOptions::default())
                            .await?;
                        let file = state.get("sessionFile").and_then(Value::as_str);
                        let Some(file) = file.filter(|_| state["sessionId"] == id.as_str()) else {
                            return Ok(None);
                        };
                        if !crate::platform::paths::is_absolute(file) {
                            return Ok(None);
                        }
                        // Stat only the exact artifact returned by the native
                        // RPC, never scan or parse its store.
                        let artifact = std::fs::metadata(file)?;
                        let current = inner.session().as_deref() == Some(id.as_str());
                        Ok((artifact.is_file() && artifact.len() > 0 && current)
                            .then(|| json!({ "providerSessionId": id, "sourceScopeId": inner.source_scope_id })))
                    })
                }),
                report,
                Rc::new(move || closed.upgrade().is_none_or(|inner| inner.disposed.get())),
            );
            Inner {
                readiness: options.readiness.clone(),
                workspace_root: options.workspace_root.clone(),
                on_event: options.on_event.clone(),
                on_exit: options.on_exit.clone(),
                persistence_reporter: reporter,
                spawner: options.spawner.clone(),
                client_factory: options
                    .client_factory
                    .clone()
                    .unwrap_or_else(pi_rpc_client_factory),
                on_dispose: options.on_dispose.clone(),
                runtime_descriptor: options.runtime_descriptor.clone(),
                source_scope_id: options.source_scope_id.clone(),
                runtime_label,
                runtime_namespace,
                provider_source,
                account_type,
                capabilities: options
                    .capabilities
                    .clone()
                    .unwrap_or_else(|| PI_CAPABILITIES.clone()),
                runtime_setup_message: setup_message,
                project_instruction_loader: options.project_instruction_loader.clone(),
                project_instruction_formatter: options
                    .project_instruction_formatter
                    .clone()
                    .unwrap_or_else(|| {
                        Rc::new(|value: &Value| {
                            value
                                .get("text")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                        })
                    }),
                approval_request_parser: options.approval_request_parser.clone(),
                sensitive_values: options.sensitive_values.clone(),
                clients: RefCell::default(),
                client: RefCell::default(),
                session_id: RefCell::default(),
                session_state: RefCell::default(),
                active_state: RefCell::default(),
                pending_approvals: RefCell::default(),
                pending_questions: RefCell::default(),
                session_approval_scopes: RefCell::default(),
                disposed: Cell::new(false),
                dispose_notified: Cell::new(false),
                last_protocol_error: RefCell::default(),
            }
        })))
    }

    /// `adapter.hasActiveProcess()`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn has_active_process(&self) -> bool {
        !self.0.clients.borrow().is_empty()
    }

    /// `adapter.referenceMentionDelivery(reference)`.
    pub fn mention_delivery(reference: &Value) -> &'static str {
        if reference
            .get("mime")
            .and_then(Value::as_str)
            .is_some_and(|mime| PI_NATIVE_IMAGE_MIME_TYPES.contains(&mime))
        {
            "resource"
        } else {
            "path"
        }
    }
}

impl AgentRuntimeAdapter for PiRpcRuntimeAdapter {
    fn inspect(&self) -> AdapterFuture<'_, AdapterInspection> {
        let raw: AdapterFuture<'_, Value> = {
            Box::pin(self.inspect_now())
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
    fn dispose(&self) -> AdapterFuture<'_, ()> {
        Box::pin(self.dispose_with(None))
    }
    fn implements(&self, name: &str) -> bool {
        matches!(
            name,
            "bootstrapSession"
                | "steerTurn"
                | "resolveApproval"
                | "resolveQuestion"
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
    fn compact_session(&self) -> AdapterFuture<'_, Value> {
        Box::pin(self.compact_session_inner())
    }
    fn reference_mention_delivery(&self, reference: &Value) -> Option<&'static str> {
        Some(Self::mention_delivery(reference))
    }
    fn session_history_port(&self) -> Option<Rc<dyn SessionHistoryPort>> {
        Some(Rc::new(PiHistoryPort(self.clone())))
    }
}

/// `adapter.getSessionHistoryPort()`: hydration only.
struct PiHistoryPort(PiRpcRuntimeAdapter);

impl SessionHistoryPort for PiHistoryPort {
    fn source_scope_id(&self) -> Option<String> {
        Some(self.0.0.source_scope_id.clone())
    }
    fn implements(&self, method: &str) -> bool {
        method == "hydrate"
    }
    fn hydrate(&self, _signal: CancelSignal) -> AdapterFuture<'_, Value> {
        Box::pin(self.0.read_history_result())
    }
}
