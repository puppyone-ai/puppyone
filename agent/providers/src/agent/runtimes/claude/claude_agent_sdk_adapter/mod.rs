//! `runtimes/claude/claude-agent-sdk-adapter.mjs`: Claude Code through the
//! official Agent SDK. One persistent native query serves every turn of a
//! session while its configuration is unchanged; the SDK's history helpers
//! read the same Claude Code profile the query runs in.
mod lifecycle;
mod turns;

use crate::agent::runtime::agent_runtime_port::{AdapterInspection, ProviderSessionRecord};
use crate::agent::runtime::adapter_commands::{
    AdapterCommand as _, ApprovalResolution, QuestionResolution, SessionResume, SessionSelection,
    TurnInterrupt, TurnStart, TurnStarted,
};
use super::claude_agent_sdk::{
    CanUseTool, ClaudeQuery, ClaudeSdk, ForkSessionOptions, PermissionOptions, PromptSource,
    QueryOptions, SpawnClaudeCodeProcess, SystemPrompt,
};
use super::claude_discovery::{SdkLoader, default_sdk_loader};
use super::claude_events::{ClaudeEventState, normalize_claude_message};
use super::claude_history_discovery::discover_claude_history;
use super::claude_history_reader::read_claude_history;
use super::claude_history_source::claude_history_source;
use super::claude_identity::CLAUDE_RUNTIME_DESCRIPTOR;
use super::claude_interactions::{
    ClaudeInteractionHost, ClaudePendingInteractions, claude_request_permission,
    claude_resolve_approval, claude_resolve_pending, claude_resolve_question,
};
use super::claude_message_channel::{ClaudeMessageChannel, create_claude_user_message};
use super::claude_native_values::{
    bounded, clean_environment, compatible_claude_effort, normalize_account, normalize_commands,
    normalize_date, normalize_models, normalize_providers,
};
use super::claude_prompt_input::{
    CLAUDE_NATIVE_IMAGE_MAX_BYTES, CLAUDE_NATIVE_IMAGE_MIME_TYPES,
    build_claude_user_message_content,
};
use super::claude_spawn::{ClaudeSpawnOptions, create_claude_spawn};
use crate::agent::application::agent_input_policy::requires_runtime_setup;
use crate::agent::contract::js::{self, Obj};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::domain::agent_events::redact_secret_text;
use crate::agent::runtime::agent_runtime_port::{
    AdapterFuture, AgentRuntimeAdapter, agent_provider_session_unavailable_error,
};
use crate::agent::runtime::agent_session_history_port::SessionHistoryPort;
use crate::agent::runtime::native_persistence_reporter::NativePersistenceReporter;
use crate::agent::runtime::tasks::{CancelSignal, Canceller, SharedTask, shared};
use crate::agent::security::authorized_project_instructions::{
    format_authorized_project_instructions, load_authorized_project_instructions,
};
#[cfg(test)]
use crate::agent::security::authorized_workspace_reference_prompt::format_authorized_workspace_reference_prompt;
use crate::clock;
use crate::platform::paths;
use crate::text;
use futures_util::future::LocalBoxFuture;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::LazyLock;
use std::time::Duration;
use tokio::task::spawn_local;

const INSPECTION_TIMEOUT_MS: u64 = 30_000;
const CLAUDE_PROJECT_INSTRUCTION_NAMES: &[&str] = &["CLAUDE.md", "AGENTS.md", "CONTEXT.md"];

