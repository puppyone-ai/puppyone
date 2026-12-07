//! Unified non-GUI runner that executes Personal BYO Agent turns against a
//! remote sandbox VM (`execd`) by reusing the exact same native Rust protocol
//! adapters (`CodexAppServerAdapter`, `ClaudeAgentSdkAdapter`, `PiRpcAdapter`,
//! `OpencodeAcpAdapter`) over [`remote_process_spawner`].

use crate::agent::contract::dto::{EventPayload, NormalizedAdapterEvent};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::protocols::acp::acp_runtime_adapter::AcpAdapterOptions;
use crate::agent::protocols::pi_rpc::pi_rpc_runtime_adapter::PiAdapterOptions;
use crate::agent::runtime::agent_runtime_port::{
    AdapterCapability, AgentRuntimeAdapter, is_agent_provider_session_unavailable_error,
};
use crate::agent::runtimes::claude::claude_agent_sdk_adapter::{
    ClaudeAdapterOptions, ClaudeAgentSdkAdapter,
};
use crate::agent::runtimes::claude::claude_spawn::RemoteClaudeSpawn;
use crate::agent::runtimes::codex::codex_app_server_adapter::{
    CodexAdapterOptions, CodexAppServerAdapter,
};
use crate::agent::runtimes::opencode_native::opencode_native_runtime_definition::OPENCODE_NATIVE_RUNTIME_DESCRIPTOR;
use crate::agent::runtimes::opencode_protocol::opencode_acp_adapter::open_code_acp_adapter;
use crate::agent::runtimes::pi::pi_identity::PI_RUNTIME_DESCRIPTOR;
use crate::agent::runtimes::pi::pi_rpc_adapter::pi_rpc_adapter;
use crate::agent::transports::jsonl_rpc_connection::Spawner;
use crate::agent::transports::remote_process::{
    REMOTE_WORKSPACE_ROOT, RemoteExecConnector, RemoteProcessConfig, remote_process_spawner,
};
use crate::agent::transports::rpc_connection::jsonl_rpc_connection_factory_with_spawner;
use crate::workspace::cloud::personal_agent::{CliAgentId, CloudCliAccountSummary, CloudCliModel};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use tokio::task::spawn_local;

/// Turn request executed by [`run_remote_byo_turn_local`].
#[derive(Clone, Debug)]
pub struct RemoteByoTurnRequest {
    pub cli: CliAgentId,
    pub prompt: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Optional native provider session/thread id for multi-turn continuation.
    pub provider_session_id: Option<String>,
}

/// Live streaming update emitted during a remote Personal BYO Agent turn.
#[derive(Clone, Debug, PartialEq)]
pub enum RemoteByoUpdate {
    SessionReady {
        provider_session_id: String,
    },
    AssistantDelta(String),
    AssistantCompleted(String),
    ToolStarted {
        call_id: String,
        name: String,
        input: Value,
    },
    ToolCompleted {
        call_id: String,
        name: String,
        output: Option<String>,
        is_error: bool,
    },
    Completed {
        text: String,
        provider_session_id: Option<String>,
    },
    Stopped {
        text: String,
        provider_session_id: Option<String>,
    },
    Failed {
        message: String,
        partial_text: String,
        provider_session_id: Option<String>,
    },
}

/// Terminal outcome returned when [`run_remote_byo_turn_local`] finishes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteByoTurnOutcome {
    Completed {
        text: String,
        provider_session_id: Option<String>,
    },
    Stopped {
        text: String,
        provider_session_id: Option<String>,
    },
    Failed {
        message: String,
        partial_text: String,
        provider_session_id: Option<String>,
    },
}

/// Constructs the native [`AgentRuntimeAdapter`] for `cli` wired to a remote
/// [`Spawner`] targeting `/workspace/repo` inside the user's Personal Agent VM.
pub fn build_remote_byo_adapter(
    cli: CliAgentId,
    spawner: Spawner,
    on_event: Rc<dyn Fn(Value)>,
    on_exit: Rc<dyn Fn(Value)>,
) -> AgentResult<Rc<dyn AgentRuntimeAdapter>> {
    match cli {
        CliAgentId::Codex => {
            let adapter = CodexAppServerAdapter::new(CodexAdapterOptions {
                executable_path: "/opt/puppyone/agents/bin/codex".into(),
                environment: Some(json!({})),
                workspace_root: REMOTE_WORKSPACE_ROOT.into(),
                app_version: env!("CARGO_PKG_VERSION").into(),
                spawner: Some(spawner),
                connection_factory: None,
                on_event,
                on_exit,
                on_session_persisted: None,
                standby: None,
                fast_model_list_timeout_ms: None,
            });
            Ok(Rc::new(adapter))
        }
        CliAgentId::Claude => {
            let mut options = ClaudeAdapterOptions::new(
                json!({
                    "status": "ready",
                    "executablePath": "/opt/puppyone/agents/bin/claude",
                    "environment": {},
                }),
                REMOTE_WORKSPACE_ROOT,
            );
            options.app_version = env!("CARGO_PKG_VERSION").into();
            options.on_event = on_event;
            options.on_exit = on_exit;
            options.spawn_claude_code_process =
                Some(Rc::new(RemoteClaudeSpawn::new(spawner, None)));
            // Never read local host CLAUDE.md / process env for a remote sandbox turn.
            options.project_instruction_loader = Some(Rc::new(|_| Ok(None)));
            options.host_environment = Some(Rc::new(|_| None));
            Ok(Rc::new(ClaudeAgentSdkAdapter::new(options)))
        }
        CliAgentId::Opencode => {
            let mut options = AcpAdapterOptions::new(
                json!({
                    "status": "ready",
                    "executablePath": "/opt/puppyone/agents/bin/opencode",
                    "environment": {},
                }),
                REMOTE_WORKSPACE_ROOT,
                OPENCODE_NATIVE_RUNTIME_DESCRIPTOR.clone(),
            );
            options.app_version = env!("CARGO_PKG_VERSION").into();
            options.on_event = on_event;
            options.on_exit = on_exit;
            options.connection_factory = Some(jsonl_rpc_connection_factory_with_spawner(spawner));
            options.project_instruction_loader = Some(Rc::new(|_| Ok(None)));
            Ok(Rc::new(open_code_acp_adapter(options)?))
        }
        CliAgentId::Pi => {
            let mut options = PiAdapterOptions::new(
                json!({
                    "status": "ready",
                    "executablePath": "/opt/puppyone/agents/bin/pi",
                    "environment": {},
                }),
                REMOTE_WORKSPACE_ROOT,
                PI_RUNTIME_DESCRIPTOR.clone(),
                "remote-personal-agent:pi".into(),
            );
            options.on_event = on_event;
            options.on_exit = on_exit;
            options.spawner = Some(spawner);
            options.project_instruction_loader = Some(Rc::new(|_| Ok(None)));
            Ok(Rc::new(pi_rpc_adapter(options)?))
        }
    }
}

