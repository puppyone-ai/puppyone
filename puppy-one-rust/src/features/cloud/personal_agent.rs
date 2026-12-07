//! Global UI store and session-menu builders for **Personal BYO Agent VMs**
//! (`docs/architecture/19-cloud-workspace-and-agent-topology.md`).
//!
//! - Zero-allocation by default: opening a Cloud Computer only calls
//!   `GET .../workbench/personal-agent` when the user opens the model picker.
//! - Lazy wake & discovery: selecting a BYO CLI (`Codex`, `Claude Code`,
//!   `OpenCode`, `Pi`) wakes the caller's own Personal Agent VM (`POST .../open`),
//!   discovers installed CLIs and auth states, and inspects real models +
//!   reasoning efforts.
//! - One-click browser OAuth: clicking "Sign in with Browser" binds a loopback
//!   relay strictly on `127.0.0.1:<callback_port>`, opens the PKCE URL in the
//!   user's system browser, and relays the callback directly into the caller's
//!   own Personal Agent VM so credentials never leave their private VM.

use crate::agent::agent_error::AgentError;
use crate::agent::connections::legacy_local_agent_inventory::Installation;
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::agent::host::remote_byo::{
    RemoteByoInspection, RemoteByoTurnRequest, RemoteByoUpdate, RemoteExecConnector,
    RemoteExecTransport, RemoteProcessConfig, ScreenSocketExecTransport, inspect_remote_byo_local,
    run_remote_byo_turn_local,
};
use crate::cloud::auth::{Broker, Cancellation, model::Binding};
use crate::features::cloud::agent::hosted_installation;
use crate::features::cloud::clients::personal_agent_client;
use crate::features::chat_session::{
    AgentSessionControl, AgentSessionControlId, AgentSessionControlOption, AgentTheme,
    session_menu::{self, AgentChoice, SessionMenu, SessionMenuNotice},
};
use crate::localization::{Arg, t, tf};
use crate::theme;
use crate::ui::{appearance::ActiveAppearance, components::Icon, form_input::TextInput};
use crate::workspace::cloud::personal_agent::{
    CliAgentId, Client, CloudCliAuthMethod, DiscoveredCloudCliAgent, LoopbackRelayError,
    OAuthFlowError, PersonalAgentExecTicket, PersonalAgentRunRequest, PersonalAgentRunResult,
    PersonalAgentWorkbench, ReasoningEffort, complete_oauth_via_loopback, poll_device_code_auth,
};
use crate::workspace::cloud::services::Error as ServiceError;
use gpui::{prelude::*, *};
use gpui_kit::base::{Button, h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

const WAKE_POLL_INTERVAL: Duration = Duration::from_secs(2);
const WAKE_TIMEOUT: Duration = Duration::from_secs(180);
const OAUTH_TIMEOUT: Duration = Duration::from_secs(180);
const DEVICE_AUTH_TIMEOUT: Duration = Duration::from_secs(900);
#[cfg(not(test))]
const DEVICE_AUTH_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Tier-1 CLIs pre-installed in the Personal Agent VM sandbox image.
pub const DEFAULT_CLOUD_BYO_AGENTS: &[CliAgentId] =
    &[CliAgentId::Codex, CliAgentId::Claude, CliAgentId::Opencode];

/// Installation id for a Personal BYO CLI inside the Cloud Computer model picker.
pub const fn cloud_byo_installation_id(cli: CliAgentId) -> &'static str {
    match cli {
        CliAgentId::Codex => "cloud-byo-codex",
        CliAgentId::Claude => "cloud-byo-claude",
        CliAgentId::Opencode => "cloud-byo-opencode",
        CliAgentId::Pi => "cloud-byo-pi",
    }
}

/// Parses a Cloud Computer picker agent id into a [`CliAgentId`].
/// Returns `None` for the Hosted `Puppyone Agent` installation id.
pub fn cloud_byo_agent_from_installation_id(id: &str) -> Option<CliAgentId> {
    match id {
        "cloud-byo-codex" | "codex" => Some(CliAgentId::Codex),
        "cloud-byo-claude" | "claude" => Some(CliAgentId::Claude),
        "cloud-byo-opencode" | "opencode" => Some(CliAgentId::Opencode),
        "cloud-byo-pi" | "pi" => Some(CliAgentId::Pi),
        _ => None,
    }
}

/// Human-facing label for a Personal BYO CLI.
pub const fn cli_label(cli: CliAgentId) -> &'static str {
    match cli {
        CliAgentId::Codex => "Codex",
        CliAgentId::Claude => "Claude Code",
        CliAgentId::Opencode => "OpenCode",
        CliAgentId::Pi => "Pi",
    }
}

/// Brand mark icon key matching [`crate::ui::agent_brand_mark`].
pub const fn cli_icon_key(cli: CliAgentId) -> &'static str {
    match cli {
        CliAgentId::Codex => "codex",
        CliAgentId::Claude => "claude",
        CliAgentId::Opencode => "opencode",
        CliAgentId::Pi => "pi",
    }
}

/// Runtime enum matching a Personal BYO CLI.
pub const fn cli_runtime(cli: CliAgentId) -> Runtime {
    match cli {
        CliAgentId::Codex => Runtime::Codex,
        CliAgentId::Claude => Runtime::Claude,
        CliAgentId::Opencode => Runtime::OpenCode,
        CliAgentId::Pi => Runtime::Pi,
    }
}

/// Synthetic [`Installation`] entry representing one Personal BYO CLI in a
/// Cloud Computer's model picker.
pub fn cloud_byo_installation(cli: CliAgentId) -> Installation {
    Installation {
        runtime: cli_runtime(cli),
        id: cloud_byo_installation_id(cli),
        label: cli_label(cli).into(),
        executable: PathBuf::new(),
        chat: true,
    }
}

/// Parses a lowercase effort wire string into [`ReasoningEffort`].
pub fn reasoning_effort_from_str(value: &str) -> Option<ReasoningEffort> {
    match value.trim().to_ascii_lowercase().as_str() {
        "none" => Some(ReasoningEffort::None),
        "minimal" => Some(ReasoningEffort::Minimal),
        "low" => Some(ReasoningEffort::Low),
        "medium" => Some(ReasoningEffort::Medium),
        "high" => Some(ReasoningEffort::High),
        "xhigh" | "extra_high" | "extra-high" => Some(ReasoningEffort::Xhigh),
        "max" => Some(ReasoningEffort::Max),
        _ => None,
    }
}

/// Wire string for a [`ReasoningEffort`].
pub const fn reasoning_effort_as_str(effort: ReasoningEffort) -> &'static str {
    match effort {
        ReasoningEffort::None => "none",
        ReasoningEffort::Minimal => "minimal",
        ReasoningEffort::Low => "low",
        ReasoningEffort::Medium => "medium",
        ReasoningEffort::High => "high",
        ReasoningEffort::Xhigh => "xhigh",
        ReasoningEffort::Max => "max",
    }
}

/// Lifecycle state of the caller's Personal Agent VM in one Cloud Project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PersonalVmState {
    #[default]
    Unchecked,
    Checking,
    Idle,
    Waking,
    Running(PersonalAgentWorkbench),
    /// Server does not implement `/workbench/personal-agent/*` (404/405).
    Unsupported,
    Error(String),
}

/// Selected Personal BYO Agent run configuration for one Cloud Project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalAgentSelection {
    pub agent_id: CliAgentId,
    pub model: Option<String>,
    pub reasoning_effort: Option<ReasoningEffort>,
}

/// In-flight OAuth state for one CLI inside a Cloud Project's Personal Agent VM.
#[derive(Clone)]
pub struct ActiveOAuthFlow {
    pub cli: CliAgentId,
    #[allow(dead_code)]
    pub method: CloudCliAuthMethod,
    pub cancel: Cancellation,
    pub auth_url: Option<String>,
    pub user_code: Option<String>,
}

/// Per-project cached state for the caller's Personal BYO Agent VM.
#[derive(Clone, Default)]
pub struct ProjectPersonalAgent {
    pub vm_state: PersonalVmState,
    pub discovering: bool,
    pub discovered: bool,
    pub wake_phase: Arc<std::sync::Mutex<Option<String>>>,
    pub wake_started_at: Option<Instant>,
    pub install_started_at: Option<Instant>,
    pub agents: Vec<DiscoveredCloudCliAgent>,
    pub inspected: HashSet<CliAgentId>,
    pub auth_in_flight: Option<ActiveOAuthFlow>,
    pub logging_out: Option<CliAgentId>,
    pub installing: Option<CliAgentId>,
    pub auto_installed: HashSet<CliAgentId>,
    pub auto_updated: HashSet<CliAgentId>,
    pub last_error: Option<String>,
    /// `None` = Hosted `Puppyone Agent`; `Some(cli)` = Personal BYO CLI.
    pub selected_agent: Option<CliAgentId>,
    pub selected_models: HashMap<CliAgentId, String>,
    pub selected_efforts: HashMap<CliAgentId, ReasoningEffort>,
}

impl ProjectPersonalAgent {
    pub fn discovered_cli(&self, cli: CliAgentId) -> Option<&DiscoveredCloudCliAgent> {
        self.agents.iter().find(|a| a.id == cli.as_str())
    }

    pub fn is_cli_logged_in(&self, cli: CliAgentId) -> bool {
        self.discovered_cli(cli)
            .is_some_and(DiscoveredCloudCliAgent::is_logged_in)
    }

    pub fn is_vm_running(&self) -> bool {
        matches!(self.vm_state, PersonalVmState::Running(_))
    }

    pub fn is_busy_loading(&self) -> bool {
        matches!(
            self.vm_state,
            PersonalVmState::Checking | PersonalVmState::Waking
        ) || self.discovering
    }

    /// Projects a logged-in Personal BYO CLI's discovered models & reasoning
    /// efforts into standard [`AgentSessionControl`]s for [`SessionMenu`].
    pub fn controls_for(&self, cli: CliAgentId) -> Vec<AgentSessionControl> {
        self.controls_for_with_selection(cli, None, None)
    }

    /// Like [`Self::controls_for`], allowing an individual open conversation to
    /// reflect its own pinned `model_override` and `effort_override`.
    pub fn controls_for_with_selection(
        &self,
        cli: CliAgentId,
        model_override: Option<&str>,
        effort_override: Option<ReasoningEffort>,
    ) -> Vec<AgentSessionControl> {
        let Some(agent) = self.discovered_cli(cli).filter(|a| a.is_logged_in()) else {
            return Vec::new();
        };
        if agent.models.is_empty() {
            return Vec::new();
        }
        let default_model_id = agent
            .models
            .iter()
            .find(|m| m.is_default)
            .or_else(|| agent.models.first())
            .map(|m| m.id.clone());
        let chosen_model = model_override
            .filter(|id| agent.models.iter().any(|m| m.id == *id))
            .map(str::to_owned)
            .or_else(|| {
                self.selected_models
                    .get(&cli)
                    .filter(|id| agent.models.iter().any(|m| &m.id == *id))
                    .cloned()
            })
            .or(default_model_id);

        let model_options: Vec<AgentSessionControlOption> = agent
            .models
            .iter()
            .map(|m| {
                let default_effort = m
                    .default_reasoning
                    .as_ref()
                    .filter(|e| m.reasoning.iter().any(|r| r.eq_ignore_ascii_case(e)))
                    .or_else(|| {
                        m.reasoning
                            .iter()
                            .find(|e| e.eq_ignore_ascii_case("medium"))
                    })
                    .or_else(|| m.reasoning.first())
                    .cloned();
                AgentSessionControlOption {
                    value: m.id.clone(),
                    label: if m.label.trim().is_empty() {
                        m.id.clone()
                    } else {
                        m.label.clone()
                    },
                    efforts: m.reasoning.clone(),
                    default_effort,
                    ..Default::default()
                }
            })
            .collect();

        let active_model = chosen_model
            .as_deref()
            .and_then(|id| agent.models.iter().find(|m| m.id == id));
        let active_model_efforts = active_model
            .map(|m| m.reasoning.clone())
            .unwrap_or_default();

        let mut controls = vec![AgentSessionControl {
            id: AgentSessionControlId::Model,
            value: chosen_model,
            options: model_options,
        }];

        if !active_model_efforts.is_empty() {
            let default_effort = active_model
                .and_then(|m| m.default_reasoning.as_ref())
                .filter(|e| active_model_efforts.iter().any(|r| r.eq_ignore_ascii_case(e)))
                .or_else(|| {
                    active_model_efforts
                        .iter()
                        .find(|e| e.eq_ignore_ascii_case("medium"))
                })
                .or_else(|| active_model_efforts.first())
                .cloned();
            let chosen_effort = effort_override
                .or_else(|| self.selected_efforts.get(&cli).copied())
                .map(|e| reasoning_effort_as_str(e).to_owned())
                .filter(|v| active_model_efforts.iter().any(|e| e == v))
                .or(default_effort);
            let effort_options = active_model_efforts
                .into_iter()
                .map(|e| AgentSessionControlOption {
                    value: e.clone(),
                    label: e,
                    ..Default::default()
                })
                .collect();
            controls.push(AgentSessionControl {
                id: AgentSessionControlId::Effort,
                value: chosen_effort,
                options: effort_options,
            });
        }
        controls
    }

    pub fn active_selection(&self) -> Option<PersonalAgentSelection> {
        let cli = self.selected_agent?;
        let controls = self.controls_for(cli);
        let model = controls
            .iter()
            .find(|c| c.id == AgentSessionControlId::Model)
            .and_then(|c| c.value.clone())
            .or_else(|| self.selected_models.get(&cli).cloned());
        let reasoning_effort = controls
            .iter()
            .find(|c| c.id == AgentSessionControlId::Effort)
            .and_then(|c| c.value.as_deref())
            .and_then(reasoning_effort_from_str)
            .or_else(|| self.selected_efforts.get(&cli).copied());
        Some(PersonalAgentSelection {
            agent_id: cli,
            model,
            reasoning_effort,
        })
    }
}

type ClientFactory = Arc<dyn Fn() -> Option<Client> + Send + Sync>;
#[cfg(test)]
type BrowserOpener = Arc<dyn Fn(&str) -> std::result::Result<(), String> + Send + Sync>;

/// Window-shared store managing Personal BYO Agent VM status, discovery, OAuth
/// sign-in, and model/effort selections per Cloud Project.
#[derive(Default)]
pub struct PersonalAgentStore {
    projects: HashMap<String, ProjectPersonalAgent>,
    #[cfg(test)]
    client_factory: Option<ClientFactory>,
    #[cfg(test)]
    browser_opener: Option<BrowserOpener>,
}

struct GlobalPersonalAgent(Entity<PersonalAgentStore>);
impl Global for GlobalPersonalAgent {}

/// Returns the app-wide [`PersonalAgentStore`] entity, creating it on first use.
pub fn global_personal_agent(cx: &mut App) -> Entity<PersonalAgentStore> {
    if let Some(existing) = cx.try_global::<GlobalPersonalAgent>() {
        return existing.0.clone();
    }
    let entity = cx.new(|_| PersonalAgentStore::default());
    cx.set_global(GlobalPersonalAgent(entity.clone()));
    entity
}

/// Reads the currently selected Personal BYO CLI for `project_id` without
/// mutating [`App`] (returns `None` if the global store has not been created yet).
pub fn try_selected_agent(cx: &App, project_id: &str) -> Option<CliAgentId> {
    cx.try_global::<GlobalPersonalAgent>()
        .and_then(|g| g.0.read(cx).selected_agent(project_id))
}

/// Reads whether `project_id`'s Personal Agent VM is already known to be running.
pub fn try_is_vm_running(cx: &App, project_id: &str) -> bool {
    cx.try_global::<GlobalPersonalAgent>()
        .is_some_and(|g| g.0.read(cx).is_vm_running(project_id))
}

#[derive(Debug)]
enum WakeError {
    Api(ServiceError),
    Operation(String),
    TimedOut { state: String, phase: Option<String> },
}

fn format_wake_error(err: WakeError) -> String {
    match err {
        WakeError::Api(api) => format_api_error(api),
        WakeError::Operation(code) => {
            crate::platform::diagnostics::note(
                "[agent-compute] wake operation error",
                &[("code", &code)],
            );
            t("cloud.agentCompute.error.startFailed").to_owned()
        }
        WakeError::TimedOut { state, phase } => {
            crate::platform::diagnostics::note(
                "[agent-compute] wake timed out",
                &[
                    ("state", &state),
                    ("phase", phase.as_deref().unwrap_or("-")),
                ],
            );
            t("cloud.agentCompute.error.startTimedOut").to_owned()
        }
    }
}

fn wb_phase_tag(wb: &PersonalAgentWorkbench) -> String {
    wb.operation
        .as_ref()
        .and_then(|op| op.phase.as_deref())
        .filter(|p| !p.trim().is_empty())
        .unwrap_or(wb.state.as_str())
        .to_owned()
}

fn is_transient_open_error(err: &ServiceError) -> bool {
    if err.retryable() == Some(false) {
        return false;
    }
    matches!(err.status_code(), Some(502 | 503 | 504)) || matches!(err, ServiceError::Unavailable)
}

fn is_not_running_conflict(err: &ServiceError) -> bool {
    err.status_code() == Some(409)
}

fn log_personal_agent_error(event: &str, project_id: &str, err: &ServiceError) {
    let status = err
        .status_code()
        .map(|s| s.to_string())
        .unwrap_or_else(|| "-".to_owned());
    let code = err.code().unwrap_or("-");
    let stage = err.stage().unwrap_or("-");
    let req_id = err.request_id().unwrap_or("-");
    let raw = format!("{err:?}");
    crate::platform::diagnostics::note(
        event,
        &[
            ("project", project_id),
            ("status", &status),
            ("code", code),
            ("stage", stage),
            ("request_id", req_id),
            ("error", &raw),
        ],
    );
}

fn open_and_wait_until_running_detailed(
    client: &Client,
    project_id: &str,
    mut on_phase: impl FnMut(&str),
) -> std::result::Result<PersonalAgentWorkbench, WakeError> {
    #[cfg(test)]
    let retry_backoff = Duration::from_millis(1);
    #[cfg(not(test))]
    let retry_backoff = Duration::from_secs(2);

    on_phase("queued");
    let mut open_attempt = 0usize;
    let wb = loop {
        match client.open(project_id) {
            Ok(wb) => break wb,
            Err(err) if is_transient_open_error(&err) && open_attempt < 3 => {
                open_attempt += 1;
                log_personal_agent_error(
                    "[personal-agent] transient open error; retrying",
                    project_id,
                    &err,
                );
                on_phase("connecting");
                std::thread::sleep(retry_backoff);
            }
            Err(err) => {
                log_personal_agent_error("[personal-agent] open failed", project_id, &err);
                return Err(WakeError::Api(err));
            }
        }
    };
    if wb.is_running() {
        on_phase("discovering");
        return Ok(wb);
    }
    if let Some(error) = wb.operation_error() {
        crate::platform::diagnostics::note(
            "[personal-agent] open operation failed",
            &[("project", project_id), ("state", &wb.state), ("error", error)],
        );
        return Err(WakeError::Operation(error.to_owned()));
    }
    on_phase(&wb_phase_tag(&wb));
    let deadline = Instant::now() + WAKE_TIMEOUT;
    let mut latest = wb;
    while Instant::now() < deadline && latest.is_waking() {
        std::thread::sleep(WAKE_POLL_INTERVAL);
        match client.status(project_id) {
            Ok(Some(next)) if next.is_running() => {
                on_phase("discovering");
                return Ok(next);
            }
            Ok(Some(next)) => {
                if let Some(error) = next.operation_error() {
                    crate::platform::diagnostics::note(
                        "[personal-agent] wake operation failed",
                        &[
                            ("project", project_id),
                            ("state", &next.state),
                            ("error", error),
                        ],
                    );
                    return Err(WakeError::Operation(error.to_owned()));
                }
                on_phase(&wb_phase_tag(&next));
                latest = next;
            }
            Ok(None) => {}
            Err(err) if is_transient_open_error(&err) => {
                crate::platform::diagnostics::note(
                    "[personal-agent] transient status error while waking; continuing poll",
                    &[("project", project_id), ("error", &format!("{err:?}"))],
                );
            }
            Err(err) => return Err(WakeError::Api(err)),
        }
    }
    if latest.is_running() {
        Ok(latest)
    } else if let Some(error) = latest.operation_error() {
        Err(WakeError::Operation(error.to_owned()))
    } else {
        let phase = latest.operation.as_ref().and_then(|op| op.phase.clone());
        crate::platform::diagnostics::note(
            "[personal-agent] wake did not reach running",
            &[
                ("project", project_id),
                ("state", &latest.state),
                ("phase", phase.as_deref().unwrap_or("none")),
            ],
        );
        Err(WakeError::TimedOut {
            state: latest.state,
            phase,
        })
    }
}

