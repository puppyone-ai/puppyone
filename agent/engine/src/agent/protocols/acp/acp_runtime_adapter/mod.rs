//! `protocols/acp/acp-runtime-adapter.mjs`: a provider-neutral,
//! workspace-bound adapter for a local ACP Agent harness.
mod history;
mod lifecycle;
mod state;
mod turns;

use crate::agent::runtime::agent_runtime_port::{AdapterInspection, ProviderSessionRecord};
use crate::agent::runtime::adapter_commands::{
    AdapterCommand as _, ApprovalResolution, QuestionResolution, SessionResume, SessionSelection,
    TurnInterrupt, TurnStart, TurnStarted,
};
use super::acp_client::{AcpClient, AcpDelegate, AcpHandshakeState};
use super::acp_event_normalizer::{AcpEventNormalizer, normalize_acp_prompt_usage};
use super::acp_history_discovery::discover_acp_history;
use super::acp_history_replay::AcpHistoryReplay;
use super::acp_interactions::{
    PendingApproval, PendingQuestion, acp_handle_extension_request, acp_request_permission,
    acp_resolve_approval, acp_resolve_pending, acp_resolve_question,
};
use super::acp_limits::ACP_INLINE_IMAGE_MAX_BYTES;
use super::acp_native_values::{
    SessionConfig, array, event, is_unavailable_acp_session_error, public_models, public_modes,
    public_providers, record, text,
};
use super::acp_prompt_input::{
    ACP_NATIVE_IMAGE_MIME_TYPES, AcpReferenceProfile, build_acp_prompt_blocks,
    materialize_acp_references,
};
use super::acp_session_config::{
    resolve_acp_efforts, resolve_acp_models, resolve_acp_modes, resolve_requested_acp_effort,
    resolve_requested_acp_mode,
};
use super::acp_standby::{AcpStandbyEntry, AcpStandbyPool, PrecreatedAcpSession};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::domain::agent_events::redact_secret_text;
use crate::agent::application::agent_input_policy::requires_runtime_setup;
use crate::agent::contract::js::{self, Obj};
use crate::agent::contract::native_session_id::native_session_id;
use crate::agent::runtime::agent_history_read_result::agent_history_read_result;
use crate::agent::runtime::agent_runtime_port::{
    AdapterFuture, AgentRuntimeAdapter, agent_provider_session_unavailable_error,
};
use crate::agent::runtime::agent_session_history_port::SessionHistoryPort;
use crate::agent::runtime::native_persistence_reporter::NativePersistenceReporter;
use crate::agent::security::acp_workspace_files::AcpWorkspaceFileSystem;
use crate::agent::security::authorized_project_instructions::{
    format_authorized_project_instructions, load_authorized_project_instructions,
};
use crate::agent::runtime::tasks::CancelSignal;
use crate::agent::transports::jsonl_rpc_connection::{ConnectionEvent, ConnectionOptions};
use crate::agent::transports::rpc_connection::{
    ConnectionFactory, RpcConnection, jsonl_rpc_connection_factory,
};
use crate::clock;
use crate::platform::paths;
use futures_util::future::LocalBoxFuture;
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::LazyLock;
use std::time::Duration;
use tokio::task::spawn_local;

const METADATA_SETTLE_MS: u64 = 75;

/// The readiness `environment`, or the host environment when absent.
pub fn readiness_environment(readiness: &Value) -> impl Fn(&str) -> Option<String> + use<> {
    let environment = readiness
        .get("environment")
        .filter(|e| e.is_object())
        .cloned();
    move |key: &str| match environment.as_ref() {
        Some(environment) => environment
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string),
        None => std::env::var(key).ok(),
    }
}