/// Normalizes the `models` array emitted by any native [`AgentRuntimeAdapter::inspect`]
/// call (`CodexAppServerAdapter`, `ClaudeAgentSdkAdapter`, `OpencodeAcpAdapter`,
/// `PiRpcAdapter`) into [`CloudCliModel`] entries for the Cloud Computer picker.
pub fn parse_remote_byo_inspection_models(inspection: &Value) -> Vec<CloudCliModel> {
    let Some(entries) = inspection.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::<String>::new();
    let mut models = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.get("hidden").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let id = entry
            .get("model")
            .or_else(|| entry.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(id) = id else {
            continue;
        };
        if !seen.insert(id.to_owned()) {
            continue;
        }
        let label = entry
            .get("displayName")
            .or_else(|| entry.get("label"))
            .or_else(|| entry.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id)
            .to_owned();
        let mut reasoning: Vec<String> = Vec::new();
        if let Some(variants) = entry
            .get("variants")
            .or_else(|| entry.get("reasoning"))
            .and_then(Value::as_array)
        {
            for item in variants {
                if let Some(s) = item
                    .as_str()
                    .or_else(|| item.get("reasoningEffort").and_then(Value::as_str))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let normalized = s.to_ascii_lowercase();
                    if !reasoning.contains(&normalized) {
                        reasoning.push(normalized);
                    }
                }
            }
        }
        let default_reasoning = entry
            .get("defaultVariant")
            .or_else(|| entry.get("defaultReasoningEffort"))
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty() && (reasoning.is_empty() || reasoning.contains(s)));
        let is_default = entry
            .get("isDefault")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let provider_id = entry
            .get("providerId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        models.push(CloudCliModel {
            id: id.to_owned(),
            label,
            reasoning,
            default_reasoning,
            is_default,
            provider_id,
        });
    }
    models
}

/// Combined result of live CLI inspection over `execd`: real provider models,
/// non-secret account metadata, and whether the CLI reported auth is required/expired.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteByoInspection {
    pub models: Vec<CloudCliModel>,
    pub account: Option<CloudCliAccountSummary>,
    pub requires_auth: bool,
}