/// Ensures the caller's Personal Agent VM is running, polling while waking.
pub fn open_and_wait_until_running(
    client: &Client,
    project_id: &str,
) -> std::result::Result<PersonalAgentWorkbench, ServiceError> {
    open_and_wait_until_running_detailed(client, project_id, |_| {}).map_err(|err| match err {
        WakeError::Api(api) => api,
        WakeError::Operation(_) | WakeError::TimedOut { .. } => ServiceError::Unavailable,
    })
}

enum LiveModelInspectOutcome {
    Inspected(RemoteByoInspection),
    /// Backend or VM does not support `thin_executor: 1` yet; safe to fall back
    /// to legacy HTTP `inspect_agent`.
    LegacyFallback,
    /// Live CLI inspection over `execd` failed; do NOT fabricate expired models.
    Failed(String),
}

/// Queries live models directly from the logged-in BYO CLI inside the user's
/// Personal Agent VM using the native `po-agent` protocol adapters over `execd`.
fn inspect_live_models_via_execd(
    broker: &Arc<Broker>,
    binding: &Binding,
    client: &Client,
    project_id: &str,
    cli: CliAgentId,
) -> LiveModelInspectOutcome {
    let ticket = match client.issue_exec_ticket(project_id) {
        Ok(ticket) => ticket,
        Err(err) if should_fallback_to_legacy_http(&err) => {
            return LiveModelInspectOutcome::LegacyFallback;
        }
        Err(err) => {
            log_personal_agent_error(
                "[personal-agent] exec ticket for live model inspection failed",
                project_id,
                &err,
            );
            return LiveModelInspectOutcome::Failed(format_api_error(err));
        }
    };
    let cancel = Cancellation::default();
    let (proto, ticket_proto) = ticket.subprotocols();
    let initial_socket =
        match broker.agent_exec_stream(binding, project_id, (&proto, &ticket_proto), &cancel) {
            Ok(socket) => socket,
            Err(crate::cloud::auth::Error::Response(404 | 405 | 503, _, _)) => {
                return LiveModelInspectOutcome::LegacyFallback;
            }
            Err(err) => {
                crate::platform::diagnostics::note(
                    "[agent-compute] failed to open model inspection stream",
                    &[("project", project_id), ("error", &format!("{err:?}"))],
                );
                return LiveModelInspectOutcome::Failed(
                    t("cloud.agentCompute.error.streamConnectFailed").to_owned(),
                );
            }
        };

    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            crate::platform::diagnostics::note(
                "[agent-compute] failed to build model inspection runtime",
                &[("project", project_id), ("error", &err.to_string())],
            );
            return LiveModelInspectOutcome::Failed(
                t("cloud.agentCompute.error.localRuntimeFailed").to_owned(),
            );
        }
    };

    let initial_slot = Rc::new(RefCell::new(Some(initial_socket)));
    let connector: RemoteExecConnector = {
        let broker = broker.clone();
        let binding = binding.clone();
        let client = client.clone();
        let project_id = project_id.to_owned();
        let cancel = cancel.clone();
        Rc::new(move || {
            if let Some(socket) = initial_slot.borrow_mut().take() {
                let transport: Rc<dyn RemoteExecTransport> =
                    Rc::new(ScreenSocketExecTransport::new(socket));
                return Box::pin(async move { Ok(transport) });
            }
            let broker = broker.clone();
            let binding = binding.clone();
            let client = client.clone();
            let project_id = project_id.clone();
            let cancel = cancel.clone();
            Box::pin(async move {
                let socket = tokio::task::spawn_blocking(move || {
                    let ticket = client
                        .issue_exec_ticket(&project_id)
                        .map_err(|e| AgentError::new(format_api_error(e)))?;
                    let (proto, ticket_proto) = ticket.subprotocols();
                    broker
                        .agent_exec_stream(&binding, &project_id, (&proto, &ticket_proto), &cancel)
                        .map_err(|e| {
                            crate::platform::diagnostics::note(
                                "[agent-compute] failed to reconnect model inspection stream",
                                &[("project", &project_id), ("error", &format!("{e:?}"))],
                            );
                            AgentError::new(
                                t("cloud.agentCompute.error.streamConnectFailed").to_owned(),
                            )
                        })
                })
                .await
                .map_err(|e| {
                    crate::platform::diagnostics::note(
                        "[agent-compute] model inspection reconnect join error",
                        &[("error", &e.to_string())],
                    );
                    AgentError::new(t("cloud.agentCompute.error.localRuntimeFailed").to_owned())
                })??;
                Ok(Rc::new(ScreenSocketExecTransport::new(socket)) as Rc<dyn RemoteExecTransport>)
            })
        })
    };

    let local = tokio::task::LocalSet::new();
    match local.block_on(&rt, async move {
        inspect_remote_byo_local(cli, connector, RemoteProcessConfig::default()).await
    }) {
        Ok(inspected) => LiveModelInspectOutcome::Inspected(inspected),
        Err(err) => LiveModelInspectOutcome::Failed(err.message),
    }
}

/// Discovers installed CLIs and enriches each installed & logged-in CLI with
/// real, live provider models via native `po-agent` adapters over `execd`
/// (never fabricating expired static model lists).
fn discover_and_inspect_all(
    broker_and_binding: Option<&(Arc<Broker>, Binding)>,
    client: &Client,
    project_id: &str,
) -> std::result::Result<Vec<DiscoveredCloudCliAgent>, ServiceError> {
    #[cfg(test)]
    let retry_backoff = Duration::from_millis(1);
    #[cfg(not(test))]
    let retry_backoff = Duration::from_secs(2);

    let mut attempt = 0usize;
    let mut agents = loop {
        match client.discover_agents(project_id) {
            Ok(agents) => break agents,
            Err(err) if is_transient_open_error(&err) && attempt < 2 => {
                attempt += 1;
                log_personal_agent_error(
                    "[personal-agent] transient discover error; retrying",
                    project_id,
                    &err,
                );
                std::thread::sleep(retry_backoff);
            }
            Err(err) => {
                log_personal_agent_error("[personal-agent] discover failed", project_id, &err);
                return Err(err);
            }
        }
    };
    for agent in &mut agents {
        if !agent.installed {
            continue;
        }
        let Some(cli) = cloud_byo_agent_from_installation_id(&agent.id) else {
            continue;
        };
        if !agent.is_logged_in() {
            agent.models.clear();
            continue;
        }
        if let Some((broker, binding)) = broker_and_binding {
            match inspect_live_models_via_execd(broker, binding, client, project_id, cli) {
                LiveModelInspectOutcome::Inspected(inspected) => {
                    if inspected.requires_auth && inspected.account.is_none() {
                        agent.auth_state = "expired".to_owned();
                        agent.account = None;
                        agent.models.clear();
                    } else {
                        agent.models = inspected.models;
                        if let Some(account) = inspected.account {
                            agent.account = Some(account);
                        }
                    }
                    continue;
                }
                LiveModelInspectOutcome::Failed(err) => {
                    crate::platform::diagnostics::note(
                        "[personal-agent] live execd model inspection failed",
                        &[
                            ("project", project_id),
                            ("cli", cli.as_str()),
                            ("error", &err),
                        ],
                    );
                    agent.models.clear();
                    continue;
                }
                LiveModelInspectOutcome::LegacyFallback => {}
            }
        }
        if let Ok(detailed) = client.inspect_agent(project_id, cli) {
            *agent = detailed;
        }
    }
    Ok(agents)
}

/// Runs one Personal BYO Agent turn against the caller's own VM, waking the VM
/// automatically if it has gone to sleep.
pub fn run_personal_byo_turn(
    client: &Client,
    project_id: &str,
    vm_known_running: bool,
    req: &PersonalAgentRunRequest,
) -> std::result::Result<PersonalAgentRunResult, String> {
    if !vm_known_running {
        open_and_wait_until_running(client, project_id).map_err(format_api_error)?;
    }
    match client.run_turn(project_id, req) {
        Ok(res) => Ok(res),
        Err(ref err) if is_not_running_conflict(err) && vm_known_running => {
            open_and_wait_until_running(client, project_id).map_err(format_api_error)?;
            client.run_turn(project_id, req).map_err(format_api_error)
        }
        Err(err) => Err(format_api_error(err)),
    }
}

/// Live handle to an active Personal BYO Agent streaming turn.
pub struct PersonalByoStreamHandle {
    pub updates: async_channel::Receiver<RemoteByoUpdate>,
    stop_tx: Option<tokio::sync::oneshot::Sender<()>>,
    cancel: Cancellation,
    used_legacy_http: Arc<AtomicBool>,
}

impl PersonalByoStreamHandle {
    /// Signals cancellation for this turn.
    ///
    /// Returns `true` when the turn fell back to the legacy blocking HTTP
    /// `/personal-agent/runs` path (so the caller should also POST `/runs/{id}/stop`);
    /// returns `false` when native `execd` WebSocket streaming handled the stop directly.
    pub fn request_stop(&mut self) -> bool {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        self.cancel.cancel();
        self.used_legacy_http.load(Ordering::SeqCst)
    }
}

/// Issues a single-use `execd` WebSocket ticket, automatically waking a paused
/// Personal Agent VM if the first attempt returns `409`.
pub fn issue_exec_ticket_with_wake(
    client: &Client,
    project_id: &str,
    vm_known_running: bool,
) -> std::result::Result<PersonalAgentExecTicket, ServiceError> {
    if !vm_known_running {
        open_and_wait_until_running(client, project_id)?;
    }
    match client.issue_exec_ticket(project_id) {
        Ok(ticket) => Ok(ticket),
        Err(ref err) if is_not_running_conflict(err) && vm_known_running => {
            open_and_wait_until_running(client, project_id)?;
            client.issue_exec_ticket(project_id)
        }
        Err(err) => Err(err),
    }
}

fn should_fallback_to_legacy_http(err: &ServiceError) -> bool {
    match err.status_code() {
        Some(404 | 405) => true,
        Some(503) => matches!(
            err.code(),
            None | Some("personal_agent_thin_executor_unsupported")
        ),
        _ => false,
    }
}

fn emit_legacy_turn_result(
    tx: &async_channel::Sender<RemoteByoUpdate>,
    result: std::result::Result<PersonalAgentRunResult, String>,
    cli: CliAgentId,
    provider_session_id: Option<String>,
) {
    match result {
        Ok(res) => {
            let text = if !res.text.trim().is_empty() {
                res.text
            } else {
                res.stderr.clone().unwrap_or_default()
            };
            match res.status.as_str() {
                "completed" | "succeeded" | "ok" => {
                    let _ = tx.send_blocking(RemoteByoUpdate::Completed {
                        text,
                        provider_session_id,
                    });
                }
                "stopped" | "cancelled" | "canceled" => {
                    let _ = tx.send_blocking(RemoteByoUpdate::Stopped {
                        text,
                        provider_session_id,
                    });
                }
                _ if res.exit_code == Some(0) => {
                    let _ = tx.send_blocking(RemoteByoUpdate::Completed {
                        text,
                        provider_session_id,
                    });
                }
                _ => {
                    let message = res
                        .stderr
                        .filter(|m| !m.trim().is_empty())
                        .unwrap_or_else(|| {
                            format!(
                                "{} exited with status {}",
                                cli_label(cli),
                                res.exit_code
                                    .map(|c| c.to_string())
                                    .unwrap_or_else(|| res.status.clone())
                            )
                        });
                    let _ = tx.send_blocking(RemoteByoUpdate::Failed {
                        message,
                        partial_text: text,
                        provider_session_id,
                    });
                }
            }
        }
        Err(message) => {
            let _ = tx.send_blocking(RemoteByoUpdate::Failed {
                message,
                partial_text: String::new(),
                provider_session_id,
            });
        }
    }
}

/// Launches one live-streaming Personal BYO Agent turn driven by the native
/// `po-agent` protocol adapters over the thin `execd` WebSocket bridge, with
/// transparent `proc.attach { from_seq }` reconnect and automatic graceful
/// fallback to legacy HTTP `/personal-agent/runs` if the backend or VM does
/// not advertise `thin_executor: 1` yet.
pub fn spawn_personal_byo_stream_turn(
    broker_and_binding: Option<(Arc<Broker>, Binding)>,
    client: Client,
    project_id: String,
    vm_known_running: bool,
    request: PersonalAgentRunRequest,
    provider_session_id: Option<String>,
) -> PersonalByoStreamHandle {
    let (tx, rx) = async_channel::unbounded::<RemoteByoUpdate>();
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
    let cancel = Cancellation::default();
    let cancel_bg = cancel.clone();
    let used_legacy_http = Arc::new(AtomicBool::new(false));
    let used_legacy_bg = used_legacy_http.clone();

    let _ = std::thread::Builder::new()
        .name("personal-byo-exec".into())
        .spawn(move || {
            let cli = request.agent_id;
            let Some((broker, binding)) = broker_and_binding else {
                used_legacy_bg.store(true, Ordering::SeqCst);
                let result =
                    run_personal_byo_turn(&client, &project_id, vm_known_running, &request);
                emit_legacy_turn_result(&tx, result, cli, provider_session_id);
                return;
            };

            let initial_ticket =
                match issue_exec_ticket_with_wake(&client, &project_id, vm_known_running) {
                    Ok(ticket) => ticket,
                    Err(err) if should_fallback_to_legacy_http(&err) => {
                        used_legacy_bg.store(true, Ordering::SeqCst);
                        let result = run_personal_byo_turn(&client, &project_id, true, &request);
                        emit_legacy_turn_result(&tx, result, cli, provider_session_id);
                        return;
                    }
                    Err(err) => {
                        let _ = tx.send_blocking(RemoteByoUpdate::Failed {
                            message: format_api_error(err),
                            partial_text: String::new(),
                            provider_session_id,
                        });
                        return;
                    }
                };

            let (proto, ticket_proto) = initial_ticket.subprotocols();
            let initial_socket = match broker.agent_exec_stream(
                &binding,
                &project_id,
                (&proto, &ticket_proto),
                &cancel_bg,
            ) {
                Ok(socket) => socket,
                Err(crate::cloud::auth::Error::Response(404 | 405 | 503, _, _)) => {
                    used_legacy_bg.store(true, Ordering::SeqCst);
                    let result = run_personal_byo_turn(&client, &project_id, true, &request);
                    emit_legacy_turn_result(&tx, result, cli, provider_session_id);
                    return;
                }
                Err(err) => {
                    crate::platform::diagnostics::note(
                        "[agent-compute] failed to open remote turn stream",
                        &[("project", &project_id), ("error", &format!("{err:?}"))],
                    );
                    let _ = tx.send_blocking(RemoteByoUpdate::Failed {
                        message: t("cloud.agentCompute.error.streamConnectFailed").to_owned(),
                        partial_text: String::new(),
                        provider_session_id,
                    });
                    return;
                }
            };

            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(err) => {
                    crate::platform::diagnostics::note(
                        "[agent-compute] failed to start local turn runtime",
                        &[("project", &project_id), ("error", &err.to_string())],
                    );
                    let _ = tx.send_blocking(RemoteByoUpdate::Failed {
                        message: t("cloud.agentCompute.error.localRuntimeFailed").to_owned(),
                        partial_text: String::new(),
                        provider_session_id,
                    });
                    return;
                }
            };

            let initial_slot = Rc::new(RefCell::new(Some(initial_socket)));
            let connector: RemoteExecConnector = {
                let broker = broker.clone();
                let binding = binding.clone();
                let client = client.clone();
                let project_id = project_id.clone();
                let cancel = cancel_bg.clone();
                Rc::new(move || {
                    if let Some(socket) = initial_slot.borrow_mut().take() {
                        let transport: Rc<dyn RemoteExecTransport> =
                            Rc::new(ScreenSocketExecTransport::new(socket));
                        return Box::pin(async move { Ok(transport) });
                    }
                    let broker = broker.clone();
                    let binding = binding.clone();
                    let client = client.clone();
                    let project_id = project_id.clone();
                    let cancel = cancel.clone();
                    Box::pin(async move {
                        let socket = tokio::task::spawn_blocking(move || {
                            let ticket = client
                                .issue_exec_ticket(&project_id)
                                .map_err(|e| AgentError::new(format_api_error(e)))?;
                            let (proto, ticket_proto) = ticket.subprotocols();
                            broker
                                .agent_exec_stream(
                                    &binding,
                                    &project_id,
                                    (&proto, &ticket_proto),
                                    &cancel,
                                )
                                .map_err(|e| {
                                    crate::platform::diagnostics::note(
                                        "[agent-compute] failed to reconnect remote turn stream",
                                        &[("project", &project_id), ("error", &format!("{e:?}"))],
                                    );
                                    AgentError::new(
                                        t("cloud.agentCompute.error.streamConnectFailed")
                                            .to_owned(),
                                    )
                                })
                        })
                        .await
                        .map_err(|e| {
                            crate::platform::diagnostics::note(
                                "[agent-compute] remote turn reconnect join error",
                                &[("error", &e.to_string())],
                            );
                            AgentError::new(
                                t("cloud.agentCompute.error.localRuntimeFailed").to_owned(),
                            )
                        })??;
                        Ok(Rc::new(ScreenSocketExecTransport::new(socket))
                            as Rc<dyn RemoteExecTransport>)
                    })
                })
            };

            let remote_request = RemoteByoTurnRequest {
                cli,
                prompt: request.prompt,
                model: request.model,
                effort: request
                    .reasoning_effort
                    .map(|e| reasoning_effort_as_str(e).to_owned()),
                provider_session_id,
            };
            let local = tokio::task::LocalSet::new();
            let tx_events = tx.clone();
            local.block_on(&rt, async move {
                let _ = run_remote_byo_turn_local(
                    remote_request,
                    connector,
                    RemoteProcessConfig::default(),
                    stop_rx,
                    move |update| {
                        let _ = tx_events.try_send(update);
                    },
                )
                .await;
            });
        });

    PersonalByoStreamHandle {
        updates: rx,
        stop_tx: Some(stop_tx),
        cancel,
        used_legacy_http,
    }
}