/// `readiness.argsPrefix`.
pub fn readiness_args_prefix(readiness: &Value) -> Vec<String> {
    readiness
        .get("argsPrefix")
        .and_then(Value::as_array)
        .map(|args| {
            args.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

const ACP_EMBEDDED_TEXT_MIME_TYPES: &[&str] = &[
    "text/*",
    "application/json",
    "application/javascript",
    "application/xml",
    "application/yaml",
    "application/toml",
    "image/svg+xml",
];
const ACP_EMBEDDED_TEXT_EXTENSIONS: &[&str] = &[
    ".bash", ".c", ".cc", ".cfg", ".conf", ".cpp", ".cs", ".css", ".csv", ".env", ".gql", ".go",
    ".graphql", ".h", ".hpp", ".htm", ".html", ".ini", ".java", ".js", ".json", ".jsonl", ".jsx",
    ".kt", ".md", ".mdx", ".mjs", ".cjs", ".py", ".rb", ".rs", ".sh", ".sql", ".svg", ".swift",
    ".toml", ".ts", ".tsv", ".tsx", ".txt", ".xml", ".yaml", ".yml", ".zsh",
];

/// `BASE_ACP_CAPABILITIES`.
pub static BASE_ACP_CAPABILITIES: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "streamingText": true,
        "structuredToolEvents": true,
        "commandOutputStreaming": true,
        "fileChangeEvents": true,
        "manualApprovals": true,
        "structuredQuestions": false,
        "resume": true,
        "fork": false,
        "steer": false,
        "queue": false,
        "attachments": false,
        "contextReferences": true,
        "modelSelection": true,
        "modeSelection": true,
        "slashCommands": true,
        "sessionHistory": false,
        "history": { "discovery": "unsupported", "exactOpen": "unsupported", "hydration": "unsupported" },
        "recovery": { "strategy": "unsupported", "activeExecution": "outcome-unknown", "atomicHandoff": false },
        "usage": true,
        "accountState": true,
        "mcp": true,
        "skills": true,
        "compaction": false,
        "referenceInputs": {
            "schemaVersion": 1,
            "workspace": { "files": true, "directories": true, "crossRoots": true },
            "attachments": {
                "image": {
                    "accepted": false,
                    "mimeTypes": ACP_NATIVE_IMAGE_MIME_TYPES,
                    "maxBytes": ACP_INLINE_IMAGE_MAX_BYTES,
                },
                // ACP requires every Agent to accept resource links. Embedded
                // text is an optional optimization negotiated separately at
                // runtime.
                "text": {
                    "accepted": true,
                    "mimeTypes": ACP_EMBEDDED_TEXT_MIME_TYPES,
                    "extensions": ACP_EMBEDDED_TEXT_EXTENSIONS,
                },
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

/// A runtime-specific completion classifier (`completionInspectorFactory`).
pub trait CompletionInspector {
    /// `inspector.observe(notification)`.
    fn observe(&self, notification: &Value) -> AgentResult<()>;
    /// `inspector.complete({ response })`: payload fields for `turn.completed`.
    fn complete(&self, response: &Value) -> AgentResult<Option<Value>>;
}

/// `completionInspectorFactory({ turnId, runtimeVersion })`.
pub type CompletionInspectorFactory =
    Rc<dyn Fn(&str, Option<String>) -> Option<Rc<dyn CompletionInspector>>>;

/// `processArgs({ mode, workspaceRoot, managed })`.
pub type ProcessArgs = Rc<dyn Fn(&str, &str, bool) -> Vec<String>>;

/// `environmentOverlay({ environment, mode, workspaceRoot, managed })`.
pub type EnvironmentOverlay = Rc<dyn Fn(&Map<String, Value>, &str, &str, bool) -> Value>;

/// `isAlreadyAuthenticated({ client, authenticationMethodId })`.
pub type AlreadyAuthenticated =
    Rc<dyn Fn(AcpClient, String) -> LocalBoxFuture<'static, AgentResult<bool>>>;

/// `logger.warn(message)`.
pub type Logger = Rc<dyn Fn(&str)>;

/// `authenticationMethodSelector(authMethods)`.
pub type AuthenticationMethodSelector = Rc<dyn Fn(&[Value]) -> Option<String>>;

/// `projectInstructionLoader(workspaceRoot)`.
pub type ProjectInstructionLoader = Rc<dyn Fn(&str) -> AgentResult<Option<Value>>>;

/// `new AcpRuntimeAdapter({ … })`.
#[derive(Clone)]
pub struct AcpAdapterOptions {
    pub readiness: Value,
    pub source_scope_id: Option<String>,
    pub workspace_root: String,
    pub runtime_descriptor: Value,
    pub managed: bool,
    pub app_version: String,
    pub on_event: Rc<dyn Fn(Value)>,
    pub on_exit: Rc<dyn Fn(Value)>,
    pub on_session_persisted: Option<Rc<dyn Fn(Value)>>,
    /// `logger.warn(message)`.
    pub logger: Option<Logger>,
    pub connection_factory: Option<ConnectionFactory>,
    pub project_instruction_loader: Option<ProjectInstructionLoader>,
    pub process_args: Option<ProcessArgs>,
    pub environment_overlay: Option<EnvironmentOverlay>,
    pub account_type: Option<String>,
    pub created_title: Option<String>,
    pub resumed_title: Option<String>,
    pub authentication_method_id: Option<String>,
    pub authentication_method_selector: Option<AuthenticationMethodSelector>,
    pub is_already_authenticated: Option<AlreadyAuthenticated>,
    pub capability_overrides: Value,
    /// `referenceInputProfile.embeddedText`.
    pub embedded_text: bool,
    pub question_methods: Vec<String>,
    pub completion_inspector_factory: Option<CompletionInspectorFactory>,
    pub event_source: Option<String>,
    pub max_leading_non_json_lines: Option<usize>,
    pub on_dispose: Option<Rc<dyn Fn()>>,
    /// Optional per-workspace single-slot standby handover pool (ADR-024).
    pub standby: Option<AcpStandbyPool>,
}

impl AcpAdapterOptions {
    /// The required options; the rest take the product defaults.
    pub fn new(readiness: Value, workspace_root: &str, runtime_descriptor: Value) -> Self {
        Self {
            readiness,
            source_scope_id: None,
            workspace_root: workspace_root.into(),
            runtime_descriptor,
            managed: false,
            app_version: "0.0.0".into(),
            on_event: Rc::new(|_| {}),
            on_exit: Rc::new(|_| {}),
            on_session_persisted: None,
            logger: None,
            connection_factory: None,
            project_instruction_loader: None,
            process_args: None,
            environment_overlay: None,
            account_type: None,
            created_title: None,
            resumed_title: None,
            authentication_method_id: None,
            authentication_method_selector: None,
            is_already_authenticated: None,
            capability_overrides: json!({}),
            embedded_text: false,
            question_methods: Vec::new(),
            completion_inspector_factory: None,
            event_source: None,
            max_leading_non_json_lines: None,
            on_dispose: None,
            standby: None,
        }
    }
}

/// The running turn (`adapter.activeTurn`).
pub struct ActiveTurn {
    pub turn_id: String,
    normalizer: RefCell<AcpEventNormalizer>,
    completion_inspector: Option<Rc<dyn CompletionInspector>>,
    interrupted: Cell<bool>,
    references: Vec<Value>,
}

/// The adapter's state, shared with its interaction handlers.
pub struct Inner {
    readiness: Value,
    source_scope_id: String,
    workspace_root: String,
    runtime_descriptor: Value,
    managed: bool,
    app_version: String,
    on_event: Rc<dyn Fn(Value)>,
    on_exit: Rc<dyn Fn(Value)>,
    persistence_reporter: NativePersistenceReporter,
    logger: Option<Logger>,
    connection_factory: ConnectionFactory,
    project_instruction_loader: ProjectInstructionLoader,
    process_args: ProcessArgs,
    environment_overlay: Option<EnvironmentOverlay>,
    account_type: Value,
    created_title: String,
    resumed_title: String,
    authentication_method_id: Option<String>,
    authentication_method_selector: Option<AuthenticationMethodSelector>,
    is_already_authenticated: Option<AlreadyAuthenticated>,
    authenticated_method_id: RefCell<Option<String>>,
    capability_overrides: Value,
    embedded_text: bool,
    pub(super) question_methods: HashSet<String>,
    completion_inspector_factory: Option<CompletionInspectorFactory>,
    event_source: String,
    max_leading_non_json_lines: Option<usize>,
    on_dispose: Option<Rc<dyn Fn()>>,
    standby: Option<AcpStandbyPool>,
    connection: RefCell<Option<Rc<dyn RpcConnection>>>,
    exit_listener_id: Cell<Option<u64>>,
    closing_connections: RefCell<Vec<Rc<dyn RpcConnection>>>,
    client: RefCell<Option<AcpClient>>,
    connection_mode: RefCell<Option<String>>,
    pub(super) session_id: RefCell<Option<String>>,
    session_config: RefCell<SessionConfig>,
    commands: RefCell<Vec<Value>>,
    pub(super) active_turn: RefCell<Option<Rc<ActiveTurn>>>,
    pub(super) pending_approvals: RefCell<Vec<PendingApproval>>,
    pub(super) pending_questions: RefCell<Vec<PendingQuestion>>,
    exit_expected: Cell<bool>,
    disposed: Cell<bool>,
    historical_events: RefCell<Vec<Value>>,
    history_replay: RefCell<Option<AcpHistoryReplay>>,
    history_coverage: RefCell<Option<String>>,
}

use state::{present, refusal_error_message, required_id};

/// `AcpRuntimeAdapter`.
#[derive(Clone)]
pub struct AcpRuntimeAdapter(Rc<Inner>);

impl AcpRuntimeAdapter {
    pub fn new(options: AcpAdapterOptions) -> AgentResult<Self> {
        if !js::truthy_opt(options.runtime_descriptor.get("id")) {
            return Err(
                AgentError::new("ACP runtime adapter requires a runtime descriptor.")
                    .with_name("TypeError"),
            );
        }
        let display_name =
            js::str_or_empty(options.runtime_descriptor.get("displayName")).to_string();
        let workspace_root = paths::absolute(&options.workspace_root)
            .to_string_lossy()
            .into_owned();
        let report = options
            .on_session_persisted
            .clone()
            .unwrap_or_else(|| Rc::new(|_| {}));
        let created_title = options
            .created_title
            .clone()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("New {display_name} session"));
        let resumed_title = options
            .resumed_title
            .clone()
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("{display_name} session"));
        let runtime_id = js::str_or_empty(options.runtime_descriptor.get("id")).to_string();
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
                        let (Some(client), id) = (inner.client(), inner.session()) else {
                            return Ok(None);
                        };
                        let page = discover_acp_history(
                            &client,
                            &inner.workspace_root,
                            &inner.created_title,
                            None,
                            None,
                        )
                        .await?;
                        let found = page["supported"] == true
                            && page["sessions"].as_array().is_some_and(|sessions| {
                                sessions.iter().any(|entry| {
                                    entry["providerSessionId"].as_str() == id.as_deref()
                                })
                            });
                        Ok(found.then(|| json!({ "providerSessionId": id, "sourceScopeId": inner.source_scope_id })))
                    })
                }),
                report,
                Rc::new(move || closed.upgrade().is_none_or(|inner| inner.disposed.get())),
            );
            Inner {
                readiness: if options.readiness.is_object() {
                    options.readiness.clone()
                } else {
                    json!({})
                },
                source_scope_id: options
                    .source_scope_id
                    .clone()
                    .unwrap_or_else(|| "default".into()),
                workspace_root,
                runtime_descriptor: options.runtime_descriptor.clone(),
                managed: options.managed,
                app_version: options.app_version.clone(),
                on_event: options.on_event.clone(),
                on_exit: options.on_exit.clone(),
                persistence_reporter: reporter,
                logger: options.logger.clone(),
                connection_factory: options
                    .connection_factory
                    .clone()
                    .unwrap_or_else(jsonl_rpc_connection_factory),
                project_instruction_loader: options
                    .project_instruction_loader
                    .clone()
                    .unwrap_or_else(|| {
                        Rc::new(|root| load_authorized_project_instructions(root, None))
                    }),
                process_args: options.process_args.clone().unwrap_or_else(|| {
                    Rc::new(|_mode, root, _managed| vec!["acp".into(), format!("--cwd={root}")])
                }),
                environment_overlay: options.environment_overlay.clone(),
                account_type: options
                    .account_type
                    .clone()
                    .map_or_else(|| Value::from(runtime_id.as_str()), Value::from),
                created_title,
                resumed_title,
                authentication_method_id: options
                    .authentication_method_id
                    .as_ref()
                    .map(|id| text(Some(&Value::from(id.as_str())), 160))
                    .filter(|id| !id.is_empty()),
                authentication_method_selector: options.authentication_method_selector.clone(),
                is_already_authenticated: options.is_already_authenticated.clone(),
                authenticated_method_id: RefCell::default(),
                capability_overrides: if options.capability_overrides.is_object() {
                    options.capability_overrides.clone()
                } else {
                    json!({})
                },
                embedded_text: options.embedded_text,
                question_methods: options
                    .question_methods
                    .iter()
                    .map(|method| text(Some(&Value::from(method.as_str())), 160))
                    .filter(|method| !method.is_empty())
                    .collect(),
                completion_inspector_factory: options.completion_inspector_factory.clone(),
                event_source: options.event_source.clone().unwrap_or_else(|| {
                    format!(
                        "{}-acp",
                        if runtime_id.is_empty() {
                            "agent"
                        } else {
                            &runtime_id
                        }
                    )
                }),
                max_leading_non_json_lines: options.max_leading_non_json_lines,
                on_dispose: options.on_dispose.clone(),
                standby: options.standby.clone(),
                connection: RefCell::default(),
                exit_listener_id: Cell::new(None),
                closing_connections: RefCell::default(),
                client: RefCell::default(),
                connection_mode: RefCell::default(),
                session_id: RefCell::default(),
                session_config: RefCell::default(),
                commands: RefCell::default(),
                active_turn: RefCell::default(),
                pending_approvals: RefCell::default(),
                pending_questions: RefCell::default(),
                exit_expected: Cell::new(false),
                disposed: Cell::new(false),
                historical_events: RefCell::default(),
                history_replay: RefCell::default(),
                history_coverage: RefCell::default(),
            }
        })))
    }
}