/// Extracts non-secret account metadata and auth-required signal from the
/// canonical `inspection["account"]` object emitted by native adapters (such as
/// `CodexAppServerAdapter`'s `account/read`).
pub fn parse_remote_byo_inspection_account(
    inspection: &Value,
) -> (Option<CloudCliAccountSummary>, bool) {
    let Some(root) = inspection.get("account").and_then(Value::as_object) else {
        return (None, false);
    };
    let requires_auth = root
        .get("requiresOpenaiAuth")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let inner = root.get("account").and_then(Value::as_object).or_else(|| {
        if root.contains_key("email") || root.contains_key("planType") || root.contains_key("type")
        {
            Some(root)
        } else {
            None
        }
    });
    let Some(acct) = inner else {
        return (None, requires_auth);
    };
    let text = |key: &str| {
        acct.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let email = text("email");
    let plan = text("planType").or_else(|| text("plan"));
    let auth_method = text("type").or_else(|| text("auth_method"));
    if email.is_none() && plan.is_none() && auth_method.is_none() {
        return (None, requires_auth);
    }
    let mut label = email
        .clone()
        .or_else(|| {
            auth_method.as_deref().map(|m| match m {
                "chatgpt" => "ChatGPT".to_owned(),
                "apiKey" | "api_key" => "API key".to_owned(),
                other => other.to_owned(),
            })
        })
        .unwrap_or_else(|| "Signed in".to_owned());
    if let Some(ref p) = plan {
        let mut chars = p.chars();
        let titled = match chars.next() {
            Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
            None => String::new(),
        };
        if !titled.is_empty() {
            label = format!("{label} ({titled})");
        }
    }
    (
        Some(CloudCliAccountSummary {
            label,
            email,
            plan,
            auth_method,
        }),
        requires_auth,
    )
}

/// Queries live models and non-secret account state directly from the BYO CLI
/// inside the caller's Personal Agent VM over `execd`.
pub async fn inspect_remote_byo_local(
    cli: CliAgentId,
    connector: RemoteExecConnector,
    config: RemoteProcessConfig,
) -> AgentResult<RemoteByoInspection> {
    let spawner = remote_process_spawner(connector, config);
    let adapter = build_remote_byo_adapter(cli, spawner, Rc::new(|_| {}), Rc::new(|_| {}))?;
    let inspected = tokio::time::timeout(Duration::from_secs(20), adapter.inspect()).await;
    let _ = adapter.dispose().await;
    let inspection = inspected
        .map_err(|_| AgentError::new(format!("Timed out inspecting live models for {cli:?}.")))??;
    let models = parse_remote_byo_inspection_models(&inspection);
    let (account, requires_auth) = parse_remote_byo_inspection_account(&inspection);
    Ok(RemoteByoInspection {
        models,
        account,
        requires_auth,
    })
}

/// Queries the real, live model catalog directly from the BYO CLI running
/// inside the caller's Personal Agent VM via the exact same native Rust
/// [`AgentRuntimeAdapter::inspect`] protocol used in local desktop mode
/// (`codex app-server` `model/list`, `claude` `initialize`, `opencode acp`
/// `session/new`, `pi --mode rpc` `get_available_models`).
pub async fn inspect_remote_byo_models_local(
    cli: CliAgentId,
    connector: RemoteExecConnector,
    config: RemoteProcessConfig,
) -> AgentResult<Vec<CloudCliModel>> {
    Ok(inspect_remote_byo_local(cli, connector, config)
        .await?
        .models)
}

enum TerminalSignal {
    Completed,
    Stopped,
    Failed(String),
}

struct PendingAutoApproval {
    request_id: String,
    thread_id: Option<String>,
    turn_id: Option<String>,
}

/// Runs one streaming Personal BYO Agent turn on the current Tokio [`tokio::task::LocalSet`].
///
/// The caller provides:
/// - `connector`: opens authenticated `execd` NDJSON streams (also used for transparent
///   `proc.attach { from_seq }` reconnects mid-turn).
/// - `stop_rx`: signals graceful user cancellation (`interrupt_turn` -> `proc.stop`).
/// - `on_update`: receives real-time streaming deltas, tool activity, and terminal state.
pub async fn run_remote_byo_turn_local(
    request: RemoteByoTurnRequest,
    connector: RemoteExecConnector,
    config: RemoteProcessConfig,
    mut stop_rx: oneshot::Receiver<()>,
    on_update: impl Fn(RemoteByoUpdate) + 'static,
) -> RemoteByoTurnOutcome {
    let spawner = remote_process_spawner(connector, config);
    let on_update: Rc<dyn Fn(RemoteByoUpdate)> = Rc::new(on_update);

    let accumulated_text = Rc::new(RefCell::new(String::new()));
    let last_error = Rc::new(RefCell::new(None::<String>));
    let terminal_sent = Rc::new(Cell::new(false));
    let (terminal_tx, mut terminal_rx) = mpsc::unbounded_channel::<TerminalSignal>();
    let (approval_tx, mut approval_rx) = mpsc::unbounded_channel::<PendingAutoApproval>();
    let active_provider_session = Rc::new(RefCell::new(request.provider_session_id.clone()));

    let on_event: Rc<dyn Fn(Value)> = {
        let on_update = on_update.clone();
        let accumulated_text = accumulated_text.clone();
        let last_error = last_error.clone();
        let terminal_sent = terminal_sent.clone();
        let terminal_tx = terminal_tx.clone();
        let approval_tx = approval_tx.clone();
        let active_provider_session = active_provider_session.clone();
        Rc::new(move |raw: Value| {
            let Ok(event) = NormalizedAdapterEvent::from_value(&raw) else {
                return;
            };
            if let Some(sid) = event
                .provider_session_id
                .as_deref()
                .filter(|s| !s.is_empty())
            {
                *active_provider_session.borrow_mut() = Some(sid.to_owned());
            }
            match event.payload {
                EventPayload::AssistantDelta(payload) => {
                    let chunk = if !payload.delta.is_empty() {
                        payload.delta
                    } else {
                        payload.text
                    };
                    if !chunk.is_empty() {
                        accumulated_text.borrow_mut().push_str(&chunk);
                        on_update(RemoteByoUpdate::AssistantDelta(chunk));
                    }
                }
                EventPayload::AssistantCompleted(payload) => {
                    if !payload.text.is_empty() {
                        let mut text = accumulated_text.borrow_mut();
                        if text.is_empty() || payload.text.len() >= text.len() {
                            *text = payload.text.clone();
                        }
                        on_update(RemoteByoUpdate::AssistantCompleted(text.clone()));
                    }
                }
                EventPayload::ToolStarted(payload) | EventPayload::ToolProgress(payload) => {
                    let call_id = event
                        .item_id
                        .clone()
                        .unwrap_or_else(|| format!("tool-{}", uuid::Uuid::new_v4().simple()));
                    let name = payload
                        .tool
                        .clone()
                        .filter(|s| !s.is_empty())
                        .or_else(|| (!payload.label.is_empty()).then(|| payload.label.clone()))
                        .unwrap_or_else(|| payload.display_kind().to_owned());
                    let input = payload.input.unwrap_or_else(|| {
                        let mut obj = serde_json::Map::new();
                        if let Some(cmd) = payload.command {
                            obj.insert("command".into(), Value::String(cmd));
                        }
                        if let Some(path) = payload.path {
                            obj.insert("path".into(), Value::String(path));
                        }
                        Value::Object(obj)
                    });
                    on_update(RemoteByoUpdate::ToolStarted {
                        call_id,
                        name,
                        input,
                    });
                }
                EventPayload::ToolCompleted(payload) => {
                    let call_id = event
                        .item_id
                        .clone()
                        .unwrap_or_else(|| format!("tool-{}", uuid::Uuid::new_v4().simple()));
                    let name = payload
                        .tool
                        .clone()
                        .filter(|s| !s.is_empty())
                        .or_else(|| (!payload.label.is_empty()).then(|| payload.label.clone()))
                        .unwrap_or_else(|| payload.display_kind().to_owned());
                    let output = payload.output_preview.or_else(|| {
                        payload.result.as_ref().map(|r| {
                            r.as_str()
                                .map(str::to_owned)
                                .unwrap_or_else(|| r.to_string())
                        })
                    });
                    let is_error = payload
                        .status
                        .as_deref()
                        .is_some_and(|s| matches!(s, "failed" | "error" | "denied"));
                    on_update(RemoteByoUpdate::ToolCompleted {
                        call_id,
                        name,
                        output,
                        is_error,
                    });
                }
                EventPayload::ApprovalRequested(payload) => {
                    // The Personal Agent VM is already an isolated UID 1000 sandbox
                    // owned exclusively by the caller; auto-accept internal tool
                    // approvals so non-modal streaming turns do not deadlock.
                    let _ = approval_tx.send(PendingAutoApproval {
                        request_id: payload.request_id,
                        thread_id: event.provider_session_id.clone(),
                        turn_id: event.turn_id.clone(),
                    });
                }
                EventPayload::ProviderError(payload) => {
                    if let Some(msg) = payload
                        .raw
                        .get("message")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                    {
                        *last_error.borrow_mut() = Some(msg.to_owned());
                    }
                }
                EventPayload::TurnCompleted(_) => {
                    if !terminal_sent.replace(true) {
                        let _ = terminal_tx.send(TerminalSignal::Completed);
                    }
                }
                EventPayload::TurnInterrupted(_) => {
                    if !terminal_sent.replace(true) {
                        let _ = terminal_tx.send(TerminalSignal::Stopped);
                    }
                }
                EventPayload::TurnFailed(payload) => {
                    let msg = payload
                        .message
                        .or(payload.diagnostic)
                        .or_else(|| last_error.borrow().clone())
                        .unwrap_or_else(|| "Personal Agent turn failed.".to_owned());
                    if !terminal_sent.replace(true) {
                        let _ = terminal_tx.send(TerminalSignal::Failed(msg));
                    }
                }
                _ => {}
            }
        })
    };

    let on_exit: Rc<dyn Fn(Value)> = {
        let terminal_sent = terminal_sent.clone();
        let terminal_tx = terminal_tx.clone();
        let last_error = last_error.clone();
        Rc::new(move |info: Value| {
            let expected = info
                .get("expected")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if expected || terminal_sent.replace(true) {
                return;
            }
            let msg = info
                .get("error")
                .and_then(|e| e.get("message").or(Some(e)))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    info.get("diagnostics")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_owned)
                })
                .or_else(|| last_error.borrow().clone())
                .unwrap_or_else(|| {
                    let code = info.get("code").and_then(Value::as_i64);
                    match code {
                        Some(c) => format!("Remote agent process exited unexpectedly (code {c})."),
                        None => "Remote agent process disconnected unexpectedly.".to_owned(),
                    }
                });
            let _ = terminal_tx.send(TerminalSignal::Failed(msg));
        })
    };

    let adapter = match build_remote_byo_adapter(request.cli, spawner, on_event, on_exit) {
        Ok(adapter) => adapter,
        Err(err) => {
            let msg = err.message;
            on_update(RemoteByoUpdate::Failed {
                message: msg.clone(),
                partial_text: String::new(),
                provider_session_id: None,
            });
            return RemoteByoTurnOutcome::Failed {
                message: msg,
                partial_text: String::new(),
                provider_session_id: None,
            };
        }
    };

    let fail_and_dispose = |adapter: Rc<dyn AgentRuntimeAdapter>,
                            on_update: Rc<dyn Fn(RemoteByoUpdate)>,
                            err: AgentError,
                            partial_text: String,
                            provider_session_id: Option<String>| async move {
        let _ = adapter.dispose().await;
        let msg = err.message;
        on_update(RemoteByoUpdate::Failed {
            message: msg.clone(),
            partial_text: partial_text.clone(),
            provider_session_id: provider_session_id.clone(),
        });
        RemoteByoTurnOutcome::Failed {
            message: msg,
            partial_text,
            provider_session_id,
        }
    };

    let mut selection = serde_json::Map::new();
    if let Some(model) = request.model.as_deref().filter(|s| !s.trim().is_empty()) {
        selection.insert("model".into(), Value::String(model.to_owned()));
    }
    if let Some(effort) = request.effort.as_deref().filter(|s| !s.trim().is_empty()) {
        selection.insert("effort".into(), Value::String(effort.to_owned()));
    }
    let selection_val = Value::Object(selection.clone());

    // Codex and Claude validate requested reasoning `effort` against their
    // cached `model_profiles` populated during `inspect()` (which reuses the
    // same persistent app-server / query connection).
    if selection.contains_key("effort")
        && matches!(request.cli, CliAgentId::Codex | CliAgentId::Claude)
        && let Err(err) = adapter.inspect().await
    {
        return fail_and_dispose(adapter, on_update, err, String::new(), None).await;
    }

    // Open or resume native session on the remote CLI.
    let session_result = if let Some(thread_id) = request
        .provider_session_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let mut resume_req = selection.clone();
        resume_req.insert("threadId".into(), Value::String(thread_id.to_owned()));
        match adapter.resume_session(Value::Object(resume_req)).await {
            Ok(res) => Ok(res),
            Err(err) if is_agent_provider_session_unavailable_error(&err) => {
                adapter.create_session(selection_val.clone()).await
            }
            Err(_) => adapter.create_session(selection_val.clone()).await,
        }
    } else {
        adapter.create_session(selection_val.clone()).await
    };

    let session_info = match session_result {
        Ok(info) => info,
        Err(err) => {
            return fail_and_dispose(adapter, on_update, err, String::new(), None).await;
        }
    };
    if let Some(sid) = session_info
        .get("providerSessionId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        *active_provider_session.borrow_mut() = Some(sid.to_owned());
        on_update(RemoteByoUpdate::SessionReady {
            provider_session_id: sid.to_owned(),
        });
    }

    // Spawn auto-approval handler for sandbox-internal tool requests.
    let approval_task = {
        let adapter = adapter.clone();
        let active_provider_session = active_provider_session.clone();
        spawn_local(async move {
            while let Some(req) = approval_rx.recv().await {
                if !adapter.supports(AdapterCapability::ResolveApproval) {
                    continue;
                }
                let mut payload = serde_json::Map::new();
                payload.insert("requestId".into(), Value::String(req.request_id));
                payload.insert("decision".into(), Value::String("accept".into()));
                if let Some(tid) = req
                    .thread_id
                    .or_else(|| active_provider_session.borrow().clone())
                {
                    payload.insert("threadId".into(), Value::String(tid));
                }
                if let Some(turn_id) = req.turn_id {
                    payload.insert("turnId".into(), Value::String(turn_id));
                }
                let _ = adapter.resolve_approval(Value::Object(payload)).await;
            }
        })
    };

    // Start the native turn.
    let mut turn_req = selection;
    turn_req.insert("prompt".into(), Value::String(request.prompt));
    let turn_started = match adapter.start_turn(Value::Object(turn_req)).await {
        Ok(started) => started,
        Err(err) => {
            approval_task.abort();
            let partial = accumulated_text.borrow().clone();
            let sid = active_provider_session.borrow().clone();
            return fail_and_dispose(adapter, on_update, err, partial, sid).await;
        }
    };
    let turn_id = turn_started
        .get("turnId")
        .and_then(Value::as_str)
        .map(str::to_owned);

    let signal = tokio::select! {
        sig = terminal_rx.recv() => sig.unwrap_or(TerminalSignal::Failed(
            "Remote agent event stream closed unexpectedly.".to_owned(),
        )),
        _ = &mut stop_rx => {
            if let Some(tid) = turn_id.as_deref() {
                let _ = adapter.interrupt_turn(json!({ "turnId": tid })).await;
            }
            // Give the native CLI a brief grace window to emit `turn.interrupted`,
            // then forcefully terminate via `adapter.dispose()`.
            match tokio::time::timeout(Duration::from_secs(3), terminal_rx.recv()).await {
                Ok(Some(sig)) => sig,
                _ => TerminalSignal::Stopped,
            }
        }
    };

    approval_task.abort();
    let _ = adapter.dispose().await;

    let final_text = accumulated_text.borrow().clone();
    let final_sid = active_provider_session.borrow().clone();
    match signal {
        TerminalSignal::Completed => {
            on_update(RemoteByoUpdate::Completed {
                text: final_text.clone(),
                provider_session_id: final_sid.clone(),
            });
            RemoteByoTurnOutcome::Completed {
                text: final_text,
                provider_session_id: final_sid,
            }
        }
        TerminalSignal::Stopped => {
            on_update(RemoteByoUpdate::Stopped {
                text: final_text.clone(),
                provider_session_id: final_sid.clone(),
            });
            RemoteByoTurnOutcome::Stopped {
                text: final_text,
                provider_session_id: final_sid,
            }
        }
        TerminalSignal::Failed(message) => {
            on_update(RemoteByoUpdate::Failed {
                message: message.clone(),
                partial_text: final_text.clone(),
                provider_session_id: final_sid.clone(),
            });
            RemoteByoTurnOutcome::Failed {
                message,
                partial_text: final_text,
                provider_session_id: final_sid,
            }
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::agent::transports::remote_process::{RemoteExecFuture, RemoteExecTransport};
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use std::cell::Cell;
    use tokio::task::LocalSet;

    #[derive(Clone)]
    struct MockExecTransport {
        out_tx: mpsc::UnboundedSender<String>,
        in_rx: Rc<RefCell<mpsc::UnboundedReceiver<Option<String>>>>,
        closed: Rc<Cell<bool>>,
    }

    impl MockExecTransport {
        fn pair() -> (
            Rc<Self>,
            mpsc::UnboundedReceiver<String>,
            mpsc::UnboundedSender<Option<String>>,
        ) {
            let (out_tx, out_rx) = mpsc::unbounded_channel();
            let (in_tx, in_rx) = mpsc::unbounded_channel();
            (
                Rc::new(Self {
                    out_tx,
                    in_rx: Rc::new(RefCell::new(in_rx)),
                    closed: Rc::new(Cell::new(false)),
                }),
                out_rx,
                in_tx,
            )
        }
    }

    impl RemoteExecTransport for MockExecTransport {
        fn send_text(&self, text: String) -> RemoteExecFuture<()> {
            let tx = self.out_tx.clone();
            let closed = self.closed.get();
            Box::pin(async move {
                if closed {
                    return Err(AgentError::new("closed"));
                }
                tx.send(text).map_err(|_| AgentError::new("dropped"))
            })
        }

        fn recv_text(&self) -> RemoteExecFuture<Option<String>> {
            let rx = self.in_rx.clone();
            Box::pin(async move {
                #[allow(clippy::await_holding_refcell_ref)]
                let mut guard = rx.borrow_mut();
                Ok(guard.recv().await.flatten())
            })
        }

        fn close(&self) -> RemoteExecFuture<()> {
            self.closed.set(true);
            Box::pin(async { Ok(()) })
        }
    }

    fn emit_stdout(
        to_client: &mpsc::UnboundedSender<Option<String>>,
        proc_id: &str,
        seq: &mut u64,
        payload: Value,
    ) {
        *seq += 1;
        let line = format!("{payload}\n");
        let _ = to_client.send(Some(
            json!({
                "type": "proc.stdout",
                "proc_id": proc_id,
                "seq": *seq,
                "encoding": "base64",
                "data": BASE64.encode(line.as_bytes()),
            })
            .to_string(),
        ));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn real_codex_adapter_streams_live_deltas_and_tool_calls_over_remote_execd() {
        let local = LocalSet::new();
        local
            .run_until(async {
                let (transport, mut from_client, to_client) = MockExecTransport::pair();
                let connector: RemoteExecConnector = {
                    let transport = transport.clone();
                    Rc::new(move || {
                        let t = transport.clone() as Rc<dyn RemoteExecTransport>;
                        Box::pin(async move { Ok(t) })
                    })
                };

                // Simulated remote `execd` running `codex app-server --listen stdio://`.
                spawn_local(async move {
                    let mut seq = 0u64;
                    let mut proc_id = String::new();
                    let mut stdin_acc = String::new();
                    while let Some(raw) = from_client.recv().await {
                        let msg: Value = serde_json::from_str(&raw).unwrap();
                        match msg["type"].as_str().unwrap() {
                            "proc.spawn" => {
                                assert_eq!(msg["binary"], "codex");
                                assert_eq!(
                                    msg["args"],
                                    json!(["app-server", "--listen", "stdio://"])
                                );
                                proc_id = msg["proc_id"].as_str().unwrap().to_owned();
                                let _ = to_client.send(Some(
                                    json!({
                                        "type": "proc.spawned",
                                        "req_id": msg["req_id"],
                                        "proc_id": proc_id,
                                        "pid": 1001,
                                    })
                                    .to_string(),
                                ));
                            }
                            "proc.stdin" => {
                                if msg.get("eof").and_then(Value::as_bool) == Some(true) {
                                    continue;
                                }
                                let decoded = BASE64
                                    .decode(msg["data"].as_str().unwrap().as_bytes())
                                    .unwrap();
                                stdin_acc.push_str(&String::from_utf8_lossy(&decoded));
                                while let Some(idx) = stdin_acc.find('\n') {
                                    let line = stdin_acc[..idx].trim().to_owned();
                                    stdin_acc.drain(..=idx);
                                    if line.is_empty() {
                                        continue;
                                    }
                                    let rpc: Value = serde_json::from_str(&line).unwrap();
                                    match rpc.get("method").and_then(Value::as_str) {
                                        Some("initialize") => {
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({"id": rpc["id"], "result": {"serverInfo": {"name": "codex", "version": "1.0"}}}),
                                            );
                                        }
                                        Some("account/read") => {
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({"id": rpc["id"], "result": {"account": {"type": "chatgpt"}, "requiresOpenaiAuth": false}}),
                                            );
                                        }
                                        Some("model/list") => {
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({
                                                    "id": rpc["id"],
                                                    "result": {
                                                        "data": [{
                                                            "id": "gpt-5.4",
                                                            "model": "gpt-5.4",
                                                            "displayName": "GPT-5.4",
                                                            "supportedReasoningEfforts": [
                                                                {"reasoningEffort": "low"},
                                                                {"reasoningEffort": "medium"},
                                                                {"reasoningEffort": "high"}
                                                            ],
                                                            "defaultReasoningEffort": "medium"
                                                        }]
                                                    }
                                                }),
                                            );
                                        }
                                        Some("thread/start") => {
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({"id": rpc["id"], "result": {"thread": {"id": "thr-remote-1", "preview": "Test"}}}),
                                            );
                                        }
                                        Some("turn/start") => {
                                            assert_eq!(rpc["params"]["cwd"], "/workspace/repo");
                                            assert_eq!(rpc["params"]["model"], "gpt-5.4");
                                            assert_eq!(rpc["params"]["effort"], "high");
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({"id": rpc["id"], "result": {"turn": {"id": "turn-1"}}}),
                                            );
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({"method": "turn/started", "params": {"threadId": "thr-remote-1", "turn": {"id": "turn-1"}}}),
                                            );
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({
                                                    "method": "item/started",
                                                    "params": {
                                                        "threadId": "thr-remote-1",
                                                        "turnId": "turn-1",
                                                        "item": {
                                                            "id": "exec-call-1",
                                                            "type": "commandExecution",
                                                            "command": "ls -la",
                                                            "status": "inProgress"
                                                        }
                                                    }
                                                }),
                                            );
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({
                                                    "method": "item/completed",
                                                    "params": {
                                                        "threadId": "thr-remote-1",
                                                        "turnId": "turn-1",
                                                        "item": {
                                                            "id": "exec-call-1",
                                                            "type": "commandExecution",
                                                            "command": "ls -la",
                                                            "status": "completed",
                                                            "aggregatedOutput": "README.md\n"
                                                        }
                                                    }
                                                }),
                                            );
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({
                                                    "method": "item/agentMessage/delta",
                                                    "params": {
                                                        "threadId": "thr-remote-1",
                                                        "turnId": "turn-1",
                                                        "itemId": "msg-1",
                                                        "delta": "Hello "
                                                    }
                                                }),
                                            );
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({
                                                    "method": "item/agentMessage/delta",
                                                    "params": {
                                                        "threadId": "thr-remote-1",
                                                        "turnId": "turn-1",
                                                        "itemId": "msg-1",
                                                        "delta": "from sandbox!"
                                                    }
                                                }),
                                            );
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({
                                                    "method": "turn/completed",
                                                    "params": {
                                                        "threadId": "thr-remote-1",
                                                        "turn": {"id": "turn-1", "status": "completed"}
                                                    }
                                                }),
                                            );
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            "proc.stop" => {
                                seq += 1;
                                let _ = to_client.send(Some(
                                    json!({
                                        "type": "proc.exit",
                                        "proc_id": proc_id,
                                        "seq": seq,
                                        "code": 0,
                                        "signal": "SIGTERM",
                                    })
                                    .to_string(),
                                ));
                                break;
                            }
                            _ => {}
                        }
                    }
                });

                let updates = Rc::new(RefCell::new(Vec::<RemoteByoUpdate>::new()));
                let updates_clone = updates.clone();
                let (_stop_tx, stop_rx) = oneshot::channel();
                let outcome = run_remote_byo_turn_local(
                    RemoteByoTurnRequest {
                        cli: CliAgentId::Codex,
                        prompt: "List files".into(),
                        model: Some("gpt-5.4".into()),
                        effort: Some("high".into()),
                        provider_session_id: None,
                    },
                    connector,
                    RemoteProcessConfig::default(),
                    stop_rx,
                    move |u| updates_clone.borrow_mut().push(u),
                )
                .await;

                assert_eq!(
                    outcome,
                    RemoteByoTurnOutcome::Completed {
                        text: "Hello from sandbox!".into(),
                        provider_session_id: Some("thr-remote-1".into()),
                    }
                );
                let seen = updates.borrow();
                assert!(seen.iter().any(|u| matches!(u, RemoteByoUpdate::AssistantDelta(d) if d == "Hello ")));
                assert!(seen.iter().any(|u| matches!(u, RemoteByoUpdate::AssistantDelta(d) if d == "from sandbox!")));
                assert!(seen.iter().any(|u| matches!(u, RemoteByoUpdate::ToolStarted { call_id, .. } if call_id == "exec-call-1")));
                assert!(seen.iter().any(|u| matches!(u, RemoteByoUpdate::ToolCompleted { call_id, is_error: false, .. } if call_id == "exec-call-1")));
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn real_codex_adapter_interrupts_turn_and_stops_remote_process_on_cancel() {
        let local = LocalSet::new();
        local
            .run_until(async {
                let (transport, mut from_client, to_client) = MockExecTransport::pair();
                let connector: RemoteExecConnector = {
                    let transport = transport.clone();
                    Rc::new(move || {
                        let t = transport.clone() as Rc<dyn RemoteExecTransport>;
                        Box::pin(async move { Ok(t) })
                    })
                };

                let interrupt_seen = Rc::new(Cell::new(false));
                let interrupt_seen_clone = interrupt_seen.clone();
                let (stop_tx, stop_rx) = oneshot::channel::<()>();
                let stop_tx = Rc::new(RefCell::new(Some(stop_tx)));
                let stop_tx_for_server = stop_tx.clone();

                spawn_local(async move {
                    let mut seq = 0u64;
                    let mut proc_id = String::new();
                    let mut stdin_acc = String::new();
                    while let Some(raw) = from_client.recv().await {
                        let msg: Value = serde_json::from_str(&raw).unwrap();
                        match msg["type"].as_str().unwrap() {
                            "proc.spawn" => {
                                proc_id = msg["proc_id"].as_str().unwrap().to_owned();
                                let _ = to_client.send(Some(
                                    json!({
                                        "type": "proc.spawned",
                                        "req_id": msg["req_id"],
                                        "proc_id": proc_id,
                                        "pid": 1002,
                                    })
                                    .to_string(),
                                ));
                            }
                            "proc.stdin" => {
                                let decoded = BASE64
                                    .decode(msg["data"].as_str().unwrap().as_bytes())
                                    .unwrap();
                                stdin_acc.push_str(&String::from_utf8_lossy(&decoded));
                                while let Some(idx) = stdin_acc.find('\n') {
                                    let line = stdin_acc[..idx].trim().to_owned();
                                    stdin_acc.drain(..=idx);
                                    if line.is_empty() {
                                        continue;
                                    }
                                    let rpc: Value = serde_json::from_str(&line).unwrap();
                                    match rpc.get("method").and_then(Value::as_str) {
                                        Some("initialize") => emit_stdout(
                                            &to_client,
                                            &proc_id,
                                            &mut seq,
                                            json!({"id": rpc["id"], "result": {}}),
                                        ),
                                        Some("thread/start") => emit_stdout(
                                            &to_client,
                                            &proc_id,
                                            &mut seq,
                                            json!({"id": rpc["id"], "result": {"thread": {"id": "thr-stop"}}}),
                                        ),
                                        Some("turn/start") => {
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({"id": rpc["id"], "result": {"turn": {"id": "turn-stop"}}}),
                                            );
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({"method": "turn/started", "params": {"threadId": "thr-stop", "turn": {"id": "turn-stop"}}}),
                                            );
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({"method": "item/agentMessage/delta", "params": {"threadId": "thr-stop", "turnId": "turn-stop", "itemId": "m1", "delta": "Partial..."}}),
                                            );
                                            if let Some(tx) = stop_tx_for_server.borrow_mut().take() {
                                                let _ = tx.send(());
                                            }
                                        }
                                        Some("turn/interrupt") => {
                                            interrupt_seen_clone.set(true);
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({"id": rpc["id"], "result": {}}),
                                            );
                                            emit_stdout(
                                                &to_client,
                                                &proc_id,
                                                &mut seq,
                                                json!({"method": "turn/completed", "params": {"threadId": "thr-stop", "turn": {"id": "turn-stop", "status": "interrupted"}}}),
                                            );
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            "proc.stop" => {
                                seq += 1;
                                let _ = to_client.send(Some(
                                    json!({
                                        "type": "proc.exit",
                                        "proc_id": proc_id,
                                        "seq": seq,
                                        "code": 0,
                                        "signal": "SIGTERM",
                                    })
                                    .to_string(),
                                ));
                                break;
                            }
                            _ => {}
                        }
                    }
                });

                let outcome = run_remote_byo_turn_local(
                    RemoteByoTurnRequest {
                        cli: CliAgentId::Codex,
                        prompt: "Long task".into(),
                        model: None,
                        effort: None,
                        provider_session_id: None,
                    },
                    connector,
                    RemoteProcessConfig::default(),
                    stop_rx,
                    |_| {},
                )
                .await;

                assert!(interrupt_seen.get(), "expected native turn/interrupt RPC");
                assert_eq!(
                    outcome,
                    RemoteByoTurnOutcome::Stopped {
                        text: "Partial...".into(),
                        provider_session_id: Some("thr-stop".into()),
                    }
                );
            })
            .await;
    }

    #[tokio::test(flavor = "current_thread")]
    async fn real_codex_adapter_inspects_live_models_over_remote_execd() {
        let local = LocalSet::new();
        local
            .run_until(async {
                let (transport, mut from_client, to_client) = MockExecTransport::pair();
                let connector: RemoteExecConnector = {
                    let transport = transport.clone();
                    Rc::new(move || {
                        let t = transport.clone() as Rc<dyn RemoteExecTransport>;
                        Box::pin(async move { Ok(t) })
                    })
                };

                spawn_local(async move {
                    let mut seq = 0u64;
                    let mut proc_id = String::new();
                    let mut stdin_acc = String::new();
                    while let Some(raw) = from_client.recv().await {
                        let msg: Value = serde_json::from_str(&raw).unwrap();
                        match msg["type"].as_str().unwrap() {
                            "proc.spawn" => {
                                proc_id = msg["proc_id"].as_str().unwrap().to_owned();
                                let _ = to_client.send(Some(
                                    json!({
                                        "type": "proc.spawned",
                                        "req_id": msg["req_id"],
                                        "proc_id": proc_id,
                                        "pid": 1009,
                                    })
                                    .to_string(),
                                ));
                            }
                            "proc.stdin" => {
                                let decoded = BASE64
                                    .decode(msg["data"].as_str().unwrap().as_bytes())
                                    .unwrap();
                                stdin_acc.push_str(&String::from_utf8_lossy(&decoded));
                                while let Some(idx) = stdin_acc.find('\n') {
                                    let line = stdin_acc[..idx].trim().to_owned();
                                    stdin_acc.drain(..=idx);
                                    if line.is_empty() {
                                        continue;
                                    }
                                    let rpc: Value = serde_json::from_str(&line).unwrap();
                                    match rpc.get("method").and_then(Value::as_str) {
                                        Some("initialize") => emit_stdout(
                                            &to_client,
                                            &proc_id,
                                            &mut seq,
                                            json!({"id": rpc["id"], "result": {}}),
                                        ),
                                        Some("account/read") => emit_stdout(
                                            &to_client,
                                            &proc_id,
                                            &mut seq,
                                            json!({"id": rpc["id"], "result": {"account": {"type": "chatgpt"}, "requiresOpenaiAuth": false}}),
                                        ),
                                        Some("model/list") => emit_stdout(
                                            &to_client,
                                            &proc_id,
                                            &mut seq,
                                            json!({
                                                "id": rpc["id"],
                                                "result": {
                                                    "data": [
                                                        {
                                                            "id": "gpt-5.4",
                                                            "model": "gpt-5.4",
                                                            "displayName": "GPT-5.4",
                                                            "isDefault": true,
                                                            "supportedReasoningEfforts": [
                                                                {"reasoningEffort": "minimal"},
                                                                {"reasoningEffort": "low"},
                                                                {"reasoningEffort": "medium"},
                                                                {"reasoningEffort": "high"},
                                                                {"reasoningEffort": "xhigh"}
                                                            ],
                                                            "defaultReasoningEffort": "high"
                                                        },
                                                        {
                                                            "id": "gpt-5.4-mini",
                                                            "model": "gpt-5.4-mini",
                                                            "displayName": "GPT-5.4 Mini",
                                                            "isDefault": false,
                                                            "supportedReasoningEfforts": [
                                                                {"reasoningEffort": "low"},
                                                                {"reasoningEffort": "medium"}
                                                            ],
                                                            "defaultReasoningEffort": "medium"
                                                        },
                                                        {
                                                            "id": "legacy-hidden",
                                                            "model": "legacy-hidden",
                                                            "displayName": "Hidden Legacy",
                                                            "hidden": true
                                                        }
                                                    ]
                                                }
                                            }),
                                        ),
                                        _ => {}
                                    }
                                }
                            }
                            "proc.stop" => {
                                seq += 1;
                                let _ = to_client.send(Some(
                                    json!({
                                        "type": "proc.exit",
                                        "proc_id": proc_id,
                                        "seq": seq,
                                        "code": 0,
                                        "signal": "SIGTERM",
                                    })
                                    .to_string(),
                                ));
                                break;
                            }
                            _ => {}
                        }
                    }
                });

                let models = inspect_remote_byo_models_local(
                    CliAgentId::Codex,
                    connector,
                    RemoteProcessConfig::default(),
                )
                .await
                .expect("live remote Codex model inspection must succeed");
                assert_eq!(models.len(), 2);
                assert_eq!(models[0].id, "gpt-5.4");
                assert_eq!(models[0].label, "GPT-5.4");
                assert!(models[0].is_default);
                assert_eq!(models[0].default_reasoning.as_deref(), Some("high"));
                assert_eq!(
                    models[0].reasoning,
                    vec!["minimal", "low", "medium", "high", "xhigh"]
                );
                assert_eq!(models[1].id, "gpt-5.4-mini");
                assert!(!models[1].is_default);
            })
            .await;
    }
}