fn format_api_error(err: ServiceError) -> String {
    let raw = format!("{err:?}");
    let status_text = err
        .status_code()
        .map(|s| s.to_string())
        .unwrap_or_else(|| "-".to_owned());
    crate::platform::diagnostics::note(
        "[agent-compute] api error",
        &[
            ("status", &status_text),
            ("code", err.code().unwrap_or("-")),
            ("stage", err.stage().unwrap_or("-")),
            ("request_id", err.request_id().unwrap_or("-")),
            ("error", &raw),
        ],
    );
    let key = match err {
        ServiceError::Status(401) | ServiceError::Detailed { status: 401, .. } => {
            "cloud.agentCompute.error.signInCloudFirst"
        }
        ServiceError::Detailed { status, code, .. } => match code {
            Some("personal_agent_connection_unavailable") => {
                "cloud.agentCompute.error.startingOrReconnecting"
            }
            Some("workbench_connection_unavailable" | "workbench_connection_timeout") => {
                "cloud.agentCompute.error.connectionInterrupted"
            }
            Some("workbench_preparing") => "cloud.agentCompute.error.restarting",
            Some(
                "personal_agent_thin_executor_unsupported"
                | "personal_agent_host_unsupported"
                | "workbench_desktop_image_unavailable",
            ) => "cloud.agentCompute.error.runtimeUpdating",
            Some("personal_agent_control_failed") => "cloud.agentCompute.error.commandFailed",
            Some("personal_agent_not_running" | "personal_agent_not_provisioned") => {
                "cloud.agentCompute.error.paused"
            }
            Some("personal_agent_ownership_mismatch") => "cloud.agentCompute.error.accessDenied",
            _ if status == 503 => "cloud.agentCompute.error.temporarilyUnavailable",
            _ => "cloud.agentCompute.error.requestFailed",
        },
        ServiceError::Status(503) | ServiceError::Unavailable => {
            "cloud.agentCompute.error.temporarilyUnavailable"
        }
        ServiceError::Status(_) => "cloud.agentCompute.error.requestFailed",
        ServiceError::Invalid(_) => "cloud.agentCompute.error.unexpectedResponse",
        ServiceError::Unknown => "cloud.agentCompute.error.unknownOutcome",
        ServiceError::BillingDisabled => "cloud.agentCompute.error.billingDisabled",
        ServiceError::ProjectLimitReached => "cloud.agentCompute.error.projectLimitReached",
    };
    t(key).to_owned()
}

fn format_oauth_error(err: OAuthFlowError) -> String {
    match err {
        OAuthFlowError::Api(api) => format_api_error(api),
        other => {
            crate::platform::diagnostics::note(
                "[agent-compute] oauth error",
                &[("error", &format!("{other:?}"))],
            );
            let key = match other {
                OAuthFlowError::MissingAuthUrl => "cloud.agentCompute.error.authUrlMissing",
                OAuthFlowError::UnsupportedMode(_) => {
                    "cloud.agentCompute.error.authModeUnsupported"
                }
                OAuthFlowError::Relay(LoopbackRelayError::TimedOut) => {
                    "cloud.agentCompute.error.authTimedOut"
                }
                OAuthFlowError::Relay(LoopbackRelayError::BindFailed(_)) => {
                    "cloud.agentCompute.error.authPortBusy"
                }
                OAuthFlowError::Relay(LoopbackRelayError::Cancelled) => {
                    "cloud.agentCompute.error.authCancelled"
                }
                OAuthFlowError::Relay(LoopbackRelayError::MalformedRequest) => {
                    "cloud.agentCompute.error.authMalformedRedirect"
                }
                OAuthFlowError::Relay(LoopbackRelayError::Io(_)) => {
                    "cloud.agentCompute.error.authRelayFailed"
                }
                OAuthFlowError::BrowserOpen(_) => "cloud.agentCompute.error.browserOpenFailed",
                OAuthFlowError::DeviceFailed(_) => "cloud.agentCompute.error.deviceAuthFailed",
                OAuthFlowError::Api(_) => unreachable!(),
            };
            t(key).to_owned()
        }
    }
}

impl PersonalAgentStore {
    #[cfg(test)]
    pub fn set_client_factory(&mut self, factory: Option<ClientFactory>) {
        self.client_factory = factory;
    }

    #[cfg(test)]
    pub fn set_browser_opener(&mut self, opener: Option<BrowserOpener>) {
        self.browser_opener = opener;
    }

    fn client(&self, cx: &App) -> Option<Client> {
        #[cfg(test)]
        if let Some(factory) = &self.client_factory {
            return factory();
        }
        personal_agent_client(cx)
    }

    fn broker_and_binding(&self, cx: &App) -> Option<(Arc<Broker>, Binding)> {
        #[cfg(test)]
        if self.client_factory.is_some() {
            return None;
        }
        crate::features::cloud::account::broker_and_binding(cx)
    }

    /// Cancels in-flight OAuth listeners and drops all cached Personal Agent
    /// state (called when the user signs out or switches accounts).
    pub fn clear_all(&mut self, cx: &mut Context<Self>) {
        for project in self.projects.values_mut() {
            if let Some(active) = project.auth_in_flight.take() {
                active.cancel.cancel();
            }
        }
        self.projects.clear();
        cx.notify();
    }

    pub fn project(&self, project_id: &str) -> Option<&ProjectPersonalAgent> {
        self.projects.get(project_id)
    }

    pub fn selected_agent(&self, project_id: &str) -> Option<CliAgentId> {
        self.projects.get(project_id).and_then(|p| p.selected_agent)
    }

    pub fn active_selection(&self, project_id: &str) -> Option<PersonalAgentSelection> {
        self.projects
            .get(project_id)
            .and_then(ProjectPersonalAgent::active_selection)
    }

    pub fn is_cli_logged_in(&self, project_id: &str, cli: CliAgentId) -> bool {
        self.projects
            .get(project_id)
            .is_some_and(|p| p.is_cli_logged_in(cli))
    }

    /// Actionable notice shown when the user tries to send with a BYO CLI that
    /// is not yet installed, currently installing, or not yet signed in.
    pub fn readiness_notice(&self, project_id: &str, cli: CliAgentId) -> String {
        let agent_name = cli_label(cli).to_owned();
        match self.projects.get(project_id) {
            Some(project) if project.installing == Some(cli) => tf(
                "cloud.personalAgent.installing",
                &[
                    ("agent", Arg::Text(agent_name)),
                    ("elapsed", Arg::Text(String::new())),
                ],
            ),
            Some(project) if project.is_busy_loading() => tf(
                "cloud.personalAgent.startingVmNotice",
                &[("agent", Arg::Text(agent_name))],
            ),
            Some(project)
                if project
                    .discovered_cli(cli)
                    .is_some_and(|agent| !agent.installed) =>
            {
                tf(
                    "cloud.personalAgent.installRequiredNotice",
                    &[("agent", Arg::Text(agent_name))],
                )
            }
            Some(project)
                if project
                    .discovered_cli(cli)
                    .is_some_and(DiscoveredCloudCliAgent::is_auth_unknown) =>
            {
                tf(
                    "cloud.personalAgent.authUnknownNotice",
                    &[("agent", Arg::Text(agent_name))],
                )
            }
            _ => tf(
                "cloud.personalAgent.signInRequiredNotice",
                &[("agent", Arg::Text(agent_name))],
            ),
        }
    }

    pub fn is_vm_running(&self, project_id: &str) -> bool {
        self.projects
            .get(project_id)
            .is_some_and(ProjectPersonalAgent::is_vm_running)
    }