impl AgentRuntimeAdapter for AcpRuntimeAdapter {
    fn inspect(&self) -> AdapterFuture<'_, AdapterInspection> {
        let raw: AdapterFuture<'_, Value> = {
            Box::pin(self.inspect_now())
        };
        Box::pin(async move { AdapterInspection::from_value(&raw.await?) })
    }
    fn create_session(&self, selection: SessionSelection) -> AdapterFuture<'_, ProviderSessionRecord> {
        let raw: AdapterFuture<'_, Value> = {
            let selection = selection.to_value();
            Box::pin(async move {
                let request = Obj::from(&selection).set("kind", "create").build();
                Ok(self.bootstrap(&request).await?["providerSession"].clone())
            })
        };
        Box::pin(async move { ProviderSessionRecord::from_value(&raw.await?) })
    }
    fn resume_session(&self, request: SessionResume) -> AdapterFuture<'_, ProviderSessionRecord> {
        let raw: AdapterFuture<'_, Value> = {
            let request = request.to_value();
            Box::pin(async move {
                let request = Obj::from(&request).set("kind", "resume").build();
                Ok(self.bootstrap(&request).await?["providerSession"].clone())
            })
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
            Box::pin(self.interrupt_inner(request))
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
                | "resolveApproval"
                | "resolveQuestion"
                | "forkSession"
                | "deleteNativeSession"
                | "referenceMentionDelivery"
                | "getSessionHistoryPort"
        )
    }
    fn bootstrap_session(&self, request: Value) -> AdapterFuture<'_, Value> {
        Box::pin(async move { self.bootstrap(&request).await })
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
        Box::pin(self.fork_inner(request))
    }
    fn delete_native_session(&self, request: Value) -> AdapterFuture<'_, Value> {
        Box::pin(self.delete_inner(request))
    }
    fn reference_mention_delivery(&self, _reference: &Value) -> Option<&'static str> {
        Some("resource")
    }
    fn session_history_port(&self) -> Option<Rc<dyn SessionHistoryPort>> {
        Some(Rc::new(AcpHistoryPort(self.clone())))
    }
}

/// `adapter.getSessionHistoryPort()`.
struct AcpHistoryPort(AcpRuntimeAdapter);

impl SessionHistoryPort for AcpHistoryPort {
    fn source_scope_id(&self) -> Option<String> {
        Some(self.0.0.source_scope_id.clone())
    }
    fn implements(&self, method: &str) -> bool {
        matches!(method, "discover" | "hydrate")
    }
    fn discover(
        &self,
        cursor: Option<String>,
        _limit: usize,
        signal: CancelSignal,
    ) -> AdapterFuture<'_, Value> {
        Box::pin(self.0.discover_sessions(cursor, Some(signal)))
    }
    fn hydrate(&self, _signal: CancelSignal) -> AdapterFuture<'_, Value> {
        let result = self.0.read_history_result();
        Box::pin(async move { result })
    }
}