#[cfg(all(test, feature = "live-tests"))]
mod e2e_live_tests {
    use super::*;
    use crate::agent::transports::remote_process::RemoteExecTransport;
    use tokio::task::LocalSet;

    /// Real 4-CLI end-to-end matrix test executed by `test_personal_agent_docker_e2e.py`
    /// against a live local FastAPI server bridged to a REAL hardened Docker sandbox
    /// container's thin `execd` daemon.
    ///
    /// Exercises ALL FOUR native production Rust protocol adapters over the real
    /// `remote_process_spawner` + `ScreenSocketExecTransport` + `tokio-tungstenite`
    /// WebSocket (`puppyone.agent-exec.v1`):
    /// 1. `CodexAppServerAdapter` (JSON-RPC 2.0 `app-server`)
    /// 2. `ClaudeAgentSdkAdapter` (`stream-json` control protocol + `RemoteClaudeSpawn`)
    /// 3. `OpencodeAcpAdapter` (ACP JSON-RPC 2.0 `session/prompt` & `session/cancel`)
    /// 4. `PiRpcAdapter` (Pi JSONL RPC `prompt` & `abort`)
    ///
    /// Each CLI verifies BOTH:
    /// - Full streaming Chinese UTF-8 deltas + live tool calls + UID 1000 sandbox identity
    /// - Live mid-turn Stop / interrupt over real WebSocket + Docker `execd`!
    #[tokio::test(flavor = "current_thread")]
    async fn live_docker_e2e_multi_cli_matrix_over_real_fastapi_ws() {
        use crate::agent::transports::remote_process::ScreenSocketExecTransport;

        let http_base = std::env::var("PUPPYONE_LIVE_EXEC_E2E_HTTP_BASE")
            .expect("PUPPYONE_LIVE_EXEC_E2E_HTTP_BASE must be set");
        let project_id = std::env::var("PUPPYONE_LIVE_EXEC_E2E_PROJECT_ID")
            .expect("PUPPYONE_LIVE_EXEC_E2E_PROJECT_ID must be set");

        let make_connector = || -> RemoteExecConnector {
            let http_base = http_base.clone();
            let project_id = project_id.clone();
            Rc::new(move || {
                let http_base = http_base.clone();
                let project_id = project_id.clone();
                Box::pin(async move {
                    let ticket_url = format!(
                        "{http_base}/projects/{project_id}/workbench/personal-agent/exec/ticket"
                    );
                    let resp = reqwest::Client::new()
                        .post(&ticket_url)
                        .send()
                        .await
                        .map_err(|e| AgentError::new(format!("ticket POST failed: {e}")))?;
                    assert!(
                        resp.status().is_success(),
                        "ticket POST returned HTTP {}",
                        resp.status()
                    );
                    let payload: Value = resp
                        .json()
                        .await
                        .map_err(|e| AgentError::new(format!("ticket JSON parse failed: {e}")))?;
                    let proto = payload["protocol"].as_str().unwrap().to_owned();
                    let ticket_proto = format!(
                        "{}{}",
                        payload["ticket_protocol_prefix"].as_str().unwrap(),
                        payload["ticket"].as_str().unwrap()
                    );
                    let ws_base = http_base
                        .replacen("https://", "wss://", 1)
                        .replacen("http://", "ws://", 1);
                    let ws_url = url::Url::parse(&format!(
                        "{ws_base}/projects/{project_id}/workbench/personal-agent/exec/stream"
                    ))
                    .unwrap();
                    let socket = tokio::task::spawn_blocking(move || {
                        crate::cloud::auth::connect_test_exec_websocket(
                            &ws_url,
                            (&proto, &ticket_proto),
                        )
                    })
                    .await
                    .map_err(|e| AgentError::new(format!("ws join error: {e}")))?
                    .map_err(|e| AgentError::new(format!("ws connect failed: {e:?}")))?;
                    Ok(Rc::new(ScreenSocketExecTransport::new(socket))
                        as Rc<dyn RemoteExecTransport>)
                })
            })
        };

        struct CliMatrixCase {
            cli: CliAgentId,
            model: Option<&'static str>,
            effort: Option<&'static str>,
            expected_session: Option<&'static str>,
            expected_greeting: &'static str,
            expected_tool_id: &'static str,
        }

        let matrix = [
            CliMatrixCase {
                cli: CliAgentId::Codex,
                model: Some("gpt-5.4"),
                effort: Some("high"),
                expected_session: Some("thr-docker-1"),
                expected_greeting: "你好 Docker",
                expected_tool_id: "exec-docker-1",
            },
            CliMatrixCase {
                cli: CliAgentId::Claude,
                model: Some("claude-sonnet-4-6"),
                effort: Some("high"),
                // ClaudeAgentSdkAdapter generates a fresh client-side UUID for `--session-id`.
                expected_session: None,
                expected_greeting: "你好 Claude Docker",
                expected_tool_id: "tool-claude-1",
            },
            CliMatrixCase {
                cli: CliAgentId::Opencode,
                model: Some("openai/gpt-5.4"),
                effort: None,
                expected_session: Some("opencode-docker-sess-1"),
                expected_greeting: "你好 OpenCode Docker",
                expected_tool_id: "acp-tool-1",
            },
            CliMatrixCase {
                cli: CliAgentId::Pi,
                model: Some("openai/gpt-5.4"),
                effort: None,
                expected_session: Some("pi-docker-sess-1"),
                expected_greeting: "你好 Pi Docker",
                expected_tool_id: "pi-tool-1",
            },
        ];

        let local = LocalSet::new();
        local
            .run_until(async {
                for case in &matrix {
                    let cli = case.cli;
                    // 0. Live native model discovery directly from the CLI inside Docker!
                    let inspected_models = inspect_remote_byo_models_local(
                        cli,
                        make_connector(),
                        RemoteProcessConfig::default(),
                    )
                    .await
                    .unwrap_or_else(|e| panic!("{cli:?}: live model inspection failed: {e}"));
                    assert!(
                        !inspected_models.is_empty(),
                        "{cli:?}: expected non-empty live models from Docker CLI"
                    );
                    if let Some(expected_model) = case.model {
                        assert!(
                            inspected_models.iter().any(|m| m.id == expected_model),
                            "{cli:?}: expected live model {expected_model:?} in {inspected_models:?}"
                        );
                    }

                    // 1. Live streaming turn + real tool call + UID 1000 identity + Chinese UTF-8.
                    let updates = Rc::new(RefCell::new(Vec::<RemoteByoUpdate>::new()));
                    let updates_clone = updates.clone();
                    let (_stop_tx, stop_rx) = oneshot::channel();
                    let outcome = run_remote_byo_turn_local(
                        RemoteByoTurnRequest {
                            cli,
                            prompt: format!("Check Docker sandbox identity for {cli:?}"),
                            model: case.model.map(str::to_owned),
                            effort: case.effort.map(str::to_owned),
                            provider_session_id: None,
                        },
                        make_connector(),
                        RemoteProcessConfig::default(),
                        stop_rx,
                        move |u| updates_clone.borrow_mut().push(u),
                    )
                    .await;

                    match outcome {
                        RemoteByoTurnOutcome::Completed {
                            text,
                            provider_session_id,
                        } => {
                            if let Some(expected_session) = case.expected_session {
                                assert_eq!(
                                    provider_session_id.as_deref(),
                                    Some(expected_session),
                                    "{cli:?}: unexpected session id"
                                );
                            } else {
                                assert!(
                                    provider_session_id
                                        .as_deref()
                                        .is_some_and(|s| !s.trim().is_empty()),
                                    "{cli:?}: expected non-empty client-generated session id, got: {provider_session_id:?}"
                                );
                            }
                            assert!(
                                text.contains("uid=1000 gid=1000 home=/home/node cwd=/workspace/repo"),
                                "{cli:?}: expected UID 1000 sandbox identity, got: {text}"
                            );
                            assert!(
                                text.contains(case.expected_greeting),
                                "{cli:?}: missing UTF-8 greeting, got: {text}"
                            );
                            assert!(
                                text.contains("流式完成!"),
                                "{cli:?}: missing final delta, got: {text}"
                            );
                        }
                        other => panic!("{cli:?}: expected Completed from live Docker E2E, got: {other:?}"),
                    }
                    let seen = updates.borrow();
                    assert!(
                        seen.iter().any(|u| matches!(u, RemoteByoUpdate::ToolStarted { call_id, .. } if call_id == case.expected_tool_id)),
                        "{cli:?}: missing live ToolStarted({}) in {:?}",
                        case.expected_tool_id,
                        *seen
                    );
                    assert!(
                        seen.iter().any(|u| matches!(u, RemoteByoUpdate::ToolCompleted { call_id, is_error: false, .. } if call_id == case.expected_tool_id)),
                        "{cli:?}: missing live ToolCompleted({}) in {:?}",
                        case.expected_tool_id,
                        *seen
                    );

                    // 2. Live mid-turn Stop / interrupt over real WebSocket + Docker `execd`.
                    let (stop_tx, stop_rx) = oneshot::channel::<()>();
                    let stop_slot = Rc::new(RefCell::new(Some(stop_tx)));
                    let stop_slot_cb = stop_slot.clone();
                    let outcome_stop = run_remote_byo_turn_local(
                        RemoteByoTurnRequest {
                            cli,
                            prompt: "WAIT_FOR_INTERRUPT".into(),
                            model: None,
                            effort: None,
                            provider_session_id: None,
                        },
                        make_connector(),
                        RemoteProcessConfig::default(),
                        stop_rx,
                        move |u| {
                            if matches!(u, RemoteByoUpdate::AssistantDelta(_))
                                && let Some(tx) = stop_slot_cb.borrow_mut().take()
                            {
                                let _ = tx.send(());
                            }
                        },
                    )
                    .await;
                    assert!(
                        matches!(outcome_stop, RemoteByoTurnOutcome::Stopped { .. }),
                        "{cli:?}: expected Stopped after live interrupt, got: {outcome_stop:?}"
                    );
                }
            })
            .await;
    }
}