    /// Zero-allocation status check (`GET .../workbench/personal-agent`).
    /// If the VM is already running, kicks off CLI discovery automatically.
    pub fn probe_status(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let (should_probe, should_discover) = match self.projects.get(project_id) {
            Some(state) => {
                let probe = matches!(
                    state.vm_state,
                    PersonalVmState::Unchecked | PersonalVmState::Error(_)
                );
                let discover =
                    !probe && state.is_vm_running() && !state.discovered && !state.discovering;
                (probe, discover)
            }
            None => (true, false),
        };
        if should_discover {
            self.refresh_agents(project_id, cx);
            return;
        }
        if !should_probe {
            return;
        }
        let Some(client) = self.client(cx) else {
            return;
        };
        let state = self.projects.entry(project_id.to_owned()).or_default();
        state.vm_state = PersonalVmState::Checking;
        state.last_error = None;
        let project = project_id.to_owned();
        cx.notify();

        let project_bg = project.clone();
        let task = cx
            .background_executor()
            .spawn(async move { client.status(&project_bg) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                if !matches!(entry.vm_state, PersonalVmState::Checking) {
                    return;
                }
                let mut should_discover = false;
                let mut should_resume_wake = false;
                match result {
                    Ok(Some(wb)) if wb.is_running() => {
                        entry.vm_state = PersonalVmState::Running(wb);
                        should_discover = true;
                    }
                    Ok(Some(wb)) if wb.is_waking() => {
                        entry.vm_state = PersonalVmState::Idle;
                        should_resume_wake = true;
                    }
                    Ok(_) => {
                        entry.vm_state = PersonalVmState::Idle;
                    }
                    Err(err) if Client::is_route_missing(&err) => {
                        entry.vm_state = PersonalVmState::Unsupported;
                        entry.selected_agent = None;
                    }
                    Err(err) => {
                        entry.vm_state = PersonalVmState::Error(format_api_error(err));
                    }
                }
                if should_discover {
                    s.refresh_agents(&project, cx);
                } else if should_resume_wake {
                    s.ensure_ready(&project, cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Lazily wakes/provisions the caller's Personal Agent VM and discovers
    /// installed CLIs + models. Safe to call repeatedly (deduplicated).
    pub fn ensure_ready(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if let Some(entry) = self.projects.get(project_id) {
            if matches!(
                entry.vm_state,
                PersonalVmState::Unsupported | PersonalVmState::Waking
            ) {
                return;
            }
            if entry.is_vm_running() {
                if !entry.discovered && !entry.discovering {
                    self.refresh_agents(project_id, cx);
                }
                return;
            }
        }
        let Some(client) = self.client(cx) else {
            return;
        };
        let broker_and_binding = self.broker_and_binding(cx);
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.vm_state = PersonalVmState::Waking;
        entry.wake_started_at = Some(Instant::now());
        *entry.wake_phase.lock().unwrap() = Some("queued".into());
        entry.last_error = None;
        let phase_slot = entry.wake_phase.clone();
        let project = project_id.to_owned();
        cx.notify();
        self.start_busy_ticker(&project, cx);

        let project_bg = project.clone();
        let task = cx.background_executor().spawn(async move {
            let wb = open_and_wait_until_running_detailed(&client, &project_bg, |phase| {
                *phase_slot.lock().unwrap() = Some(phase.to_owned());
            })?;
            *phase_slot.lock().unwrap() = Some("discovering".into());
            let agents =
                discover_and_inspect_all(broker_and_binding.as_ref(), &client, &project_bg)
                    .map_err(WakeError::Api)?;
            Ok::<_, WakeError>((wb, agents))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                entry.discovering = false;
                entry.wake_started_at = None;
                *entry.wake_phase.lock().unwrap() = None;
                match result {
                    Ok((wb, agents)) => {
                        entry.vm_state = PersonalVmState::Running(wb);
                        entry.apply_discovered_agents(agents);
                        entry.last_error = None;
                        s.maybe_trigger_auto_install_or_update(&project, cx);
                    }
                    Err(WakeError::Api(err)) if Client::is_route_missing(&err) => {
                        entry.vm_state = PersonalVmState::Unsupported;
                        entry.selected_agent = None;
                    }
                    Err(err) => {
                        let msg = format_wake_error(err);
                        entry.vm_state = PersonalVmState::Error(msg.clone());
                        entry.last_error = Some(msg);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_busy_ticker(&self, project_id: &str, cx: &mut Context<Self>) {
        let project = project_id.to_owned();
        cx.spawn(async move |this, cx| {
            for _ in 0..420 {
                cx.background_executor()
                    .timer(Duration::from_secs(1))
                    .await;
                let keep_going = this
                    .update(cx, |s, cx| {
                        let busy = s
                            .projects
                            .get(&project)
                            .is_some_and(|e| e.is_busy_loading() || e.installing.is_some());
                        if busy {
                            cx.notify();
                        }
                        busy
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    /// Re-runs `discover_agents` + `inspect_agent` against an already running VM.
    pub fn refresh_agents(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if self.projects.get(project_id).is_some_and(|e| e.discovering) {
            return;
        }
        let Some(client) = self.client(cx) else {
            return;
        };
        let broker_and_binding = self.broker_and_binding(cx);
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.discovering = true;
        entry.last_error = None;
        let project = project_id.to_owned();
        cx.notify();

        let project_bg = project.clone();
        let task = cx.background_executor().spawn(async move {
            match discover_and_inspect_all(broker_and_binding.as_ref(), &client, &project_bg) {
                Ok(agents) => Ok((None, agents)),
                Err(ref err) if is_not_running_conflict(err) => {
                    let wb = open_and_wait_until_running_detailed(&client, &project_bg, |_| {})?;
                    let agents =
                        discover_and_inspect_all(broker_and_binding.as_ref(), &client, &project_bg)
                            .map_err(WakeError::Api)?;
                    Ok((Some(wb), agents))
                }
                Err(err) => Err(WakeError::Api(err)),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                entry.discovering = false;
                match result {
                    Ok((woken, agents)) => {
                        if let Some(wb) = woken {
                            entry.vm_state = PersonalVmState::Running(wb);
                        }
                        entry.apply_discovered_agents(agents);
                        entry.last_error = None;
                        s.maybe_trigger_auto_install_or_update(&project, cx);
                    }
                    Err(WakeError::Api(err)) if Client::is_route_missing(&err) => {
                        entry.vm_state = PersonalVmState::Unsupported;
                        entry.selected_agent = None;
                    }
                    Err(err) => {
                        let msg = format_wake_error(err);
                        if !entry.is_vm_running() {
                            entry.vm_state = PersonalVmState::Error(msg.clone());
                        }
                        entry.last_error = Some(msg);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Switches the active agent for `project_id`: `None` selects Hosted
    /// `Puppyone Agent`, `Some(cli)` selects a Personal BYO CLI and lazily
    /// wakes/discovers the Personal Agent VM if not ready yet.
    pub fn select_agent(
        &mut self,
        project_id: &str,
        agent: Option<CliAgentId>,
        cx: &mut Context<Self>,
    ) {
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.selected_agent = agent;
        entry.last_error = None;
        let needs_wake = agent.is_some()
            && !matches!(
                entry.vm_state,
                PersonalVmState::Running(_)
                    | PersonalVmState::Waking
                    | PersonalVmState::Unsupported
            );
        let needs_discover =
            agent.is_some() && entry.is_vm_running() && !entry.discovered && !entry.discovering;
        cx.notify();
        if needs_wake {
            self.ensure_ready(project_id, cx);
        } else if needs_discover {
            self.refresh_agents(project_id, cx);
        } else if agent.is_some() {
            self.maybe_trigger_auto_install_or_update(project_id, cx);
        }
    }

    /// Triggers a one-shot install when the user selects an uninstalled
    /// installable CLI, or a silent background reinstall when the selected
    /// CLI's `installed_version` differs from catalog `wanted_version` (never
    /// touching credential files inside `/home/node`).
    fn maybe_trigger_auto_install_or_update(
        &mut self,
        project_id: &str,
        cx: &mut Context<Self>,
    ) {
        if self.client(cx).is_none() {
            return;
        }
        let action = self.projects.get(project_id).and_then(|entry| {
            let cli = entry.selected_agent?;
            if entry.installing.is_some() || !entry.is_vm_running() {
                return None;
            }
            let discovered = entry.discovered_cli(cli)?;
            if !discovered.installable {
                return None;
            }
            if !discovered.installed && !entry.auto_installed.contains(&cli) {
                return Some((cli, false));
            }
            if discovered.needs_version_update() && !entry.auto_updated.contains(&cli) {
                return Some((cli, true));
            }
            None
        });
        let Some((cli, is_update)) = action else {
            return;
        };
        if let Some(entry) = self.projects.get_mut(project_id) {
            if is_update {
                entry.auto_updated.insert(cli);
            } else {
                entry.auto_installed.insert(cli);
            }
        }
        self.install_cli(project_id, cli, cx);
    }

    /// Selects a model or reasoning effort for the active BYO CLI in `project_id`.
    pub fn select_control(
        &mut self,
        project_id: &str,
        id: AgentSessionControlId,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let Some(cli) = self
            .projects
            .get(project_id)
            .and_then(|entry| entry.selected_agent)
        else {
            return;
        };
        self.select_control_for_cli(project_id, cli, id, value, cx);
    }

    /// Selects a model or reasoning effort for a specific pinned `cli` in
    /// `project_id`, even when another tab switched the project's global picker.
    pub fn select_control_for_cli(
        &mut self,
        project_id: &str,
        cli: CliAgentId,
        id: AgentSessionControlId,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        match id {
            AgentSessionControlId::Model => {
                entry.selected_models.insert(cli, value);
            }
            AgentSessionControlId::Effort => {
                if let Some(effort) = reasoning_effort_from_str(&value) {
                    entry.selected_efforts.insert(cli, effort);
                }
            }
            AgentSessionControlId::Mode => {}
        }
        cx.notify();
    }

    /// Starts browser PKCE OAuth for `cli` inside the caller's own Personal
    /// Agent VM via [`Self::start_oauth_login_with_method`].
    pub fn start_oauth_login(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        self.start_oauth_login_with_method(project_id, cli, CloudCliAuthMethod::Loopback, cx);
    }

    /// Starts an isolated cloud-VM OAuth login (`device_code` or `loopback` PKCE)
    /// for `cli` inside the caller's own Personal Agent VM.
    pub fn start_oauth_login_with_method(
        &mut self,
        project_id: &str,
        cli: CliAgentId,
        method: CloudCliAuthMethod,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client(cx) else {
            return;
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        if let Some(prev) = entry.auth_in_flight.take() {
            prev.cancel.cancel();
        }
        let cancel = Cancellation::default();
        let vm_running = entry.is_vm_running();
        entry.auth_in_flight = Some(ActiveOAuthFlow {
            cli,
            method,
            cancel: cancel.clone(),
            auth_url: None,
            user_code: None,
        });
        entry.last_error = None;
        let project = project_id.to_owned();
        cx.notify();

        #[cfg(test)]
        let browser_opener = self.browser_opener.clone();
        let project_bg = project.clone();
        let client_start = client.clone();
        let cancel_start = cancel.clone();
        let requested_method = match method {
            CloudCliAuthMethod::DeviceCode => Some(CloudCliAuthMethod::DeviceCode),
            CloudCliAuthMethod::Loopback => None,
        };
        let start_task = cx.background_executor().spawn(async move {
            let mut woken = if vm_running {
                None
            } else {
                Some(
                    open_and_wait_until_running(&client_start, &project_bg)
                        .map_err(OAuthFlowError::Api)?,
                )
            };
            if cancel_start.is_cancelled() {
                return Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled));
            }
            let start = match client_start.start_auth_with_method(&project_bg, cli, requested_method)
            {
                Ok(start) => start,
                Err(ref err) if is_not_running_conflict(err) => {
                    // The Personal Agent VM may have auto-paused since the client cached
                    // `Running`: transparently wake it and retry start_auth once.
                    let wb = open_and_wait_until_running(&client_start, &project_bg)
                        .map_err(OAuthFlowError::Api)?;
                    woken = Some(wb);
                    if cancel_start.is_cancelled() {
                        return Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled));
                    }
                    client_start
                        .start_auth_with_method(&project_bg, cli, requested_method)
                        .map_err(OAuthFlowError::Api)?
                }
                Err(err) => return Err(OAuthFlowError::Api(err)),
            };
            Ok((woken, start))
        });

        cx.spawn(async move |this, cx| {
            let start_result = start_task.await;
            let (woken, start) = match start_result {
                Ok(pair) => pair,
                Err(err) => {
                    let _ = this.update(cx, |s, cx| {
                        let entry = s.projects.entry(project.clone()).or_default();
                        if entry
                            .auth_in_flight
                            .as_ref()
                            .is_some_and(|active| active.cli == cli)
                        {
                            entry.auth_in_flight = None;
                        }
                        if !matches!(err, OAuthFlowError::Relay(LoopbackRelayError::Cancelled)) {
                            if matches!(&err, OAuthFlowError::Api(api) if is_not_running_conflict(api))
                            {
                                entry.vm_state = PersonalVmState::Idle;
                            }
                            entry.last_error = Some(format_oauth_error(err));
                        }
                        cx.notify();
                    });
                    return;
                }
            };

            let is_device_code = start.mode == "device_code"
                && start
                    .user_code
                    .as_deref()
                    .is_some_and(|c| !c.trim().is_empty());

            // Publish the live challenge (e.g. RFC 8628 one-time user_code & URL)
            // into UI state immediately and open the verification page.
            let mut browser_open_err: Option<String> = None;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                if let Some(wb) = woken.clone() {
                    entry.vm_state = PersonalVmState::Running(wb);
                }
                if let Some(active) = entry.auth_in_flight.as_mut()
                    && active.cli == cli
                {
                    active.auth_url = start.auth_url.clone();
                    active.user_code = start.user_code.clone();
                }
                if is_device_code {
                    if let Some(code) = start.user_code.as_deref().filter(|c| !c.trim().is_empty()) {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(code.to_owned()));
                    }
                    if let Some(url) = start.auth_url.as_deref().filter(|u| !u.trim().is_empty()) {
                        #[cfg(test)]
                        let opened = if let Some(opener) = &browser_opener {
                            opener(url)
                        } else {
                            crate::platform::desktop::open_url(url)
                        };
                        #[cfg(not(test))]
                        let opened = crate::platform::desktop::open_url(url);
                        if let Err(err) = opened {
                            browser_open_err = Some(err);
                        }
                    }
                }
                cx.notify();
            });

            if let Some(err) = browser_open_err {
                let _ = this.update(cx, |s, cx| {
                    let entry = s.projects.entry(project.clone()).or_default();
                    if entry
                        .auth_in_flight
                        .as_ref()
                        .is_some_and(|active| active.cli == cli)
                    {
                        entry.auth_in_flight = None;
                    }
                    entry.last_error = Some(format_oauth_error(OAuthFlowError::BrowserOpen(err)));
                    cx.notify();
                });
                return;
            }

            let project_finish = project.clone();
            let finish_task = cx.background_executor().spawn(async move {
                if is_device_code {
                    #[cfg(test)]
                    let poll_interval = Duration::from_millis(20);
                    #[cfg(not(test))]
                    let poll_interval = DEVICE_AUTH_POLL_INTERVAL;
                    let status = poll_device_code_auth(
                        &client,
                        &project_finish,
                        cli,
                        &start.session_id,
                        DEVICE_AUTH_TIMEOUT,
                        poll_interval,
                        &cancel,
                    )?;
                    return Ok::<bool, OAuthFlowError>(status.is_logged_in());
                }
                if start.callback_port.is_none() {
                    if let Some(url) = start.auth_url.as_deref().filter(|u| !u.trim().is_empty()) {
                        let _ = crate::platform::desktop::open_url(url);
                    }
                    return Err(OAuthFlowError::UnsupportedMode(start.mode));
                }
                let completed = complete_oauth_via_loopback(
                    &client,
                    &project_finish,
                    cli,
                    &start,
                    OAUTH_TIMEOUT,
                    &cancel,
                    move |url| {
                        #[cfg(test)]
                        if let Some(opener) = &browser_opener {
                            return opener(url);
                        }
                        crate::platform::desktop::open_url(url)
                    },
                )?;
                Ok::<bool, OAuthFlowError>(completed.is_logged_in())
            });

            let result = finish_task.await;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                let still_matching = entry
                    .auth_in_flight
                    .as_ref()
                    .is_some_and(|active| active.cli == cli);
                if still_matching {
                    entry.auth_in_flight = None;
                }
                match result {
                    Ok(logged_in) => {
                        if logged_in {
                            entry.last_error = None;
                            s.refresh_agents(&project, cx);
                            return;
                        }
                        entry.last_error = Some(
                            t("cloud.agentCompute.error.authStillLoggedOut").to_owned(),
                        );
                    }
                    Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled)) => {
                        // User explicitly cancelled; keep UI clean.
                    }
                    Err(err) => {
                        if matches!(&err, OAuthFlowError::Api(api) if is_not_running_conflict(api))
                        {
                            entry.vm_state = PersonalVmState::Idle;
                        }
                        entry.last_error = Some(format_oauth_error(err));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Cancels any in-flight OAuth listener or device-code poller for `project_id`.
    pub fn cancel_oauth_login(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if let Some(entry) = self.projects.get_mut(project_id)
            && let Some(active) = entry.auth_in_flight.take()
        {
            active.cancel.cancel();
            cx.notify();
        }
    }

    /// Signs out and removes stored credentials for `cli` strictly inside the
    /// caller's Personal Agent VM (never touches the user's local machine).
    pub fn logout_cli(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else {
            return;
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        if entry.logging_out == Some(cli) {
            return;
        }
        if let Some(active) = entry.auth_in_flight.take() {
            active.cancel.cancel();
        }
        entry.logging_out = Some(cli);
        entry.last_error = None;
        let project = project_id.to_owned();
        cx.notify();

        let project_bg = project.clone();
        let task = cx
            .background_executor()
            .spawn(async move { client.logout_agent(&project_bg, cli) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                if entry.logging_out == Some(cli) {
                    entry.logging_out = None;
                }
                match result {
                    Ok(done) if done.is_logged_out() => {
                        entry.last_error = None;
                        entry.selected_models.remove(&cli);
                        if let Some(agent) = entry
                            .agents
                            .iter_mut()
                            .find(|a| a.id == cli.as_str())
                        {
                            agent.auth_state = if done.auth_state.is_empty() {
                                "needs_auth".to_owned()
                            } else {
                                done.auth_state
                            };
                            agent.account = None;
                            agent.models.clear();
                        }
                    }
                    Ok(_) => {
                        entry.last_error =
                            Some(t("cloud.agentCompute.error.logoutStillSignedIn").to_owned());
                    }
                    Err(err) => {
                        entry.last_error = Some(format_api_error(err));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Installs an allowlisted Tier-2 CLI (e.g. `pi`) into `/home/node/.local`
    /// inside the caller's Personal Agent VM.
    pub fn install_cli(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else {
            return;
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        if entry.installing.is_some() {
            return;
        }
        entry.installing = Some(cli);
        entry.install_started_at = Some(Instant::now());
        entry.last_error = None;
        let project = project_id.to_owned();
        cx.notify();
        self.start_busy_ticker(&project, cx);

        let project_bg = project.clone();
        let task = cx.background_executor().spawn(async move {
            match client.install_agent(&project_bg, cli) {
                Ok(agent) => Ok((None, agent)),
                Err(ref err) if is_not_running_conflict(err) => {
                    let wb = open_and_wait_until_running_detailed(&client, &project_bg, |_| {})?;
                    let agent = client
                        .install_agent(&project_bg, cli)
                        .map_err(WakeError::Api)?;
                    Ok((Some(wb), agent))
                }
                Err(err) => Err(WakeError::Api(err)),
            }
        });

        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                entry.installing = None;
                entry.install_started_at = None;
                match result {
                    Ok((woken, installed_agent)) => {
                        if let Some(wb) = woken {
                            entry.vm_state = PersonalVmState::Running(wb);
                        }
                        if let Some(existing) = entry
                            .agents
                            .iter_mut()
                            .find(|a| a.id == installed_agent.id)
                        {
                            *existing = installed_agent;
                        } else {
                            entry.agents.push(installed_agent);
                        }
                        entry.discovered = true;
                        entry.last_error = None;
                        s.refresh_agents(&project, cx);
                        return;
                    }
                    Err(err) => {
                        if matches!(&err, WakeError::Api(api) if is_not_running_conflict(api)) {
                            entry.vm_state = PersonalVmState::Idle;
                        }
                        entry.last_error = Some(format_wake_error(err));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Records a discovered/inspected snapshot (also useful in tests).
    #[cfg(test)]
    pub fn seed_for_test(
        &mut self,
        project_id: &str,
        wb: PersonalAgentWorkbench,
        agents: Vec<DiscoveredCloudCliAgent>,
        cx: &mut Context<Self>,
    ) {
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.vm_state = PersonalVmState::Running(wb);
        entry.apply_discovered_agents(agents);
        cx.notify();
    }
}

impl ProjectPersonalAgent {
    fn apply_discovered_agents(&mut self, agents: Vec<DiscoveredCloudCliAgent>) {
        self.inspected.clear();
        for agent in &agents {
            if let Some(cli) = cloud_byo_agent_from_installation_id(&agent.id) {
                if !agent.models.is_empty() {
                    self.inspected.insert(cli);
                }
                if agent.is_logged_in() {
                    let still_valid = self
                        .selected_models
                        .get(&cli)
                        .is_some_and(|id| agent.models.iter().any(|m| &m.id == id));
                    if !still_valid {
                        if let Some(preferred) = agent
                            .models
                            .iter()
                            .find(|m| m.is_default)
                            .or_else(|| agent.models.first())
                        {
                            self.selected_models.insert(cli, preferred.id.clone());
                        } else {
                            self.selected_models.remove(&cli);
                        }
                    }
                }
            }
        }
        self.agents = agents;
        self.discovered = true;
    }
}

// ---------------------------------------------------------------------------
// Shared Cloud Computer Model Picker Builders (Launcher + Active Cloud Chat)
// ---------------------------------------------------------------------------

/// Visible agent installations for a Cloud Computer's model picker:
/// Hosted `Puppyone Agent` first, followed by Personal BYO CLIs unless the
/// server explicitly reported `Unsupported` (404/405).
pub fn cloud_visible_installations(
    store: &PersonalAgentStore,
    project_id: &str,
) -> Vec<Installation> {
    let mut list = vec![hosted_installation()];
    let project = store.project(project_id);
    if matches!(
        project.map(|p| &p.vm_state),
        Some(PersonalVmState::Unsupported)
    ) {
        return list;
    }
    let mut seen: HashSet<CliAgentId> = HashSet::new();
    for &cli in DEFAULT_CLOUD_BYO_AGENTS {
        seen.insert(cli);
        list.push(cloud_byo_installation(cli));
    }
    if let Some(project) = project {
        for agent in &project.agents {
            if let Some(cli) = cloud_byo_agent_from_installation_id(&agent.id)
                && (agent.installed || agent.installable)
                && seen.insert(cli)
            {
                list.push(cloud_byo_installation(cli));
            }
        }
    }
    list
}

/// Active installation for a Cloud Computer's composer (`Puppyone Agent` by
/// default, or the chosen Personal BYO CLI).
pub fn cloud_active_installation(store: &PersonalAgentStore, project_id: &str) -> Installation {
    match store.selected_agent(project_id) {
        Some(cli) => cloud_byo_installation(cli),
        None => hosted_installation(),
    }
}

/// Composer trigger summary `(icon_key, label, secondary_effort_or_hint)` for
/// a Cloud Computer.
pub fn cloud_trigger_summary(
    store: &PersonalAgentStore,
    project_id: &str,
) -> (Option<&'static str>, String, Option<String>) {
    let Some(cli) = store.selected_agent(project_id) else {
        let hosted = hosted_installation();
        return (Some(hosted.runtime.icon_key()), hosted.label, None);
    };
    let icon = Some(cli_icon_key(cli));
    let fallback = cli_label(cli);
    let Some(project) = store.project(project_id) else {
        return (icon, fallback.to_owned(), None);
    };
    let controls = project.controls_for(cli);
    if !controls.is_empty() {
        let (label, effort) = session_menu::trigger_summary(&controls, fallback);
        return (icon, label, effort);
    }
    let hint = if project.installing == Some(cli) {
        Some(t("cloud.personalAgent.installingChip").to_owned())
    } else if matches!(project.vm_state, PersonalVmState::Waking) {
        Some(t("cloud.personalAgent.startingVmChip").to_owned())
    } else if matches!(project.vm_state, PersonalVmState::Checking) || project.discovering {
        Some(t("cloud.personalAgent.checkingChip").to_owned())
    } else if project.discovered_cli(cli).is_some_and(|a| !a.installed) {
        Some(t("cloud.personalAgent.notInstalledChip").to_owned())
    } else if project
        .discovered_cli(cli)
        .is_some_and(DiscoveredCloudCliAgent::is_auth_unknown)
    {
        Some(t("cloud.personalAgent.checkingChip").to_owned())
    } else if project
        .discovered_cli(cli)
        .is_some_and(|a| a.installed && !a.is_logged_in())
    {
        Some(t("cloud.personalAgent.signInChip").to_owned())
    } else {
        None
    };
    (icon, fallback.to_owned(), hint)
}

/// Composer trigger summary `(icon_key, label, secondary_effort_or_hint)` for
/// a pinned Personal BYO conversation (reflecting its own saved `cli`/`model`/
/// `effort` at `0ms` even after restart before the VM is probed).
pub fn cloud_pinned_byo_trigger_summary(
    store: &PersonalAgentStore,
    project_id: &str,
    cli: CliAgentId,
    saved_model: Option<&str>,
    saved_effort: Option<ReasoningEffort>,
) -> (Option<&'static str>, String, Option<String>) {
    let icon = Some(cli_icon_key(cli));
    let fallback = cli_label(cli);
    if let Some(project) = store.project(project_id) {
        let controls = project.controls_for_with_selection(cli, saved_model, saved_effort);
        if !controls.is_empty() {
            let (label, effort) = session_menu::trigger_summary(&controls, fallback);
            return (icon, label, effort);
        }
        let hint = if project.installing == Some(cli) {
            Some(t("cloud.personalAgent.installingChip").to_owned())
        } else if matches!(project.vm_state, PersonalVmState::Waking) {
            Some(t("cloud.personalAgent.startingVmChip").to_owned())
        } else if matches!(project.vm_state, PersonalVmState::Checking) || project.discovering {
            Some(t("cloud.personalAgent.checkingChip").to_owned())
        } else if project.discovered_cli(cli).is_some_and(|a| !a.installed) {
            Some(t("cloud.personalAgent.notInstalledChip").to_owned())
        } else if project
            .discovered_cli(cli)
            .is_some_and(DiscoveredCloudCliAgent::is_auth_unknown)
        {
            Some(t("cloud.personalAgent.checkingChip").to_owned())
        } else if project
            .discovered_cli(cli)
            .is_some_and(|a| a.installed && !a.is_logged_in())
        {
            Some(t("cloud.personalAgent.signInChip").to_owned())
        } else {
            saved_effort.map(|e| {
                crate::features::chat_session::effort_label(reasoning_effort_as_str(e))
            })
        };
        let label = saved_model
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(session_menu::clean_model_label)
            .unwrap_or_else(|| fallback.to_owned());
        return (icon, label, hint);
    }
    let label = saved_model
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(session_menu::clean_model_label)
        .unwrap_or_else(|| fallback.to_owned());
    let effort = saved_effort
        .map(|e| crate::features::chat_session::effort_label(reasoning_effort_as_str(e)));
    (icon, label, effort)
}

/// Builds a conversation-scoped [`SessionMenu`] for a started/restored Personal
/// BYO chat: keeps the conversation pinned to `cli` (no agent switching rail,
/// matching `This Mac`), while letting the user switch Model and Reasoning
/// Effort and inspecting auth/VM status.
#[allow(clippy::too_many_arguments)]
pub fn cloud_pinned_byo_session_menu(
    prefix: &'static str,
    project_id: String,
    cli: CliAgentId,
    saved_model: Option<String>,
    saved_effort: Option<ReasoningEffort>,
    store_entity: Entity<PersonalAgentStore>,
    query: Option<Entity<TextInput>>,
    disabled: bool,
    on_session_control: session_menu::ChooseControl,
    cx: &mut App,
) -> SessionMenu {
    let store = store_entity.read(cx);
    let project_snapshot = store.project(&project_id).cloned().unwrap_or_default();
    let controls = project_snapshot.controls_for_with_selection(
        cli,
        saved_model.as_deref(),
        saved_effort,
    );
    let notice =
        build_cloud_menu_notice(&project_id, Some(cli), &project_snapshot, &store_entity);

    let store_for_control = store_entity.clone();
    let project_for_control = project_id;
    let on_control: session_menu::ChooseControl = Rc::new(move |id, value, window, cx| {
        store_for_control.update(cx, |s, cx| {
            s.select_control_for_cli(&project_for_control, cli, id, value.clone(), cx)
        });
        on_session_control(id, value, window, cx);
    });

    SessionMenu {
        prefix,
        agents: Vec::new(),
        current_agent: Some(cloud_byo_installation_id(cli).to_owned()),
        on_agent: None,
        models_caption: Some(cli_label(cli).into()),
        controls,
        loading: project_snapshot.is_busy_loading(),
        query,
        show_mode: false,
        on_control,
        disabled,
        notice,
    }
}

/// Builds the complete [`SessionMenu`] for a Cloud Computer (shared between the
/// L1 Hero Composer and active [`crate::features::chat_session::UnifiedChatConversation`]s).
#[allow(clippy::too_many_arguments)]
pub fn cloud_session_menu(
    prefix: &'static str,
    project_id: String,
    store_entity: Entity<PersonalAgentStore>,
    query: Option<Entity<TextInput>>,
    disabled: bool,
    mut row_focus: impl FnMut(&'static str, &mut App) -> Option<FocusHandle>,
    cx: &mut App,
) -> SessionMenu {
    let store = store_entity.read(cx);
    let visible = cloud_visible_installations(store, &project_id);
    let active = cloud_active_installation(store, &project_id);
    let selected_cli = store.selected_agent(&project_id);
    let project_snapshot = store.project(&project_id).cloned().unwrap_or_default();

    let agents: Vec<AgentChoice> = visible
        .iter()
        .map(|inst| AgentChoice {
            id: inst.id.to_owned(),
            label: inst.label.clone().into(),
            icon_key: inst.runtime.icon_key().to_owned(),
            available: true,
            focus: row_focus(inst.id, cx),
        })
        .collect();

    let controls = selected_cli
        .map(|cli| project_snapshot.controls_for(cli))
        .unwrap_or_default();

    let notice =
        build_cloud_menu_notice(&project_id, selected_cli, &project_snapshot, &store_entity);

    let store_for_agent = store_entity.clone();
    let project_for_agent = project_id.clone();
    let query_for_agent = query.clone();
    let on_agent: session_menu::ChooseAgent = Rc::new(move |id, _, cx| {
        let cli = cloud_byo_agent_from_installation_id(&id);
        store_for_agent.update(cx, |s, cx| s.select_agent(&project_for_agent, cli, cx));
        if let Some(q) = query_for_agent.as_ref() {
            q.update(cx, |input, cx| input.clear(cx));
        }
    });

    let store_for_control = store_entity.clone();
    let project_for_control = project_id;
    let on_control: session_menu::ChooseControl = Rc::new(move |id, value, _, cx| {
        store_for_control.update(cx, |s, cx| {
            s.select_control(&project_for_control, id, value, cx)
        });
    });

    SessionMenu {
        prefix,
        agents,
        current_agent: Some(active.id.to_owned()),
        on_agent: Some(on_agent),
        models_caption: None,
        controls,
        loading: selected_cli.is_some() && project_snapshot.is_busy_loading(),
        query,
        show_mode: false,
        on_control,
        disabled,
        notice,
    }
}

fn build_cloud_menu_notice(
    project_id: &str,
    selected_cli: Option<CliAgentId>,
    project: &ProjectPersonalAgent,
    store_entity: &Entity<PersonalAgentStore>,
) -> Option<SessionMenuNotice> {
    let Some(cli) = selected_cli else {
        // Hosted Cloud Agent: show subtle "Managed cloud" pill and fall through
        // to the standard "Default ✓" row.
        return Some(SessionMenuNotice {
            badge: Some(t("cloud.personalAgent.managedCloud").into()),
            selector: "cloud-hosted-notice",
            ..Default::default()
        });
    };

    let badge = Some(t("cloud.personalAgent.personalQuota").into());
    let agent_name = cli_label(cli);
    let prefers_device_code = cli == CliAgentId::Codex
        || project
            .discovered_cli(cli)
            .is_some_and(DiscoveredCloudCliAgent::supports_device_code);

    // 1. OAuth sign-in currently waiting on device-code confirmation or browser redirect.
    if let Some(active) = project
        .auth_in_flight
        .as_ref()
        .filter(|active| active.cli == cli)
    {
        let store = store_entity.clone();
        let pid = project_id.to_owned();
        if let Some(code) = active.user_code.as_deref().filter(|c| !c.trim().is_empty()) {
            let verify_url = active.auth_url.clone();
            return Some(SessionMenuNotice {
                badge,
                message: t("cloud.personalAgent.waitingDeviceCode").into(),
                code_display: Some(code.to_owned().into()),
                action_label: verify_url
                    .as_ref()
                    .map(|_| t("cloud.personalAgent.openVerifyPage").into()),
                on_action: verify_url.map(|url| -> Rc<dyn Fn(&mut Window, &mut App)> {
                    Rc::new(move |_, _| {
                        let _ = crate::platform::desktop::open_url(&url);
                    })
                }),
                secondary_action_label: Some(t("cloud.personalAgent.cancelAuth").into()),
                on_secondary_action: Some(Rc::new(move |_, cx| {
                    store.update(cx, |s, cx| s.cancel_oauth_login(&pid, cx));
                })),
                loading: true,
                selector: "cloud-byo-auth-device-code",
                ..Default::default()
            });
        }
        return Some(SessionMenuNotice {
            badge,
            message: t("cloud.personalAgent.waitingAuth").into(),
            action_label: Some(t("cloud.personalAgent.cancelAuth").into()),
            on_action: Some(Rc::new(move |_, cx| {
                store.update(cx, |s, cx| s.cancel_oauth_login(&pid, cx));
            })),
            loading: true,
            selector: "cloud-byo-auth-waiting",
            ..Default::default()
        });
    }

    // 1b. Signing out of the Cloud VM.
    if project.logging_out == Some(cli) {
        return Some(SessionMenuNotice {
            badge,
            message: tf(
                "cloud.personalAgent.signingOut",
                &[("agent", Arg::Text(agent_name.to_owned()))],
            )
            .into(),
            loading: true,
            selector: "cloud-byo-signing-out",
            ..Default::default()
        });
    }

    // 2. BYO CLI currently installing on demand.
    if project.installing == Some(cli) {
        let elapsed_suffix = project
            .install_started_at
            .map(|s| s.elapsed().as_secs())
            .filter(|&secs| secs > 0)
            .map(|secs| format!(" ({secs}s)"))
            .unwrap_or_default();
        return Some(SessionMenuNotice {
            badge,
            message: tf(
                "cloud.personalAgent.installing",
                &[
                    ("agent", Arg::Text(agent_name.to_owned())),
                    ("elapsed", Arg::Text(elapsed_suffix)),
                ],
            )
            .into(),
            loading: true,
            selector: "cloud-byo-installing",
            ..Default::default()
        });
    }

    // 3. VM waking / checking / discovering CLIs.
    if project.is_busy_loading() {
        let raw_phase = project.wake_phase.lock().unwrap().clone();
        let message = match &project.vm_state {
            PersonalVmState::Waking if raw_phase.as_deref() == Some("discovering") => tf(
                "cloud.personalAgent.discovering",
                &[("agent", Arg::Text(agent_name.to_owned()))],
            ),
            PersonalVmState::Waking => {
                let phase_key = match raw_phase.as_deref() {
                    Some("allocating") => "cloud.personalAgent.wakingPhase.allocating",
                    Some("connecting" | "initializing" | "resuming") => {
                        "cloud.personalAgent.wakingPhase.mounting"
                    }
                    Some("checking_files" | "ready") => "cloud.personalAgent.wakingPhase.verifying",
                    _ => "cloud.personalAgent.wakingPhase.queueing",
                };
                let elapsed = project
                    .wake_started_at
                    .map(|s| s.elapsed().as_secs())
                    .filter(|&secs| secs > 0)
                    .map(|secs| format!(" · {secs}s"))
                    .unwrap_or_default();
                let phase_label = format!("{}{elapsed}", t(phase_key));
                tf(
                    "cloud.personalAgent.waking",
                    &[
                        ("phase", Arg::Text(phase_label)),
                        ("agent", Arg::Text(agent_name.to_owned())),
                    ],
                )
            }
            PersonalVmState::Checking => t("cloud.personalAgent.checking").to_owned(),
            _ => tf(
                "cloud.personalAgent.discovering",
                &[("agent", Arg::Text(agent_name.to_owned()))],
            ),
        };
        return Some(SessionMenuNotice {
            badge,
            message: message.into(),
            loading: true,
            selector: "cloud-byo-loading",
            ..Default::default()
        });
    }

    // 4. Error from VM wake / discovery / OAuth.
    if let Some(error) = project
        .last_error
        .as_deref()
        .or_else(|| match &project.vm_state {
            PersonalVmState::Error(msg) => Some(msg.as_str()),
            _ => None,
        })
    {
        let store = store_entity.clone();
        let pid = project_id.to_owned();
        let retry_sign_in = project
            .discovered_cli(cli)
            .is_some_and(DiscoveredCloudCliAgent::needs_auth);
        let (secondary_label, on_secondary) = if retry_sign_in && prefers_device_code {
            let store_fb = store_entity.clone();
            let pid_fb = project_id.to_owned();
            (
                Some(t("cloud.personalAgent.signInBrowserFallbackButton").into()),
                Some(Rc::new(move |_: &mut Window, cx: &mut App| {
                    store_fb.update(cx, |s, cx| {
                        s.start_oauth_login_with_method(
                            &pid_fb,
                            cli,
                            CloudCliAuthMethod::Loopback,
                            cx,
                        );
                    });
                }) as Rc<dyn Fn(&mut Window, &mut App)>),
            )
        } else {
            (None, None)
        };
        return Some(SessionMenuNotice {
            badge,
            message: error.to_owned().into(),
            action_label: Some(
                t(if retry_sign_in {
                    if prefers_device_code {
                        "cloud.personalAgent.signInDeviceButton"
                    } else {
                        "cloud.personalAgent.signInButton"
                    }
                } else {
                    "cloud.personalAgent.retry"
                })
                .into(),
            ),
            on_action: Some(Rc::new(move |_, cx| {
                store.update(cx, |s, cx| {
                    if retry_sign_in {
                        let method = if prefers_device_code {
                            CloudCliAuthMethod::DeviceCode
                        } else {
                            CloudCliAuthMethod::Loopback
                        };
                        s.start_oauth_login_with_method(&pid, cli, method, cx);
                    } else {
                        s.ensure_ready(&pid, cx);
                    }
                });
            })),
            secondary_action_label: secondary_label,
            on_secondary_action: on_secondary,
            is_error: true,
            selector: "cloud-byo-error",
            ..Default::default()
        });
    }

    // 5. Discovered CLI states.
    if let Some(discovered) = project.discovered_cli(cli) {
        if !discovered.installed {
            let store = store_entity.clone();
            let pid = project_id.to_owned();
            return Some(SessionMenuNotice {
                badge,
                message: tf(
                    "cloud.personalAgent.notInstalledHint",
                    &[("agent", Arg::Text(agent_name.to_owned()))],
                )
                .into(),
                action_label: discovered.installable.then(|| {
                    tf(
                        "cloud.personalAgent.installButton",
                        &[("agent", Arg::Text(agent_name.to_owned()))],
                    )
                    .into()
                }),
                on_action: discovered
                    .installable
                    .then(|| -> Rc<dyn Fn(&mut Window, &mut App)> {
                        Rc::new(move |_: &mut Window, cx: &mut App| {
                            store.update(cx, |s, cx| s.install_cli(&pid, cli, cx));
                        })
                    }),
                selector: "cloud-byo-not-installed",
                ..Default::default()
            });
        }

        if discovered.is_auth_unknown() {
            let store = store_entity.clone();
            let pid = project_id.to_owned();
            return Some(SessionMenuNotice {
                badge,
                message: tf(
                    "cloud.personalAgent.authUnknownHint",
                    &[("agent", Arg::Text(agent_name.to_owned()))],
                )
                .into(),
                action_label: Some(t("cloud.personalAgent.retry").into()),
                on_action: Some(Rc::new(move |_, cx| {
                    store.update(cx, |s, cx| s.refresh_agents(&pid, cx));
                })),
                loading: true,
                selector: "cloud-byo-auth-unknown",
                ..Default::default()
            });
        }

        if !discovered.is_logged_in() {
            let store = store_entity.clone();
            let pid = project_id.to_owned();
            let hint_key = if discovered.is_expired() {
                "cloud.personalAgent.expiredHint"
            } else {
                "cloud.personalAgent.signInHint"
            };
            let (primary_label, primary_method, secondary_label, on_secondary) =
                if prefers_device_code {
                    let store_fb = store_entity.clone();
                    let pid_fb = project_id.to_owned();
                    (
                        t("cloud.personalAgent.signInDeviceButton"),
                        CloudCliAuthMethod::DeviceCode,
                        Some(t("cloud.personalAgent.signInBrowserFallbackButton").into()),
                        Some(Rc::new(move |_: &mut Window, cx: &mut App| {
                            store_fb.update(cx, |s, cx| {
                                s.start_oauth_login_with_method(
                                    &pid_fb,
                                    cli,
                                    CloudCliAuthMethod::Loopback,
                                    cx,
                                );
                            });
                        }) as Rc<dyn Fn(&mut Window, &mut App)>),
                    )
                } else {
                    (
                        t("cloud.personalAgent.signInButton"),
                        CloudCliAuthMethod::Loopback,
                        None,
                        None,
                    )
                };
            return Some(SessionMenuNotice {
                badge,
                message: tf(hint_key, &[("agent", Arg::Text(agent_name.to_owned()))]).into(),
                action_label: Some(primary_label.into()),
                on_action: Some(Rc::new(move |_, cx| {
                    store.update(cx, |s, cx| {
                        s.start_oauth_login_with_method(&pid, cli, primary_method, cx);
                    });
                })),
                secondary_action_label: secondary_label,
                on_secondary_action: on_secondary,
                is_error: discovered.is_expired(),
                selector: if discovered.is_expired() {
                    "cloud-byo-expired"
                } else {
                    "cloud-byo-sign-in"
                },
                ..Default::default()
            });
        }

        if discovered.models.is_empty() {
            let store = store_entity.clone();
            let pid = project_id.to_owned();
            let store_out = store_entity.clone();
            let pid_out = project_id.to_owned();
            return Some(SessionMenuNotice {
                badge,
                message: tf(
                    "cloud.agentCompute.error.noModelsLoaded",
                    &[("agent", Arg::Text(agent_name.to_owned()))],
                )
                .into(),
                action_label: Some(t("cloud.personalAgent.retry").into()),
                on_action: Some(Rc::new(move |_, cx| {
                    store.update(cx, |s, cx| s.refresh_agents(&pid, cx));
                })),
                secondary_action_label: Some(t("cloud.personalAgent.signOut").into()),
                on_secondary_action: Some(Rc::new(move |_, cx| {
                    store_out.update(cx, |s, cx| s.logout_cli(&pid_out, cli, cx));
                })),
                selector: "cloud-byo-models-empty",
                ..Default::default()
            });
        }

        // Logged in! Show the flat model list + reasoning slider, with a quiet
        // footer displaying the isolated Cloud VM account & Sign-out button.
        let store_out = store_entity.clone();
        let pid_out = project_id.to_owned();
        let footer_account: SharedString = discovered
            .account
            .as_ref()
            .map(|a| a.label.trim())
            .filter(|l| !l.is_empty())
            .map(|l| format!("Cloud VM · {l}"))
            .unwrap_or_else(|| t("cloud.personalAgent.cloudAccountFallback").to_owned())
            .into();
        return Some(SessionMenuNotice {
            badge,
            footer_account: Some(footer_account),
            footer_action_label: Some(t("cloud.personalAgent.signOut").into()),
            on_footer_action: Some(Rc::new(move |_, cx| {
                store_out.update(cx, |s, cx| s.logout_cli(&pid_out, cli, cx));
            })),
            selector: "cloud-byo-ready",
            ..Default::default()
        });
    }

    // 6. Idle / not yet discovered: offer Sign in / wake button.
    let store = store_entity.clone();
    let pid = project_id.to_owned();
    let primary_method = if prefers_device_code {
        CloudCliAuthMethod::DeviceCode
    } else {
        CloudCliAuthMethod::Loopback
    };
    let primary_label = if prefers_device_code {
        t("cloud.personalAgent.signInDeviceButton")
    } else {
        t("cloud.personalAgent.signInButton")
    };
    Some(SessionMenuNotice {
        badge,
        message: tf(
            "cloud.personalAgent.signInHint",
            &[("agent", Arg::Text(agent_name.to_owned()))],
        )
        .into(),
        action_label: Some(primary_label.into()),
        on_action: Some(Rc::new(move |_, cx| {
            store.update(cx, |s, cx| {
                s.start_oauth_login_with_method(&pid, cli, primary_method, cx);
            });
        })),
        selector: "cloud-byo-idle",
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------
// Cloud CLI Two-Step Setup Card (Step 3)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupInstallStep {
    Done,
    InProgress { elapsed_secs: Option<u64> },
    Failed { message: String },
    Pending,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupAuthStep {
    WaitingForInstall,
    ReadyToSignIn {
        prefers_device_code: bool,
        expired: bool,
        error: Option<String>,
    },
    DeviceCode {
        code: String,
        verify_url: Option<String>,
    },
    WaitingBrowser,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloudSetupCardModel {
    CheckingStatus {
        cli: CliAgentId,
        agent_name: String,
        unknown_status: bool,
    },
    TwoStep {
        cli: CliAgentId,
        agent_name: String,
        version_hint: Option<String>,
        install: SetupInstallStep,
        auth: SetupAuthStep,
    },
}

/// Returns `true` when the selected Cloud CLI is still being prepared (not
/// installed, installing, checking, unknown, or not signed in) and should lock
/// the chat composer until ready.
pub fn is_cloud_setup_blocking_input(project_id: &str, cx: &App) -> bool {
    cx.try_global::<GlobalPersonalAgent>()
        .is_some_and(|g| cloud_setup_card_model(g.0.read(cx), project_id).is_some())
}

/// Projects the active Cloud CLI's setup state into a pure two-step (or
/// checking-status) view model. Returns `None` once the CLI is signed in or
/// when Hosted `Puppyone Agent` is active.
pub fn cloud_setup_card_model(
    store: &PersonalAgentStore,
    project_id: &str,
) -> Option<CloudSetupCardModel> {
    let cli = store.selected_agent(project_id)?;
    let project = store.project(project_id)?;
    if matches!(project.vm_state, PersonalVmState::Unsupported) {
        return None;
    }
    if project.is_cli_logged_in(cli) {
        return None;
    }
    let agent_name = cli_label(cli).to_owned();
    let discovered = project.discovered_cli(cli);
    let version_hint = discovered
        .and_then(|d| d.wanted_version.as_deref().or(d.installed_version.as_deref()))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned);

    // 1. Unknown auth status -> "正在检查…" + Retry (NEVER prompts login).
    if discovered.is_some_and(DiscoveredCloudCliAgent::is_auth_unknown) {
        return Some(CloudSetupCardModel::CheckingStatus {
            cli,
            agent_name,
            unknown_status: true,
        });
    }

    // 2. VM waking / checking / discovering before CLI state is known.
    if project.is_busy_loading() && project.installing != Some(cli) && project.auth_in_flight.is_none()
    {
        return Some(CloudSetupCardModel::CheckingStatus {
            cli,
            agent_name,
            unknown_status: false,
        });
    }

    let prefers_device_code = cli == CliAgentId::Codex
        || discovered.is_some_and(DiscoveredCloudCliAgent::supports_device_code);

    // 3. Step 1: install state.
    let installed = discovered.is_some_and(|d| d.installed);
    let install = if project.installing == Some(cli) {
        let elapsed_secs = project
            .install_started_at
            .map(|s| s.elapsed().as_secs())
            .filter(|&secs| secs > 0);
        SetupInstallStep::InProgress { elapsed_secs }
    } else if installed {
        SetupInstallStep::Done
    } else if let Some(err) = project
        .last_error
        .as_deref()
        .or_else(|| match &project.vm_state {
            PersonalVmState::Error(msg) => Some(msg.as_str()),
            _ => None,
        })
    {
        SetupInstallStep::Failed {
            message: err.to_owned(),
        }
    } else {
        SetupInstallStep::Pending
    };

    // 4. Step 2: auth state (automatically activates once Step 1 is Done).
    let auth = if !matches!(install, SetupInstallStep::Done) {
        SetupAuthStep::WaitingForInstall
    } else if let Some(active) = project
        .auth_in_flight
        .as_ref()
        .filter(|active| active.cli == cli)
    {
        if let Some(code) = active
            .user_code
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        {
            SetupAuthStep::DeviceCode {
                code: code.to_owned(),
                verify_url: active.auth_url.clone(),
            }
        } else {
            SetupAuthStep::WaitingBrowser
        }
    } else {
        let error = project
            .last_error
            .as_deref()
            .or_else(|| match &project.vm_state {
                PersonalVmState::Error(msg) => Some(msg.as_str()),
                _ => None,
            })
            .map(str::to_owned);
        SetupAuthStep::ReadyToSignIn {
            prefers_device_code,
            expired: discovered.is_some_and(DiscoveredCloudCliAgent::is_expired),
            error,
        }
    };

    Some(CloudSetupCardModel::TwoStep {
        cli,
        agent_name,
        version_hint,
        install,
        auth,
    })
}

fn setup_card_button(
    id: ElementId,
    selector: &'static str,
    label: String,
    primary: bool,
    cx: &App,
) -> Button {
    let pal = cx.palette();
    let a = AgentTheme::new(&pal);
    let bg = if primary { a.text } else { a.control_surface };
    let fg = if primary { pal.text_inverse } else { a.text };
    let hover_bg = if primary {
        theme::alpha(a.text, 0.88)
    } else {
        pal.control_hover
    };
    Button::new(id)
        .debug_selector(move || selector.into())
        .accessibility_label(label.clone())
        .h(px(26.))
        .px(px(10.))
        .rounded(px(7.))
        .bg(bg)
        .when(!primary, |b| b.border_1().border_color(a.border_subtle))
        .text_size(px(12.))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .cursor(theme::clickable_cursor())
        .hover(move |s| s.bg(hover_bg))
        .child(label)
}

/// Renders the calm two-step setup card directly above the Cloud chat composer
/// when an unready cloud CLI is selected. Uses only existing theme tokens and
/// two font sizes (`13px` primary, `12px` secondary), with zero decorative badges.
pub fn render_cloud_setup_card(project_id: &str, cx: &mut App) -> Option<AnyElement> {
    let store_entity = global_personal_agent(cx);
    let model = cloud_setup_card_model(store_entity.read(cx), project_id)?;
    let pal = cx.palette();
    let a = AgentTheme::new(&pal);

    let card = div()
        .debug_selector(|| "cloud-setup-card".into())
        .w_full()
        .mb(px(12.))
        .px(px(14.))
        .py(px(12.))
        .rounded(px(12.))
        .bg(a.composer_surface)
        .border_1()
        .border_color(a.composer_border);

    match model {
        CloudSetupCardModel::CheckingStatus {
            agent_name,
            unknown_status,
            ..
        } => {
            let text = if unknown_status {
                tf(
                    "cloud.agentCompute.setup.checkingAuth",
                    &[("agent", Arg::Text(agent_name))],
                )
            } else {
                tf(
                    "cloud.agentCompute.setup.preparing",
                    &[("agent", Arg::Text(agent_name))],
                )
            };
            let store = store_entity.clone();
            let pid = project_id.to_owned();
            let retry_btn = unknown_status.then(|| {
                setup_card_button(
                    ElementId::Name("cloud-setup-retry".into()),
                    "cloud-setup-retry",
                    t("cloud.personalAgent.retry").to_owned(),
                    false,
                    cx,
                )
                .on_click(move |_, _, cx| {
                    store.update(cx, |s, cx| s.refresh_agents(&pid, cx));
                })
            });
            Some(
                card.child(
                    h_flex()
                        .debug_selector(|| "cloud-setup-checking".into())
                        .w_full()
                        .min_h(px(28.))
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(a.text)
                                .child(text),
                        )
                        .children(retry_btn),
                )
                .into_any_element(),
            )
        }
        CloudSetupCardModel::TwoStep {
            cli,
            agent_name,
            version_hint,
            install,
            auth,
        } => {
            let install_agent_label = match version_hint {
                Some(ver) => format!("{agent_name} {ver}"),
                None => agent_name.clone(),
            };
            let step1_title = tf(
                "cloud.agentCompute.setup.installTitle",
                &[("agent", Arg::Text(install_agent_label))],
            );
            let step2_title = tf(
                "cloud.agentCompute.setup.loginTitle",
                &[("agent", Arg::Text(agent_name))],
            );

            let mut step1_error: Option<String> = None;
            let step1_right: AnyElement = match install {
                SetupInstallStep::Done => h_flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.success)
                    .child(
                        Icon::new("check")
                            .with_size(px(13.))
                            .stroke(2.0)
                            .color(pal.success),
                    )
                    .child(t("cloud.agentCompute.setup.installedDone"))
                    .into_any_element(),
                SetupInstallStep::InProgress { elapsed_secs } => {
                    let status_text = match elapsed_secs {
                        Some(secs) => format!(
                            "{} ({secs}s)",
                            t("cloud.agentCompute.setup.installing")
                        ),
                        None => t("cloud.agentCompute.setup.installing").to_owned(),
                    };
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .w(px(64.))
                                .h(px(5.))
                                .rounded(px(3.))
                                .bg(a.control_surface)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .w(px(40.))
                                        .h_full()
                                        .rounded(px(3.))
                                        .bg(a.text_muted),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(a.text_muted)
                                .child(status_text),
                        )
                        .into_any_element()
                }
                SetupInstallStep::Failed { message } => {
                    step1_error = Some(message);
                    let store = store_entity.clone();
                    let pid = project_id.to_owned();
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(pal.danger)
                                .child(t("cloud.agentCompute.setup.installFailed")),
                        )
                        .child(
                            setup_card_button(
                                ElementId::Name("cloud-setup-retry-install".into()),
                                "cloud-setup-retry",
                                t("cloud.personalAgent.retry").to_owned(),
                                false,
                                cx,
                            )
                            .on_click(move |_, _, cx| {
                                store.update(cx, |s, cx| s.install_cli(&pid, cli, cx));
                            }),
                        )
                        .into_any_element()
                }
                SetupInstallStep::Pending => {
                    let store = store_entity.clone();
                    let pid = project_id.to_owned();
                    setup_card_button(
                        ElementId::Name("cloud-setup-install".into()),
                        "cloud-setup-install",
                        t("cloud.agentCompute.setup.installButton").to_owned(),
                        true,
                        cx,
                    )
                    .on_click(move |_, _, cx| {
                        store.update(cx, |s, cx| s.install_cli(&pid, cli, cx));
                    })
                    .into_any_element()
                }
            };

            let step2_muted = matches!(auth, SetupAuthStep::WaitingForInstall);
            let mut step2_error: Option<String> = None;
            let step2_right: AnyElement = match auth {
                SetupAuthStep::WaitingForInstall => div()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(a.text_subtle)
                    .child(t("cloud.agentCompute.setup.waitingInstall"))
                    .into_any_element(),
                SetupAuthStep::ReadyToSignIn {
                    prefers_device_code,
                    error,
                    ..
                } => {
                    step2_error = error;
                    let store = store_entity.clone();
                    let pid = project_id.to_owned();
                    let method = if prefers_device_code {
                        CloudCliAuthMethod::DeviceCode
                    } else {
                        CloudCliAuthMethod::Loopback
                    };
                    let label = if prefers_device_code {
                        t("cloud.agentCompute.setup.loginDevice").to_owned()
                    } else {
                        t("cloud.agentCompute.setup.loginBrowser").to_owned()
                    };
                    setup_card_button(
                        ElementId::Name("cloud-setup-login".into()),
                        "cloud-setup-login",
                        label,
                        true,
                        cx,
                    )
                    .on_click(move |_, _, cx| {
                        store.update(cx, |s, cx| {
                            s.start_oauth_login_with_method(&pid, cli, method, cx);
                        });
                    })
                    .into_any_element()
                }
                SetupAuthStep::DeviceCode { code, verify_url } => {
                    let code_for_copy = code.clone();
                    let store_cancel = store_entity.clone();
                    let pid_cancel = project_id.to_owned();
                    let open_btn = verify_url.map(|url| {
                        setup_card_button(
                            ElementId::Name("cloud-setup-open-verify".into()),
                            "cloud-setup-open-verify",
                            t("cloud.personalAgent.openVerifyPage").to_owned(),
                            true,
                            cx,
                        )
                        .on_click(move |_, _, _| {
                            let _ = crate::platform::desktop::open_url(&url);
                        })
                    });
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .debug_selector(|| "cloud-setup-device-code".into())
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(6.))
                                .bg(a.control_surface)
                                .border_1()
                                .border_color(a.border_subtle)
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(a.text)
                                .child(code),
                        )
                        .child(
                            setup_card_button(
                                ElementId::Name("cloud-setup-copy-code".into()),
                                "cloud-setup-copy-code",
                                t("cloud.personalAgent.copyCode").to_owned(),
                                false,
                                cx,
                            )
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    code_for_copy.clone(),
                                ));
                            }),
                        )
                        .children(open_btn)
                        .child(
                            setup_card_button(
                                ElementId::Name("cloud-setup-cancel-device".into()),
                                "cloud-setup-cancel",
                                t("cloud.personalAgent.cancelAuth").to_owned(),
                                false,
                                cx,
                            )
                            .on_click(move |_, _, cx| {
                                store_cancel.update(cx, |s, cx| s.cancel_oauth_login(&pid_cancel, cx));
                            }),
                        )
                        .into_any_element()
                }
                SetupAuthStep::WaitingBrowser => {
                    let store_cancel = store_entity.clone();
                    let pid_cancel = project_id.to_owned();
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .text_color(a.text_muted)
                                .child(t("cloud.agentCompute.setup.waitingBrowser")),
                        )
                        .child(
                            setup_card_button(
                                ElementId::Name("cloud-setup-cancel-browser".into()),
                                "cloud-setup-cancel",
                                t("cloud.personalAgent.cancelAuth").to_owned(),
                                false,
                                cx,
                            )
                            .on_click(move |_, _, cx| {
                                store_cancel.update(cx, |s, cx| s.cancel_oauth_login(&pid_cancel, cx));
                            }),
                        )
                        .into_any_element()
                }
            };

            let step1_block = v_flex()
                .debug_selector(|| "cloud-setup-step-1".into())
                .w_full()
                .gap(px(6.))
                .child(
                    h_flex()
                        .w_full()
                        .min_h(px(28.))
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(a.text_subtle)
                                        .child(t("cloud.agentCompute.setup.step1")),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .line_height(px(18.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(a.text)
                                        .child(step1_title),
                                ),
                        )
                        .child(div().flex_shrink_0().child(step1_right)),
                )
                .children(step1_error.map(|msg| {
                    div()
                        .pl(px(52.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(pal.danger)
                        .whitespace_normal()
                        .child(msg)
                }));

            let step2_block = v_flex()
                .debug_selector(|| "cloud-setup-step-2".into())
                .w_full()
                .pt(px(10.))
                .border_t_1()
                .border_color(a.border_subtle)
                .gap(px(6.))
                .child(
                    h_flex()
                        .w_full()
                        .min_h(px(28.))
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(10.))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(a.text_subtle)
                                        .child(t("cloud.agentCompute.setup.step2")),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .line_height(px(18.))
                                        .font_weight(if step2_muted {
                                            FontWeight::NORMAL
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .text_color(if step2_muted { a.text_muted } else { a.text })
                                        .child(step2_title),
                                ),
                        )
                        .child(div().flex_shrink_0().child(step2_right)),
                )
                .children(step2_error.map(|msg| {
                    div()
                        .pl(px(52.))
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(pal.danger)
                        .whitespace_normal()
                        .child(msg)
                }));

            Some(
                card.child(v_flex().w_full().gap(px(10.)).child(step1_block).child(step2_block))
                    .into_any_element(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::cloud::personal_agent::CloudCliModel;
    use core::prelude::v1::test;

    fn sample_running_wb() -> PersonalAgentWorkbench {
        PersonalAgentWorkbench {
            id: "wb-personal-1".into(),
            state: "running".into(),
            operation: None,
            profile: Some("personal_agent".into()),
            workbench_kind: Some("personal_agent".into()),
            host_workbench_id: Some("wb-host-1".into()),
            collaboration_mode: Some("personal_byo".into()),
            internet_access: true,
        }
    }

    #[test]
    fn workbench_waking_matches_real_backend_states_and_operation_pending() {
        let queued: PersonalAgentWorkbench = serde_json::from_value(serde_json::json!({
            "id": "wb-1",
            "state": "retired",
            "operation": { "pending": true, "phase": "queued", "error": null, "retryable": false }
        }))
        .unwrap();
        assert!(queued.is_waking());
        assert!(!queued.is_running());

        let allocating: PersonalAgentWorkbench = serde_json::from_value(serde_json::json!({
            "id": "wb-1",
            "state": "allocating",
            "operation": { "pending": true, "phase": "allocating", "error": null }
        }))
        .unwrap();
        assert!(allocating.is_waking());

        let resuming: PersonalAgentWorkbench = serde_json::from_value(serde_json::json!({
            "id": "wb-1",
            "state": "resuming",
            "operation": { "pending": true, "phase": "connecting", "error": null }
        }))
        .unwrap();
        assert!(resuming.is_waking());

        let failed: PersonalAgentWorkbench = serde_json::from_value(serde_json::json!({
            "id": "wb-1",
            "state": "allocating",
            "operation": { "pending": false, "phase": "failed", "error": "workbench_start_timeout" }
        }))
        .unwrap();
        assert!(!failed.is_waking());
        assert_eq!(failed.operation_error(), Some("workbench_start_timeout"));

        let running: PersonalAgentWorkbench = serde_json::from_value(serde_json::json!({
            "id": "wb-1",
            "state": "running",
            "operation": { "pending": false, "phase": "ready", "error": null }
        }))
        .unwrap();
        assert!(running.is_running());
        assert!(!running.is_waking());
    }

    fn sample_codex(logged_in: bool) -> DiscoveredCloudCliAgent {
        DiscoveredCloudCliAgent {
            id: "codex".into(),
            name: "Codex".into(),
            tier: 1,
            installed: true,
            installable: false,
            binary_path: Some("/usr/local/bin/codex".into()),
            version: Some("0.9.0".into()),
            installed_version: Some("0.9.0".into()),
            wanted_version: Some("0.9.0".into()),
            needs_update: false,
            auth_state: if logged_in {
                "logged_in".into()
            } else {
                "logged_out".into()
            },
            auth_methods: vec!["device_code".into(), "loopback".into()],
            account: None,
            models: vec![
                CloudCliModel {
                    id: "gpt-5.4".into(),
                    label: "GPT-5.4".into(),
                    reasoning: vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()],
                    default_reasoning: Some("medium".into()),
                    is_default: true,
                    provider_id: None,
                },
                CloudCliModel {
                    id: "gpt-5.3-codex".into(),
                    label: "GPT-5.3 Codex".into(),
                    reasoning: vec!["medium".into(), "high".into()],
                    default_reasoning: Some("high".into()),
                    is_default: false,
                    provider_id: None,
                },
            ],
            modes: vec![],
        }
    }

    #[test]
    fn installation_id_roundtrip_matches_cli_agent_ids() {
        for cli in [
            CliAgentId::Codex,
            CliAgentId::Claude,
            CliAgentId::Opencode,
            CliAgentId::Pi,
        ] {
            let id = cloud_byo_installation_id(cli);
            assert_eq!(cloud_byo_agent_from_installation_id(id), Some(cli));
        }
        assert_eq!(
            cloud_byo_agent_from_installation_id(hosted_installation().id),
            None
        );
    }

    #[test]
    fn controls_only_appear_when_logged_in_and_project_models_and_effort() {
        let mut project = ProjectPersonalAgent {
            vm_state: PersonalVmState::Running(sample_running_wb()),
            selected_agent: Some(CliAgentId::Codex),
            ..Default::default()
        };
        project.apply_discovered_agents(vec![sample_codex(false)]);
        assert!(project.controls_for(CliAgentId::Codex).is_empty());

        project.apply_discovered_agents(vec![sample_codex(true)]);
        let controls = project.controls_for(CliAgentId::Codex);
        assert_eq!(controls.len(), 2);
        assert_eq!(controls[0].id, AgentSessionControlId::Model);
        assert_eq!(controls[0].value.as_deref(), Some("gpt-5.4"));
        assert_eq!(controls[0].options.len(), 2);
        assert_eq!(controls[1].id, AgentSessionControlId::Effort);
        assert_eq!(controls[1].value.as_deref(), Some("medium"));

        project
            .selected_models
            .insert(CliAgentId::Codex, "gpt-5.3-codex".into());
        project
            .selected_efforts
            .insert(CliAgentId::Codex, ReasoningEffort::High);
        let sel = project.active_selection().unwrap();
        assert_eq!(sel.agent_id, CliAgentId::Codex);
        assert_eq!(sel.model.as_deref(), Some("gpt-5.3-codex"));
        assert_eq!(sel.reasoning_effort, Some(ReasoningEffort::High));
    }

    #[test]
    fn visible_installations_hide_byo_when_server_reports_unsupported() {
        let mut store = PersonalAgentStore::default();
        let default_list = cloud_visible_installations(&store, "proj-1");
        assert_eq!(default_list[0].id, hosted_installation().id);
        assert!(default_list.iter().any(|i| i.id == "cloud-byo-codex"));
        assert!(default_list.iter().any(|i| i.id == "cloud-byo-claude"));
        assert!(default_list.iter().any(|i| i.id == "cloud-byo-opencode"));

        store.projects.insert(
            "proj-1".into(),
            ProjectPersonalAgent {
                vm_state: PersonalVmState::Unsupported,
                ..Default::default()
            },
        );
        let fallback = cloud_visible_installations(&store, "proj-1");
        assert_eq!(fallback.len(), 1);
        assert_eq!(fallback[0].id, hosted_installation().id);
    }

    #[test]
    fn trigger_summary_shows_sign_in_chip_when_logged_out_and_model_when_logged_in() {
        let mut store = PersonalAgentStore::default();
        let mut project = ProjectPersonalAgent {
            vm_state: PersonalVmState::Running(sample_running_wb()),
            selected_agent: Some(CliAgentId::Codex),
            ..Default::default()
        };
        project.apply_discovered_agents(vec![sample_codex(false)]);
        store.projects.insert("proj-1".into(), project);

        let (icon, label, hint) = cloud_trigger_summary(&store, "proj-1");
        assert_eq!(icon, Some("codex"));
        assert_eq!(label, "Codex");
        assert!(hint.is_some());

        store
            .projects
            .get_mut("proj-1")
            .unwrap()
            .apply_discovered_agents(vec![sample_codex(true)]);
        let (icon, label, effort) = cloud_trigger_summary(&store, "proj-1");
        assert_eq!(icon, Some("codex"));
        assert_eq!(label, "GPT-5.4");
        assert!(effort.is_some());
    }

    #[gpui::test]
    fn store_probe_discovers_running_vm_and_inspects_cli_models(cx: &mut gpui::TestAppContext) {
        use crate::cloud::auth::model::ApiRequest;
        use crate::workspace::cloud::services::Transport;
        use serde_json::{Value, json};

        struct MockPersonalTransport;
        impl Transport for MockPersonalTransport {
            fn request(&self, req: ApiRequest) -> crate::workspace::cloud::services::Result<Value> {
                if req.path.ends_with("/workbench/personal-agent") {
                    return Ok(json!({
                        "personal_agent": {
                            "id": "wb-p-1",
                            "state": "running",
                            "profile": "personal_agent",
                            "workbench_kind": "personal_agent",
                            "internet_access": true
                        }
                    }));
                }
                if req.path.ends_with("/workbench/personal-agent/agents") {
                    return Ok(json!({
                        "agents": [{
                            "id": "codex",
                            "name": "Codex",
                            "tier": 1,
                            "installed": true,
                            "installable": false,
                            "auth_state": "logged_in"
                        }]
                    }));
                }
                if req.path.ends_with("/workbench/personal-agent/agents/codex") {
                    return Ok(json!({
                        "id": "codex",
                        "name": "Codex",
                        "tier": 1,
                        "installed": true,
                        "installable": false,
                        "auth_state": "logged_in",
                        "models": [{
                            "id": "gpt-5.4",
                            "label": "GPT-5.4",
                            "reasoning": ["low", "medium", "high"]
                        }]
                    }));
                }
                Err(ServiceError::Status(404))
            }
        }

        let store = cx.update(|cx| global_personal_agent(cx));
        store.update(cx, |s, cx| {
            s.set_client_factory(Some(Arc::new(|| {
                Some(Client::new(Arc::new(MockPersonalTransport)))
            })));
            s.probe_status("proj-live", cx);
        });

        cx.run_until_parked();

        store.read_with(cx, |s, _| {
            assert!(s.is_vm_running("proj-live"));
            assert!(s.is_cli_logged_in("proj-live", CliAgentId::Codex));
            let controls = s
                .project("proj-live")
                .unwrap()
                .controls_for(CliAgentId::Codex);
            assert_eq!(controls.len(), 2);
            assert_eq!(controls[0].value.as_deref(), Some("gpt-5.4"));
        });

        // Also verify seed_for_test helper.
        store.update(cx, |s, cx| {
            s.seed_for_test(
                "proj-seed",
                sample_running_wb(),
                vec![sample_codex(true)],
                cx,
            );
        });
        assert!(store.read_with(cx, |s, _| {
            s.is_cli_logged_in("proj-seed", CliAgentId::Codex)
        }));
    }

    #[gpui::test]
    fn uninstalled_byo_cli_shows_not_installed_chip_and_install_button(
        cx: &mut gpui::TestAppContext,
    ) {
        let store = cx.update(|cx| global_personal_agent(cx));
        let uninstalled_claude = DiscoveredCloudCliAgent {
            id: "claude".into(),
            name: "Claude Code".into(),
            tier: 1,
            installed: false,
            installable: true,
            binary_path: None,
            version: None,
            installed_version: None,
            wanted_version: Some("2.1.337".into()),
            needs_update: false,
            auth_state: "not_installed".into(),
            auth_methods: Vec::new(),
            account: None,
            models: Vec::new(),
            modes: Vec::new(),
        };
        store.update(cx, |s, cx| {
            s.seed_for_test("proj-fresh", sample_running_wb(), vec![uninstalled_claude], cx);
            s.select_agent("proj-fresh", Some(CliAgentId::Claude), cx);
        });

        store.read_with(cx, |s, _| {
            let (_icon, label, hint) = cloud_trigger_summary(s, "proj-fresh");
            assert_eq!(label, "Claude Code");
            assert_eq!(hint.as_deref(), Some(t("cloud.personalAgent.notInstalledChip")));
            assert_eq!(
                s.readiness_notice("proj-fresh", CliAgentId::Claude),
                tf(
                    "cloud.personalAgent.installRequiredNotice",
                    &[("agent", Arg::Text("Claude Code".to_owned()))]
                )
            );
            let notice = build_cloud_menu_notice(
                "proj-fresh",
                Some(CliAgentId::Claude),
                s.project("proj-fresh").unwrap(),
                &store,
            )
            .expect("not-installed notice");
            assert_eq!(notice.selector, "cloud-byo-not-installed");
            assert!(notice.action_label.is_some());
            assert!(notice.on_action.is_some());
        });
    }

    struct ScriptedTransport {
        responses: std::sync::Mutex<std::collections::VecDeque<Result<serde_json::Value, ServiceError>>>,
        paths: std::sync::Mutex<Vec<(reqwest::Method, String)>>,
    }

    impl ScriptedTransport {
        fn new(responses: Vec<Result<serde_json::Value, ServiceError>>) -> Arc<Self> {
            Arc::new(Self {
                responses: std::sync::Mutex::new(responses.into()),
                paths: std::sync::Mutex::new(Vec::new()),
            })
        }
    }

    impl crate::workspace::cloud::services::Transport for ScriptedTransport {
        fn request(
            &self,
            request: crate::cloud::auth::model::ApiRequest,
        ) -> Result<serde_json::Value, ServiceError> {
            self.paths.lock().unwrap().push((request.method, request.path));
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(ServiceError::Unavailable))
        }
    }

    #[test]
    fn open_and_wait_surfaces_backend_operation_error_immediately() {
        let transport = ScriptedTransport::new(vec![Ok(serde_json::json!({
            "personal_agent": {
                "id": "wb-1",
                "state": "allocating",
                "operation": {
                    "pending": false,
                    "phase": "failed",
                    "error": "workbench_host_export_unsupported"
                }
            }
        }))]);
        let client = Client::new(transport);
        let err = open_and_wait_until_running_detailed(&client, "proj-1", |_| {}).unwrap_err();
        assert_eq!(
            format_wake_error(err),
            t("cloud.agentCompute.error.startFailed")
        );
    }

    #[test]
    fn readiness_notice_and_trigger_chip_never_mislead_while_vm_is_starting() {
        let mut store = PersonalAgentStore::default();
        let entry = store.projects.entry("proj-waking".into()).or_default();
        entry.vm_state = PersonalVmState::Waking;
        entry.selected_agent = Some(CliAgentId::Codex);
        *entry.wake_phase.lock().unwrap() = Some("allocating".into());

        let (_icon, label, chip) = cloud_trigger_summary(&store, "proj-waking");
        assert_eq!(label, "Codex");
        assert_eq!(chip.as_deref(), Some(t("cloud.personalAgent.startingVmChip")));
        assert_eq!(
            store.readiness_notice("proj-waking", CliAgentId::Codex),
            tf(
                "cloud.personalAgent.startingVmNotice",
                &[("agent", Arg::Text("Codex".to_owned()))]
            )
        );
    }

    #[gpui::test]
    fn install_cli_auto_wakes_paused_vm_on_409_and_retries_install(
        cx: &mut gpui::TestAppContext,
    ) {
        let transport = ScriptedTransport::new(vec![
            // 1. First install attempt hits 409 because VM auto-paused while idle.
            Err(ServiceError::Status(409)),
            // 2. Client automatically calls POST /personal-agent/open -> running.
            Ok(serde_json::json!({
                "personal_agent": {
                    "id": "wb-personal-1",
                    "state": "running",
                    "operation": { "pending": false, "phase": "ready", "error": null }
                }
            })),
            // 3. Client retries POST .../agents/codex/install -> succeeds.
            Ok(serde_json::json!({
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "auth_state": "needs_auth",
                "models": []
            })),
            // 4. Refresh calls GET .../agents -> reports codex installed.
            Ok(serde_json::json!({
                "agents": [{
                    "id": "codex",
                    "name": "Codex",
                    "tier": 1,
                    "installed": true,
                    "installable": true,
                    "auth_state": "needs_auth",
                    "models": []
                }]
            })),
            // 5. inspect_agent for installed codex.
            Ok(serde_json::json!({
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "auth_state": "needs_auth",
                "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "reasoning": ["medium", "high"] }]
            })),
        ]);
        let transport_ref = transport.clone();
        let store = cx.update(|cx| global_personal_agent(cx));
        store.update(cx, |s, cx| {
            s.set_client_factory(Some(Arc::new(move || Some(Client::new(transport_ref.clone())))));
            s.seed_for_test("proj-409-install", sample_running_wb(), vec![], cx);
            s.install_cli("proj-409-install", CliAgentId::Codex, cx);
        });
        cx.run_until_parked();

        store.read_with(cx, |s, _| {
            let proj = s.project("proj-409-install").unwrap();
            assert!(proj.last_error.is_none(), "unexpected error: {:?}", proj.last_error);
            assert!(proj.discovered_cli(CliAgentId::Codex).is_some_and(|a| a.installed));
        });
        let paths = transport.paths.lock().unwrap();
        assert_eq!(paths[0].1, "/projects/proj-409-install/workbench/personal-agent/agents/codex/install");
        assert_eq!(paths[1].1, "/projects/proj-409-install/workbench/personal-agent/open");
        assert_eq!(paths[2].1, "/projects/proj-409-install/workbench/personal-agent/agents/codex/install");
    }

    #[gpui::test]
    fn refresh_agents_auto_wakes_paused_vm_on_409_and_recovers(
        cx: &mut gpui::TestAppContext,
    ) {
        let transport = ScriptedTransport::new(vec![
            // 1. First discover hits 409 because VM auto-paused.
            Err(ServiceError::Status(409)),
            // 2. Client automatically wakes VM via POST /personal-agent/open.
            Ok(serde_json::json!({
                "personal_agent": {
                    "id": "wb-personal-1",
                    "state": "running",
                    "operation": { "pending": false, "phase": "ready", "error": null }
                }
            })),
            // 3. Client retries discover -> returns logged-in Codex.
            Ok(serde_json::json!({
                "agents": [{
                    "id": "codex",
                    "name": "Codex",
                    "tier": 1,
                    "installed": true,
                    "installable": true,
                    "auth_state": "logged_in",
                    "models": []
                }]
            })),
            // 4. inspect_agent enriches models.
            Ok(serde_json::json!({
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "auth_state": "logged_in",
                "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "reasoning": ["medium", "high"] }]
            })),
        ]);
        let transport_ref = transport.clone();
        let store = cx.update(|cx| global_personal_agent(cx));
        store.update(cx, |s, cx| {
            s.set_client_factory(Some(Arc::new(move || Some(Client::new(transport_ref.clone())))));
            s.seed_for_test("proj-409-refresh", sample_running_wb(), vec![], cx);
            s.refresh_agents("proj-409-refresh", cx);
        });
        cx.run_until_parked();

        store.read_with(cx, |s, _| {
            let proj = s.project("proj-409-refresh").unwrap();
            assert!(proj.last_error.is_none(), "unexpected error: {:?}", proj.last_error);
            assert!(proj.is_cli_logged_in(CliAgentId::Codex));
        });
    }

    #[gpui::test]
    fn start_oauth_login_auto_wakes_on_409_and_completes_via_proxy_absolute_uri(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::io::{Read, Write};
        use std::net::{TcpListener, TcpStream};

        let probe = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let free_port = probe.local_addr().unwrap().port();
        drop(probe);

        let transport = ScriptedTransport::new(vec![
            // 1. start_auth hits 409 because VM auto-paused.
            Err(ServiceError::Status(409)),
            // 2. Transparent wake via POST /personal-agent/open.
            Ok(serde_json::json!({
                "personal_agent": {
                    "id": "wb-personal-1",
                    "state": "running",
                    "operation": { "pending": false, "phase": "ready", "error": null }
                }
            })),
            // 3. Retry start_auth succeeds with OpenAI-style 127.0.0.1 callback URL.
            Ok(serde_json::json!({
                "session_id": "sess-e2e-1",
                "agent_id": "codex",
                "auth_url": format!(
                    "https://auth.openai.com/oauth/authorize?response_type=code&redirect_uri=http%3A%2F%2F127.0.0.1%3A{free_port}%2Fauth%2Fcallback&state=st_e2e"
                ),
                "callback_port": free_port,
                "mode": "loopback"
            })),
            // 4. complete_auth confirms logged_in.
            Ok(serde_json::json!({
                "status": "logged_in",
                "agent_id": "codex",
                "auth_state": "logged_in",
                "exit_code": 0
            })),
            // 5. Post-login refresh_agents -> discover_agents.
            Ok(serde_json::json!({
                "agents": [{
                    "id": "codex",
                    "name": "Codex",
                    "tier": 1,
                    "installed": true,
                    "installable": true,
                    "auth_state": "logged_in",
                    "models": []
                }]
            })),
            // 6. inspect_agent enriches Codex models.
            Ok(serde_json::json!({
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "auth_state": "logged_in",
                "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "reasoning": ["medium", "high"] }]
            })),
        ]);

        let browser_resp = Arc::new(std::sync::Mutex::new(String::new()));
        let browser_resp_bg = browser_resp.clone();
        let browser_handle = Arc::new(std::sync::Mutex::new(None));
        let browser_handle_bg = browser_handle.clone();
        let transport_ref = transport.clone();

        let store = cx.update(|cx| global_personal_agent(cx));
        store.update(cx, |s, cx| {
            s.set_client_factory(Some(Arc::new(move || Some(Client::new(transport_ref.clone())))));
            s.set_browser_opener(Some(Arc::new(move |auth_url| {
                assert!(auth_url.contains("auth.openai.com"));
                let resp_slot = browser_resp_bg.clone();
                let handle = std::thread::spawn(move || {
                    // Simulate Chrome speculative preconnect + proxy absolute-form GET.
                    let _idle_preconnect = TcpStream::connect(("127.0.0.1", free_port)).unwrap();
                    let mut stream = TcpStream::connect(("127.0.0.1", free_port)).unwrap();
                    let req = format!(
                        "GET http://127.0.0.1:{free_port}/auth/callback?code=ac.1.e2e_ok&state=st_e2e HTTP/1.1\r\nHost: 127.0.0.1:{free_port}\r\n\r\n"
                    );
                    stream.write_all(req.as_bytes()).unwrap();
                    let mut resp = String::new();
                    let _ = stream.read_to_string(&mut resp);
                    *resp_slot.lock().unwrap() = resp;
                });
                *browser_handle_bg.lock().unwrap() = Some(handle);
                Ok(())
            })));
            s.seed_for_test("proj-oauth-e2e", sample_running_wb(), vec![sample_codex(false)], cx);
            s.start_oauth_login("proj-oauth-e2e", CliAgentId::Codex, cx);
        });

        cx.run_until_parked();
        if let Some(handle) = browser_handle.lock().unwrap().take() {
            handle.join().unwrap();
        }

        let resp = browser_resp.lock().unwrap().clone();
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "browser got: {resp}");
        assert!(resp.contains("Signed in"), "browser got: {resp}");

        store.read_with(cx, |s, _| {
            let proj = s.project("proj-oauth-e2e").unwrap();
            assert!(proj.auth_in_flight.is_none());
            assert!(proj.last_error.is_none(), "unexpected error: {:?}", proj.last_error);
            assert!(proj.is_cli_logged_in(CliAgentId::Codex));
        });
    }

    #[gpui::test]
    fn start_oauth_login_surfaces_502_failure_and_clears_in_flight_state(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::io::{Read, Write};
        use std::net::{TcpListener, TcpStream};

        let probe = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let free_port = probe.local_addr().unwrap().port();
        drop(probe);

        let transport = ScriptedTransport::new(vec![
            Ok(serde_json::json!({
                "session_id": "sess-e2e-fail",
                "agent_id": "codex",
                "auth_url": format!(
                    "https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A{free_port}%2Fauth%2Fcallback"
                ),
                "callback_port": free_port,
                "mode": "loopback"
            })),
            Err(ServiceError::Status(502)),
        ]);

        let browser_resp = Arc::new(std::sync::Mutex::new(String::new()));
        let browser_resp_bg = browser_resp.clone();
        let browser_handle = Arc::new(std::sync::Mutex::new(None));
        let browser_handle_bg = browser_handle.clone();
        let transport_ref = transport.clone();

        let store = cx.update(|cx| global_personal_agent(cx));
        store.update(cx, |s, cx| {
            s.set_client_factory(Some(Arc::new(move || Some(Client::new(transport_ref.clone())))));
            s.set_browser_opener(Some(Arc::new(move |_auth_url| {
                let resp_slot = browser_resp_bg.clone();
                let handle = std::thread::spawn(move || {
                    let mut stream = TcpStream::connect(("127.0.0.1", free_port)).unwrap();
                    stream
                        .write_all(
                            b"GET /auth/callback?code=bad_code&state=st HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
                        )
                        .unwrap();
                    let mut resp = String::new();
                    let _ = stream.read_to_string(&mut resp);
                    *resp_slot.lock().unwrap() = resp;
                });
                *browser_handle_bg.lock().unwrap() = Some(handle);
                Ok(())
            })));
            s.seed_for_test("proj-oauth-fail", sample_running_wb(), vec![sample_codex(false)], cx);
            s.start_oauth_login("proj-oauth-fail", CliAgentId::Codex, cx);
        });

        cx.run_until_parked();
        if let Some(handle) = browser_handle.lock().unwrap().take() {
            handle.join().unwrap();
        }

        let resp = browser_resp.lock().unwrap().clone();
        assert!(resp.starts_with("HTTP/1.1 502 Bad Gateway"), "browser got: {resp}");
        assert!(resp.contains("Sign-in did not complete"), "browser got: {resp}");

        store.read_with(cx, |s, _| {
            let proj = s.project("proj-oauth-fail").unwrap();
            assert!(proj.auth_in_flight.is_none());
            assert_eq!(
                proj.last_error.as_deref(),
                Some(t("cloud.agentCompute.error.requestFailed"))
            );
            assert!(!proj.is_cli_logged_in(CliAgentId::Codex));
        });
    }

    #[test]
    fn issue_exec_ticket_with_wake_retries_once_after_409_and_flags_legacy_fallback_statuses() {
        let transport = ScriptedTransport::new(vec![
            Err(ServiceError::Status(409)),
            Ok(serde_json::json!({
                "personal_agent": { "id": "pa-1", "state": "running" }
            })),
            Ok(serde_json::json!({
                "ticket": "p.sig",
                "protocol": "puppyone.agent-exec.v1",
                "ticket_protocol_prefix": "puppyone.agent-exec.ticket.",
                "expires_at": 1_900_000_000
            })),
        ]);
        let client = Client::new(transport.clone());
        let ticket = issue_exec_ticket_with_wake(&client, "proj-wake", true).unwrap();
        assert_eq!(ticket.protocol, "puppyone.agent-exec.v1");
        assert!(should_fallback_to_legacy_http(&ServiceError::Status(404)));
        assert!(should_fallback_to_legacy_http(&ServiceError::Status(405)));
        assert!(should_fallback_to_legacy_http(&ServiceError::Status(503)));
        assert!(!should_fallback_to_legacy_http(&ServiceError::Status(401)));
        assert!(!should_fallback_to_legacy_http(&ServiceError::Status(403)));
    }

    #[test]
    fn spawn_personal_byo_stream_turn_falls_back_cleanly_without_broker() {
        let transport = ScriptedTransport::new(vec![Ok(serde_json::json!({
            "run_id": "byo-legacy-1",
            "status": "completed",
            "text": "Legacy reply OK",
            "exit_code": 0
        }))]);
        let client = Client::new(transport);
        let mut handle = spawn_personal_byo_stream_turn(
            None,
            client,
            "proj-legacy".into(),
            true,
            PersonalAgentRunRequest {
                agent_id: CliAgentId::Codex,
                prompt: "hello".into(),
                model: None,
                reasoning_effort: None,
                cwd: None,
                session_id: None,
                run_id: Some("byo-legacy-1".into()),
            },
            None,
        );
        let update = handle.updates.recv_blocking().unwrap();
        assert_eq!(
            update,
            RemoteByoUpdate::Completed {
                text: "Legacy reply OK".into(),
                provider_session_id: None,
            }
        );
        assert!(handle.request_stop());
    }

    #[test]
    fn open_and_discover_retry_transient_503_before_succeeding() {
        let transport = ScriptedTransport::new(vec![
            Err(ServiceError::Status(503)),
            Ok(serde_json::json!({
                "personal_agent": {
                    "id": "wb-retry-1",
                    "state": "running",
                    "operation": { "pending": false, "phase": "ready", "error": null }
                }
            })),
            Err(ServiceError::Status(503)),
            Ok(serde_json::json!({
                "agents": [{
                    "id": "codex",
                    "name": "Codex",
                    "installed": true,
                    "auth_state": "logged_in",
                    "models": []
                }]
            })),
            Ok(serde_json::json!({
                "id": "codex",
                "name": "Codex",
                "installed": true,
                "auth_state": "logged_in",
                "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "reasoning": ["high"] }]
            })),
        ]);
        let client = Client::new(transport);
        let wb = open_and_wait_until_running(&client, "proj-503").unwrap();
        assert!(wb.is_running());
        let agents = discover_and_inspect_all(None, &client, "proj-503").unwrap();
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].models.len(), 1);
    }

    #[test]
    fn structured_personal_agent_errors_surface_code_stage_request_id_and_retry_policy() {
        let req_id = crate::cloud::auth::model::RequestId::parse("req_diag_503").unwrap();
        let detailed_503 = ServiceError::Detailed {
            status: 503,
            code: Some("personal_agent_connection_unavailable"),
            stage: Some("connect"),
            retryable: Some(true),
            request_id: Some(req_id),
        };
        assert!(is_transient_open_error(&detailed_503));
        assert!(!should_fallback_to_legacy_http(&detailed_503));
        let formatted = format_api_error(detailed_503);
        assert_eq!(
            formatted,
            t("cloud.agentCompute.error.startingOrReconnecting")
        );
        assert!(!formatted.contains("HTTP 503"), "formatted: {formatted}");
        assert!(
            !formatted.contains("personal_agent_connection_unavailable"),
            "formatted: {formatted}"
        );

        // Non-retryable 503 (`personal_agent_thin_executor_unsupported`) stops open retries
        // and triggers graceful legacy HTTP fallback instead.
        let unsupported = ServiceError::Detailed {
            status: 503,
            code: Some("personal_agent_thin_executor_unsupported"),
            stage: Some("exec_capabilities"),
            retryable: Some(false),
            request_id: Some(req_id),
        };
        assert!(!is_transient_open_error(&unsupported));
        assert!(should_fallback_to_legacy_http(&unsupported));
        assert_eq!(
            format_api_error(unsupported),
            t("cloud.agentCompute.error.runtimeUpdating")
        );

        // 409 Detailed error still triggers auto-wake conflict handling.
        let not_running = ServiceError::Detailed {
            status: 409,
            code: Some("personal_agent_not_running"),
            stage: Some("connect_worker_lost"),
            retryable: Some(true),
            request_id: Some(req_id),
        };
        assert!(is_not_running_conflict(&not_running));
        let formatted_409 = format_api_error(not_running);
        assert_eq!(formatted_409, t("cloud.agentCompute.error.paused"));
        assert!(!formatted_409.contains("stage:"));
        assert!(!formatted_409.contains("ref:"));

        // Rebuilding compute maps to friendly restarting copy without VM/HTTP jargon.
        let rebuilding = ServiceError::Detailed {
            status: 503,
            code: Some("workbench_preparing"),
            stage: Some("recreate"),
            retryable: Some(true),
            request_id: None,
        };
        assert_eq!(
            format_api_error(rebuilding),
            t("cloud.agentCompute.error.restarting")
        );
    }

    #[gpui::test]
    fn device_code_oauth_polls_to_logged_in_shows_account_and_logout_wipes_cloud_state(
        cx: &mut TestAppContext,
    ) {
        let transport = ScriptedTransport::new(vec![
            // 1. POST .../auth/start { method: "device_code" }
            Ok(serde_json::json!({
                "session_id": "sess-dev-e2e",
                "agent_id": "codex",
                "mode": "device_code",
                "auth_url": "https://auth.openai.com/codex/device",
                "user_code": "N0MH-PGNC8",
                "callback_port": null,
                "expires_at": "2099-01-01T00:00:00Z"
            })),
            // 2. First GET .../auth/status -> pending
            Ok(serde_json::json!({
                "status": "pending",
                "agent_id": "codex",
                "mode": "device_code",
                "auth_state": "needs_auth",
                "auth_url": "https://auth.openai.com/codex/device",
                "user_code": "N0MH-PGNC8"
            })),
            // 3. Second GET .../auth/status -> logged_in
            Ok(serde_json::json!({
                "status": "logged_in",
                "agent_id": "codex",
                "mode": "device_code",
                "auth_state": "logged_in",
                "account": { "label": "alice@puppyone.dev (Plus)", "email": "alice@puppyone.dev", "plan": "plus" }
            })),
            // 4. Post-login refresh_agents -> discover_agents
            Ok(serde_json::json!({
                "agents": [{
                    "id": "codex",
                    "name": "Codex",
                    "tier": 1,
                    "installed": true,
                    "installable": true,
                    "auth_state": "logged_in",
                    "auth_methods": ["device_code", "loopback"],
                    "account": { "label": "alice@puppyone.dev (Plus)", "email": "alice@puppyone.dev", "plan": "plus" },
                    "models": []
                }]
            })),
            // 5. Post-login inspect_agent
            Ok(serde_json::json!({
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "auth_state": "logged_in",
                "auth_methods": ["device_code", "loopback"],
                "account": { "label": "alice@puppyone.dev (Plus)", "email": "alice@puppyone.dev", "plan": "plus" },
                "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "reasoning": ["medium", "high"], "default_reasoning": "high", "is_default": true }]
            })),
            // 6. POST .../auth/logout
            Ok(serde_json::json!({
                "status": "logged_out",
                "agent_id": "codex",
                "auth_state": "needs_auth"
            })),
        ]);
        let opened_urls = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let opened_clone = opened_urls.clone();
        let store = cx.new(|_| PersonalAgentStore::default());
        let transport_clone = transport.clone();
        store.update(cx, |s, cx| {
            s.set_client_factory(Some(Arc::new(move || {
                Some(Client::new(transport_clone.clone()))
            })));
            s.set_browser_opener(Some(Arc::new(move |url| {
                opened_clone.lock().unwrap().push(url.to_owned());
                Ok(())
            })));
            s.seed_for_test("proj-dev-e2e", sample_running_wb(), vec![sample_codex(false)], cx);
            s.start_oauth_login_with_method(
                "proj-dev-e2e",
                CliAgentId::Codex,
                CloudCliAuthMethod::DeviceCode,
                cx,
            );
        });
        cx.run_until_parked();

        // Device-code login finished: verification page opened, account & live models loaded.
        assert_eq!(
            opened_urls.lock().unwrap().as_slice(),
            ["https://auth.openai.com/codex/device"]
        );
        store.read_with(cx, |s, _| {
            let proj = s.project("proj-dev-e2e").unwrap();
            assert!(proj.auth_in_flight.is_none());
            assert!(proj.last_error.is_none());
            assert!(proj.is_cli_logged_in(CliAgentId::Codex));
            let notice = build_cloud_menu_notice("proj-dev-e2e", Some(CliAgentId::Codex), proj, &store)
                .unwrap();
            assert_eq!(notice.selector, "cloud-byo-ready");
            assert_eq!(
                notice.footer_account.as_deref(),
                Some("Cloud VM · alice@puppyone.dev (Plus)")
            );
            assert!(notice.footer_action_label.is_some());
        });

        // Sign out wipes only the Cloud VM CLI credentials & restores Sign-in buttons.
        store.update(cx, |s, cx| {
            s.logout_cli("proj-dev-e2e", CliAgentId::Codex, cx);
        });
        cx.run_until_parked();
        store.read_with(cx, |s, _| {
            let proj = s.project("proj-dev-e2e").unwrap();
            assert!(proj.logging_out.is_none());
            assert!(!proj.is_cli_logged_in(CliAgentId::Codex));
            let notice = build_cloud_menu_notice("proj-dev-e2e", Some(CliAgentId::Codex), proj, &store)
                .unwrap();
            assert_eq!(notice.selector, "cloud-byo-sign-in");
            assert!(notice.action_label.is_some());
            assert!(notice.secondary_action_label.is_some());
        });
    }

    #[gpui::test]
    fn t10_unknown_auth_state_shows_checking_with_retry_and_never_prompts_login(
        cx: &mut gpui::TestAppContext,
    ) {
        let store = cx.new(|_| PersonalAgentStore::default());
        let unknown_claude = DiscoveredCloudCliAgent {
            id: "claude".into(),
            name: "Claude Code".into(),
            tier: 1,
            installed: true,
            installable: true,
            binary_path: Some("/home/node/.local/bin/claude".into()),
            version: Some("2.1.337".into()),
            installed_version: Some("2.1.337".into()),
            wanted_version: Some("2.1.337".into()),
            needs_update: false,
            auth_state: "unknown".into(),
            auth_methods: vec!["loopback".into(), "code_paste".into()],
            account: None,
            models: Vec::new(),
            modes: vec!["agent".into(), "plan".into()],
        };
        assert!(unknown_claude.is_auth_unknown());
        assert!(!unknown_claude.is_logged_in());
        assert!(!unknown_claude.needs_auth());

        store.update(cx, |s, cx| {
            s.seed_for_test(
                "proj-unknown",
                sample_running_wb(),
                vec![unknown_claude.clone()],
                cx,
            );
            s.select_agent("proj-unknown", Some(CliAgentId::Claude), cx);
        });

        store.read_with(cx, |s, _| {
            let proj = s.project("proj-unknown").unwrap();
            let (_icon, _label, chip) = cloud_trigger_summary(s, "proj-unknown");
            assert_eq!(chip.as_deref(), Some(t("cloud.personalAgent.checkingChip")));
            let (_icon, _label, pinned_chip) = cloud_pinned_byo_trigger_summary(
                s,
                "proj-unknown",
                CliAgentId::Claude,
                None,
                None,
            );
            assert_eq!(
                pinned_chip.as_deref(),
                Some(t("cloud.personalAgent.checkingChip"))
            );
            assert_eq!(
                s.readiness_notice("proj-unknown", CliAgentId::Claude),
                tf(
                    "cloud.personalAgent.authUnknownNotice",
                    &[("agent", Arg::Text("Claude Code".into()))],
                )
            );
            let notice =
                build_cloud_menu_notice("proj-unknown", Some(CliAgentId::Claude), proj, &store)
                    .unwrap();
            assert_eq!(notice.selector, "cloud-byo-auth-unknown");
            assert!(notice.loading);
            assert!(!notice.is_error);
            assert_eq!(
                notice.action_label.as_deref(),
                Some(t("cloud.personalAgent.retry"))
            );
            assert!(notice.secondary_action_label.is_none());
            assert!(proj.auth_in_flight.is_none());
        });
    }

    #[gpui::test]
    fn selecting_outdated_cli_triggers_background_reinstall_without_requiring_relogin(
        cx: &mut gpui::TestAppContext,
    ) {
        let transport = ScriptedTransport::new(vec![
            Ok(serde_json::json!({
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "binary_path": "/home/node/.local/bin/codex",
                "version": "codex-cli 0.174.0",
                "installed_version": "0.174.0",
                "wanted_version": "0.174.0",
                "needs_update": false,
                "auth_state": "logged_in",
                "auth_methods": ["device_code", "loopback"],
                "models": []
            })),
            Ok(serde_json::json!({
                "agents": [{
                    "id": "codex",
                    "name": "Codex",
                    "tier": 1,
                    "installed": true,
                    "installable": true,
                    "binary_path": "/home/node/.local/bin/codex",
                    "version": "codex-cli 0.174.0",
                    "installed_version": "0.174.0",
                    "wanted_version": "0.174.0",
                    "needs_update": false,
                    "auth_state": "logged_in",
                    "auth_methods": ["device_code", "loopback"]
                }]
            })),
            Ok(serde_json::json!({
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "binary_path": "/home/node/.local/bin/codex",
                "version": "codex-cli 0.174.0",
                "installed_version": "0.174.0",
                "wanted_version": "0.174.0",
                "needs_update": false,
                "auth_state": "logged_in",
                "auth_methods": ["device_code", "loopback"],
                "models": [{ "id": "gpt-5.4", "label": "GPT-5.4", "is_default": true }]
            })),
        ]);

        let store = cx.new(|_| PersonalAgentStore::default());
        let outdated_codex = DiscoveredCloudCliAgent {
            id: "codex".into(),
            name: "Codex".into(),
            tier: 1,
            installed: true,
            installable: true,
            binary_path: Some("/home/node/.local/bin/codex".into()),
            version: Some("codex-cli 0.170.0".into()),
            installed_version: Some("0.170.0".into()),
            wanted_version: Some("0.174.0".into()),
            needs_update: true,
            auth_state: "logged_in".into(),
            auth_methods: vec!["device_code".into(), "loopback".into()],
            account: None,
            models: Vec::new(),
            modes: vec!["agent".into()],
        };
        assert!(outdated_codex.needs_version_update());

        store.update(cx, |s, cx| {
            let t: Arc<dyn crate::workspace::cloud::services::Transport> = transport.clone();
            s.set_client_factory(Some(Arc::new(move || Some(Client::new(t.clone())))));
            s.seed_for_test("proj-upgrade", sample_running_wb(), vec![outdated_codex], cx);
            s.select_agent("proj-upgrade", Some(CliAgentId::Codex), cx);
        });
        cx.run_until_parked();

        let paths = transport.paths.lock().unwrap();
        assert!(
            paths
                .iter()
                .any(|(m, p)| *m == reqwest::Method::POST && p.ends_with("/agents/codex/install")),
            "expected background install request, got {:?}",
            *paths
        );
        store.read_with(cx, |s, _| {
            let proj = s.project("proj-upgrade").unwrap();
            let codex = proj.discovered_cli(CliAgentId::Codex).unwrap();
            assert_eq!(codex.installed_version.as_deref(), Some("0.174.0"));
            assert_eq!(codex.wanted_version.as_deref(), Some("0.174.0"));
            assert!(!codex.needs_version_update());
            assert!(codex.is_logged_in());
            assert!(proj.auth_in_flight.is_none());
        });
    }

    #[gpui::test]
    fn setup_card_model_tracks_install_login_unknown_and_disappears_when_ready(
        cx: &mut gpui::TestAppContext,
    ) {
        let store = cx.new(|_| PersonalAgentStore::default());

        // 1. Uninstalled CLI -> TwoStep(Pending / WaitingForInstall)
        let uninstalled = DiscoveredCloudCliAgent {
            id: "claude".into(),
            name: "Claude Code".into(),
            tier: 1,
            installed: false,
            installable: true,
            binary_path: None,
            version: None,
            installed_version: None,
            wanted_version: Some("2.1.337".into()),
            needs_update: false,
            auth_state: "not_installed".into(),
            auth_methods: vec!["loopback".into()],
            account: None,
            models: Vec::new(),
            modes: vec!["agent".into()],
        };
        store.update(cx, |s, cx| {
            s.seed_for_test("proj-card", sample_running_wb(), vec![uninstalled], cx);
            s.select_agent("proj-card", Some(CliAgentId::Claude), cx);
        });
        store.read_with(cx, |s, _| {
            assert_eq!(
                cloud_setup_card_model(s, "proj-card"),
                Some(CloudSetupCardModel::TwoStep {
                    cli: CliAgentId::Claude,
                    agent_name: "Claude Code".into(),
                    version_hint: Some("2.1.337".into()),
                    install: SetupInstallStep::Pending,
                    auth: SetupAuthStep::WaitingForInstall,
                })
            );
        });

        // 2. Installed + needs_auth -> Step 1 Done, Step 2 ReadyToSignIn
        let needs_auth = DiscoveredCloudCliAgent {
            id: "claude".into(),
            name: "Claude Code".into(),
            tier: 1,
            installed: true,
            installable: true,
            binary_path: Some("/home/node/.local/bin/claude".into()),
            version: Some("2.1.337".into()),
            installed_version: Some("2.1.337".into()),
            wanted_version: Some("2.1.337".into()),
            needs_update: false,
            auth_state: "needs_auth".into(),
            auth_methods: vec!["loopback".into()],
            account: None,
            models: Vec::new(),
            modes: vec!["agent".into()],
        };
        store.update(cx, |s, cx| {
            s.seed_for_test("proj-card", sample_running_wb(), vec![needs_auth], cx);
        });
        store.read_with(cx, |s, _| {
            assert_eq!(
                cloud_setup_card_model(s, "proj-card"),
                Some(CloudSetupCardModel::TwoStep {
                    cli: CliAgentId::Claude,
                    agent_name: "Claude Code".into(),
                    version_hint: Some("2.1.337".into()),
                    install: SetupInstallStep::Done,
                    auth: SetupAuthStep::ReadyToSignIn {
                        prefers_device_code: false,
                        expired: false,
                        error: None,
                    },
                })
            );
        });

        // 3. Unknown status -> CheckingStatus with unknown_status = true (never ReadyToSignIn)
        let unknown = DiscoveredCloudCliAgent {
            id: "claude".into(),
            name: "Claude Code".into(),
            tier: 1,
            installed: true,
            installable: true,
            binary_path: Some("/home/node/.local/bin/claude".into()),
            version: Some("2.1.337".into()),
            installed_version: Some("2.1.337".into()),
            wanted_version: Some("2.1.337".into()),
            needs_update: false,
            auth_state: "unknown".into(),
            auth_methods: vec!["loopback".into()],
            account: None,
            models: Vec::new(),
            modes: vec!["agent".into()],
        };
        store.update(cx, |s, cx| {
            s.seed_for_test("proj-card", sample_running_wb(), vec![unknown], cx);
        });
        store.read_with(cx, |s, _| {
            assert_eq!(
                cloud_setup_card_model(s, "proj-card"),
                Some(CloudSetupCardModel::CheckingStatus {
                    cli: CliAgentId::Claude,
                    agent_name: "Claude Code".into(),
                    unknown_status: true,
                })
            );
        });

        // 4. Logged in -> card disappears (None)
        let logged_in = DiscoveredCloudCliAgent {
            id: "claude".into(),
            name: "Claude Code".into(),
            tier: 1,
            installed: true,
            installable: true,
            binary_path: Some("/home/node/.local/bin/claude".into()),
            version: Some("2.1.337".into()),
            installed_version: Some("2.1.337".into()),
            wanted_version: Some("2.1.337".into()),
            needs_update: false,
            auth_state: "logged_in".into(),
            auth_methods: vec!["loopback".into()],
            account: None,
            models: Vec::new(),
            modes: vec!["agent".into()],
        };
        store.update(cx, |s, cx| {
            s.seed_for_test("proj-card", sample_running_wb(), vec![logged_in], cx);
        });
        store.read_with(cx, |s, _| {
            assert_eq!(cloud_setup_card_model(s, "proj-card"), None);
        });
    }

    #[gpui::test]
    fn selecting_uninstalled_cli_auto_installs_and_advances_to_step_two(
        cx: &mut gpui::TestAppContext,
    ) {
        let transport = ScriptedTransport::new(vec![
            Ok(serde_json::json!({
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "binary_path": "/home/node/.local/bin/codex",
                "version": "codex-cli 0.174.0",
                "installed_version": "0.174.0",
                "wanted_version": "0.174.0",
                "needs_update": false,
                "auth_state": "needs_auth",
                "auth_methods": ["device_code", "loopback"],
                "models": []
            })),
            Ok(serde_json::json!({
                "agents": [{
                    "id": "codex",
                    "name": "Codex",
                    "tier": 1,
                    "installed": true,
                    "installable": true,
                    "binary_path": "/home/node/.local/bin/codex",
                    "version": "codex-cli 0.174.0",
                    "installed_version": "0.174.0",
                    "wanted_version": "0.174.0",
                    "needs_update": false,
                    "auth_state": "needs_auth",
                    "auth_methods": ["device_code", "loopback"]
                }]
            })),
        ]);
        let store = cx.new(|_| PersonalAgentStore::default());
        let uninstalled_codex = DiscoveredCloudCliAgent {
            id: "codex".into(),
            name: "Codex".into(),
            tier: 1,
            installed: false,
            installable: true,
            binary_path: None,
            version: None,
            installed_version: None,
            wanted_version: Some("0.174.0".into()),
            needs_update: false,
            auth_state: "not_installed".into(),
            auth_methods: vec!["device_code".into(), "loopback".into()],
            account: None,
            models: Vec::new(),
            modes: vec!["agent".into()],
        };
        store.update(cx, |s, cx| {
            let t: Arc<dyn crate::workspace::cloud::services::Transport> = transport.clone();
            s.set_client_factory(Some(Arc::new(move || Some(Client::new(t.clone())))));
            s.seed_for_test("proj-auto", sample_running_wb(), vec![uninstalled_codex], cx);
            s.select_agent("proj-auto", Some(CliAgentId::Codex), cx);
        });
        cx.run_until_parked();

        store.read_with(cx, |s, _| {
            assert_eq!(
                cloud_setup_card_model(s, "proj-auto"),
                Some(CloudSetupCardModel::TwoStep {
                    cli: CliAgentId::Codex,
                    agent_name: "Codex".into(),
                    version_hint: Some("0.174.0".into()),
                    install: SetupInstallStep::Done,
                    auth: SetupAuthStep::ReadyToSignIn {
                        prefers_device_code: true,
                        expired: false,
                        error: None,
                    },
                })
            );
        });
    }
}