/// `CLAUDE_CAPABILITIES`.
pub static CLAUDE_CAPABILITIES: LazyLock<Value> = LazyLock::new(|| {
    json!({
        "streamingText": true,
        "structuredToolEvents": true,
        "commandOutputStreaming": true,
        "fileChangeEvents": true,
        "manualApprovals": true,
        "structuredQuestions": true,
        "resume": true,
        "fork": true,
        "steer": false,
        "queue": false,
        "attachments": true,
        "contextReferences": true,
        "modelSelection": true,
        "modeSelection": true,
        "slashCommands": true,
        "sessionHistory": true,
        "history": { "discovery": "paged", "exactOpen": "supported", "hydration": "snapshot" },
        "recovery": { "strategy": "snapshot-reload", "activeExecution": "outcome-unknown", "atomicHandoff": false },
        "usage": true,
        "accountState": true,
        "mcp": true,
        "skills": true,
        "compaction": false,
        "revision": "claude-agent-sdk:0.3.159",
        "protocol": { "name": "claude-agent-sdk", "version": "0.3.159" },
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
                "image": {
                    "accepted": true,
                    "mimeTypes": CLAUDE_NATIVE_IMAGE_MIME_TYPES,
                    "maxBytes": CLAUDE_NATIVE_IMAGE_MAX_BYTES,
                },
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

/// `projectInstructionLoader(workspaceRoot)`.
pub type ProjectInstructionLoader = Rc<dyn Fn(&str) -> AgentResult<Option<Value>>>;
/// `logger.warn(message)`.
pub type Logger = Rc<dyn Fn(&str)>;
/// The host environment the SDK's history helpers read (`process.env`).
pub type HostEnvironment = Rc<dyn Fn(&str) -> Option<String>>;

/// `new ClaudeAgentSdkAdapter({ … })`.
#[derive(Clone)]
pub struct ClaudeAdapterOptions {
    pub readiness: Value,
    pub workspace_root: String,
    pub app_version: String,
    pub sdk_loader: Option<SdkLoader>,
    pub on_event: Rc<dyn Fn(Value)>,
    pub on_exit: Rc<dyn Fn(Value)>,
    pub on_session_persisted: Option<Rc<dyn Fn(Value)>>,
    pub project_instruction_loader: Option<ProjectInstructionLoader>,
    pub spawn_claude_code_process: Option<Rc<dyn SpawnClaudeCodeProcess>>,
    pub logger: Option<Logger>,
    pub host_environment: Option<HostEnvironment>,
}

impl ClaudeAdapterOptions {
    pub fn new(readiness: Value, workspace_root: &str) -> Self {
        Self {
            readiness,
            workspace_root: workspace_root.into(),
            app_version: "0.0.0".into(),
            sdk_loader: None,
            on_event: Rc::new(|_| {}),
            on_exit: Rc::new(|_| {}),
            on_session_persisted: None,
            project_instruction_loader: None,
            spawn_claude_code_process: None,
            logger: None,
            host_environment: None,
        }
    }
}

type ActiveState = Rc<RefCell<ClaudeEventState>>;

/// The adapter's state.
pub struct Inner {
    readiness: Value,
    workspace_root: String,
    app_version: String,
    sdk_loader: SdkLoader,
    on_event: Rc<dyn Fn(Value)>,
    on_exit: Rc<dyn Fn(Value)>,
    persistence_reporter: NativePersistenceReporter,
    project_instruction_loader: ProjectInstructionLoader,
    spawn: Rc<dyn SpawnClaudeCodeProcess>,
    logger: Option<Logger>,
    source_scope_id: String,
    history_root: PathBuf,
    sdk: RefCell<Option<Rc<dyn ClaudeSdk>>>,
    session_id: RefCell<Option<String>>,
    resuming: Cell<bool>,
    active_turn_id: RefCell<Option<String>>,
    active_query: RefCell<Option<Rc<dyn ClaudeQuery>>>,
    active_controller: RefCell<Option<Canceller>>,
    active_state: RefCell<Option<ActiveState>>,
    message_channel: RefCell<Option<ClaudeMessageChannel>>,
    query_configuration_key: RefCell<Option<String>>,
    query_consumer: RefCell<Option<SharedTask<()>>>,
    interrupt_requested: Cell<bool>,
    pending: Rc<ClaudePendingInteractions>,
    model_profiles: RefCell<HashMap<String, Value>>,
    disposed: Cell<bool>,
}

/// `ClaudeAgentSdkAdapter`.
#[derive(Clone)]
pub struct ClaudeAgentSdkAdapter(Rc<Inner>);

/// `idleInput(signal)`: a prompt that ends only when inspection aborts.
struct IdleInput(CancelSignal);

impl PromptSource for IdleInput {
    fn next(&self) -> LocalBoxFuture<'static, Option<Value>> {
        let signal = self.0.clone();
        Box::pin(async move {
            signal.cancelled().await;
            None
        })
    }
}

fn same_query(a: &Rc<dyn ClaudeQuery>, b: &Rc<dyn ClaudeQuery>) -> bool {
    std::ptr::addr_eq(Rc::as_ptr(a), Rc::as_ptr(b))
}

/// `projectInstructionIdentity(value)`.
fn project_instruction_identity(value: Option<&Value>) -> Option<String> {
    let value = value.filter(|v| v.is_object() || v.is_array())?;
    let mut hash = Sha256::new();
    hash.update(js::string_or_empty(value.get("source")).as_bytes());
    hash.update(b"\0");
    hash.update(js::string_or_empty(value.get("text")).as_bytes());
    Some(
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

/// `claudeCapabilitiesForRuntime(version)`.
fn claude_capabilities_for_runtime(version: Option<&Value>) -> Value {
    let agent_version = Some(bounded(version, 80)).filter(|v| !v.is_empty());
    let revision = format!(
        "{}:claude-code:{}",
        CLAUDE_CAPABILITIES["revision"].as_str().unwrap_or(""),
        agent_version.as_deref().unwrap_or("unknown")
    );
    let protocol = js::with(
        &CLAUDE_CAPABILITIES["protocol"],
        "agentVersion",
        agent_version,
    );
    Obj::from(&CLAUDE_CAPABILITIES)
        .set("revision", revision)
        .set("protocol", protocol)
        .build()
}

/// `formatClaudePrompt(prompt, references, workspaceRoot)`.
#[cfg(test)]
pub fn format_claude_prompt(prompt: &str, references: &[Value], workspace_root: &str) -> String {
    format_authorized_workspace_reference_prompt(prompt, references, Some(workspace_root))
}

fn text_field(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

impl ClaudeInteractionHost for Inner {
    fn disposed(&self) -> bool {
        self.disposed.get()
    }
    fn active_turn_id(&self) -> Option<String> {
        self.active_turn_id.borrow().clone()
    }
    fn session_id(&self) -> Option<String> {
        self.session_id.borrow().clone()
    }
    fn emit(&self, event: Value) {
        (self.on_event)(event);
    }
    fn pending(&self) -> Rc<ClaudePendingInteractions> {
        self.pending.clone()
    }
}

impl Inner {
    fn assert_usable(&self) -> AgentResult<()> {
        if self.disposed.get() {
            return Err(AgentError::new("Claude Code adapter is closed."));
        }
        Ok(())
    }

    fn assert_idle(&self) -> AgentResult<()> {
        self.assert_usable()?;
        if self.active_turn_id.borrow().is_some() {
            return Err(AgentError::new("Stop the active Claude Code turn first."));
        }
        Ok(())
    }

    fn clear_active(&self) {
        *self.active_turn_id.borrow_mut() = None;
        *self.active_state.borrow_mut() = None;
        self.interrupt_requested.set(false);
    }

    fn load_sdk(&self) -> AgentResult<Rc<dyn ClaudeSdk>> {
        if let Some(sdk) = self.sdk.borrow().clone() {
            return Ok(sdk);
        }
        let sdk = (self.sdk_loader)()
            .map_err(|_| AgentError::new("Claude Agent SDK could not be loaded."))?;
        *self.sdk.borrow_mut() = Some(sdk.clone());
        Ok(sdk)
    }

    fn is_active_query(&self, query: &Rc<dyn ClaudeQuery>) -> bool {
        self.active_query
            .borrow()
            .as_ref()
            .is_some_and(|active| same_query(active, query))
    }
}

/// `withTimeout(promise, timeoutMs, message)`.
async fn with_timeout<T>(
    future: impl std::future::Future<Output = AgentResult<T>>,
    timeout_ms: u64,
    message: &str,
) -> AgentResult<T> {
    tokio::time::timeout(Duration::from_millis(timeout_ms), future)
        .await
        .unwrap_or_else(|_| Err(AgentError::new(message)))
}

struct QuerySelection {
    model: Option<String>,
    effort: Option<String>,
    permission_mode: &'static str,
    resume: Option<String>,
    session_id: Option<String>,
    project_instructions: Option<Value>,
}

impl ClaudeAgentSdkAdapter {
    pub fn new(options: ClaudeAdapterOptions) -> Self {
        Self(Rc::new_cyclic(|weak: &Weak<Inner>| {
            // SDK history helpers use the parent process profile. Launch the
            // SDK query in that same profile.
            let host = options
                .host_environment
                .clone()
                .unwrap_or_else(|| Rc::new(|key: &str| std::env::var(key).ok()));
            let (source_scope_id, history_root) = claude_history_source(&*host);
            let verify = {
                let weak = weak.clone();
                let scope = source_scope_id.clone();
                Rc::new(move || {
                    let (weak, scope) = (weak.clone(), scope.clone());
                    Box::pin(async move {
                        let Some(inner) = weak.upgrade() else {
                            return Ok(None);
                        };
                        let Some(id) = inner.session_id.borrow().clone() else {
                            return Ok(None);
                        };
                        let sdk = inner.load_sdk()?;
                        let root = inner.workspace_root.clone();
                        drop(inner);
                        let info = sdk.get_session_info(&id, Some(&root)).await?;
                        let Some(inner) = weak.upgrade() else {
                            return Ok(None);
                        };
                        let same = info
                            .as_ref()
                            .and_then(|info| info.get("sessionId"))
                            .and_then(Value::as_str)
                            == Some(id.as_str())
                            && inner.session_id.borrow().as_deref() == Some(id.as_str());
                        Ok(
                            same.then(
                                || json!({ "providerSessionId": id, "sourceScopeId": scope }),
                            ),
                        )
                    }) as LocalBoxFuture<'static, AgentResult<Option<Value>>>
                })
            };
            let is_closed = {
                let weak = weak.clone();
                Rc::new(move || weak.upgrade().is_none_or(|inner| inner.disposed.get()))
            };
            let logger = options.logger.clone();
            let spawn_hook = options
                .spawn_claude_code_process
                .clone()
                .unwrap_or_else(|| {
                    let logger = logger.clone();
                    Rc::new(create_claude_spawn(ClaudeSpawnOptions {
                        on_stderr: Some(Rc::new(move |data: &str| {
                            let diagnostic = redact_secret_text(data);
                            let diagnostic = text::trim(&diagnostic);
                            let start = text::len16(diagnostic).saturating_sub(4_000);
                            let diagnostic = text::tail16(diagnostic, start);
                            if !diagnostic.is_empty()
                                && let Some(logger) = logger.as_ref()
                            {
                                logger(&format!("Claude Code runtime: {diagnostic}"));
                            }
                        })),
                        ..Default::default()
                    })) as Rc<dyn SpawnClaudeCodeProcess>
                });
            Inner {
                readiness: if options.readiness.is_object() {
                    options.readiness.clone()
                } else {
                    json!({})
                },
                workspace_root: paths::absolute(&options.workspace_root)
                    .to_string_lossy()
                    .into_owned(),
                app_version: options.app_version.clone(),
                sdk_loader: options
                    .sdk_loader
                    .clone()
                    .unwrap_or_else(default_sdk_loader),
                on_event: options.on_event.clone(),
                on_exit: options.on_exit.clone(),
                persistence_reporter: NativePersistenceReporter::new(
                    verify,
                    options
                        .on_session_persisted
                        .clone()
                        .unwrap_or_else(|| Rc::new(|_| {})),
                    is_closed,
                ),
                project_instruction_loader: options
                    .project_instruction_loader
                    .clone()
                    .unwrap_or_else(|| {
                        Rc::new(|root: &str| {
                            load_authorized_project_instructions(
                                root,
                                Some(CLAUDE_PROJECT_INSTRUCTION_NAMES),
                            )
                        })
                    }),
                spawn: spawn_hook,
                logger,
                source_scope_id,
                history_root,
                sdk: RefCell::default(),
                session_id: RefCell::default(),
                resuming: Cell::new(false),
                active_turn_id: RefCell::default(),
                active_query: RefCell::default(),
                active_controller: RefCell::default(),
                active_state: RefCell::default(),
                message_channel: RefCell::default(),
                query_configuration_key: RefCell::default(),
                query_consumer: RefCell::default(),
                interrupt_requested: Cell::new(false),
                pending: Rc::default(),
                model_profiles: RefCell::default(),
                disposed: Cell::new(false),
            }
        }))
    }

    /// `adapter.sessionId`.
    pub fn session_id(&self) -> Option<String> {
        self.0.session_id.borrow().clone()
    }
}

impl AgentRuntimeAdapter for ClaudeAgentSdkAdapter {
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
                | "resolveApproval"
                | "resolveQuestion"
                | "forkSession"
                | "referenceMentionDelivery"
                | "getSessionHistoryPort"
        )
    }
    fn bootstrap_session(&self, request: Value) -> AdapterFuture<'_, Value> {
        Box::pin(self.bootstrap_session_inner(request))
    }
    fn resolve_approval(&self, request: ApprovalResolution) -> AdapterFuture<'_, ()> {
        let request = request.to_value();
        let raw: AdapterFuture<'_, Value> = {
            let result = claude_resolve_approval(&*self.0, &request).map(|()| Value::Null);
            Box::pin(async move { result })
        };
        Box::pin(async move { raw.await.map(|_| ()) })
    }
    fn resolve_question(&self, request: QuestionResolution) -> AdapterFuture<'_, ()> {
        let request = request.to_value();
        let raw: AdapterFuture<'_, Value> = {
            let result = claude_resolve_question(&*self.0, &request).map(|()| Value::Null);
            Box::pin(async move { result })
        };
        Box::pin(async move { raw.await.map(|_| ()) })
    }
    fn fork_session(&self, request: Value) -> AdapterFuture<'_, Value> {
        Box::pin(self.fork_session_inner(request))
    }
    fn reference_mention_delivery(&self, _reference: &Value) -> Option<&'static str> {
        Some("path")
    }
    fn session_history_port(&self) -> Option<Rc<dyn SessionHistoryPort>> {
        Some(Rc::new(ClaudeHistoryPort(self.clone())))
    }
}

/// `adapter.getSessionHistoryPort()`.
struct ClaudeHistoryPort(ClaudeAgentSdkAdapter);

impl SessionHistoryPort for ClaudeHistoryPort {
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
        Box::pin(async move {
            self.0
                .discover_sessions(cursor.as_deref(), Some(&Value::from(limit)), Some(&signal))
                .await
        })
    }
    fn hydrate(&self, _signal: CancelSignal) -> AdapterFuture<'_, Value> {
        Box::pin(self.0.read_history_result())
    }
}
