//! Global UI store, lazy wake/discovery/install lifecycle, and execd/legacy
//! turn execution for Cloud Agent Compute.

use super::errors::{
    WakeError, format_api_error, format_wake_error, is_not_running_conflict,
    is_transient_open_error, log_personal_agent_error, should_fallback_to_legacy_http,
    wb_phase_tag,
};
use super::login::ActiveOAuthFlow;
use super::{
    cli_label, cloud_byo_agent_from_installation_id, reasoning_effort_as_str,
    reasoning_effort_from_str,
};
use crate::agent::agent_error::AgentError;
use crate::agent::host::remote_byo::{
    RemoteByoInspection, RemoteByoTurnRequest, RemoteByoUpdate, RemoteExecConnector,
    RemoteExecTransport, RemoteProcessConfig, ScreenSocketExecTransport, inspect_remote_byo_local,
    run_remote_byo_turn_local,
};
use crate::cloud::auth::{Broker, Cancellation, model::Binding};
use crate::features::chat_session::{
    AgentSessionControl, AgentSessionControlId, AgentSessionControlOption,
};
use crate::features::cloud::clients::personal_agent_client;
use crate::localization::t;
use crate::workspace::cloud::agent_compute_api::{
    CliAgentId, Client, DiscoveredCloudCliAgent, PersonalAgentExecTicket, PersonalAgentRunRequest,
    PersonalAgentRunResult, PersonalAgentWorkbench, ReasoningEffort,
};
use crate::workspace::cloud::services::Error as ServiceError;
use gpui::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

const WAKE_POLL_INTERVAL: Duration = Duration::from_secs(2);
const WAKE_TIMEOUT: Duration = Duration::from_secs(180);

/// Lifecycle state of the caller's Personal Agent VM in one Cloud Project.
// One per Cloud Project; boxing `Running` would only add an allocation.
#[allow(clippy::large_enum_variant)]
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
    /// The person asked to sign `cli` in here; [`PersonalAgentStore::advance_setup`]
    /// takes the next step after every lifecycle change until it is signed in.
    pub sign_in_requested: Option<CliAgentId>,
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
                .filter(|e| {
                    active_model_efforts
                        .iter()
                        .any(|r| r.eq_ignore_ascii_case(e))
                })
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

#[allow(dead_code)] // Not wired up yet (or only used by tests).
pub(super) type ClientFactory = Arc<dyn Fn() -> Option<Client> + Send + Sync>;
#[cfg(test)]
pub(super) type BrowserOpener = Arc<dyn Fn(&str) -> std::result::Result<(), String> + Send + Sync>;

/// Window-shared store managing Personal BYO Agent VM status, discovery, OAuth
/// sign-in, and model/effort selections per Cloud Project.
#[derive(Default)]
pub struct PersonalAgentStore {
    pub(super) projects: HashMap<String, ProjectPersonalAgent>,
    #[cfg(test)]
    pub(super) client_factory: Option<ClientFactory>,
    #[cfg(test)]
    pub(super) browser_opener: Option<BrowserOpener>,
}

pub(super) struct GlobalPersonalAgent(pub(super) Entity<PersonalAgentStore>);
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

pub(super) fn open_and_wait_until_running_detailed(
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
            &[
                ("project", project_id),
                ("state", &wb.state),
                ("error", error),
            ],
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
pub(super) fn discover_and_inspect_all(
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
    /// Tests: a turn whose updates a script sends; `stop` hears the Stop.
    #[cfg(test)]
    pub(crate) fn scripted(
        updates: async_channel::Receiver<RemoteByoUpdate>,
        stop: tokio::sync::oneshot::Sender<()>,
    ) -> Self {
        Self {
            updates,
            stop_tx: Some(stop),
            cancel: Cancellation::default(),
            used_legacy_http: Arc::new(AtomicBool::new(false)),
        }
    }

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
                    let message =
                        res.stderr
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

impl PersonalAgentStore {
    #[cfg(test)]
    pub fn set_client_factory(&mut self, factory: Option<ClientFactory>) {
        self.client_factory = factory;
    }

    #[cfg(test)]
    pub fn set_browser_opener(&mut self, opener: Option<BrowserOpener>) {
        self.browser_opener = opener;
    }

    /// Opens `url` in the person's browser (a test double under `cfg(test)`).
    pub(super) fn open_browser(&self, url: &str) -> std::result::Result<(), String> {
        #[cfg(test)]
        if let Some(opener) = &self.browser_opener {
            return opener(url);
        }
        crate::platform::desktop::open_url(url)
    }

    pub(super) fn client(&self, cx: &App) -> Option<Client> {
        #[cfg(test)]
        if let Some(factory) = &self.client_factory {
            return factory();
        }
        personal_agent_client(cx)
    }

    pub(super) fn broker_and_binding(&self, cx: &App) -> Option<(Arc<Broker>, Binding)> {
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
    /// One sentence for a send that has to wait on `cli` (the status row's
    /// words, so both say the same thing).
    pub fn readiness_notice(&self, project_id: &str, cli: CliAgentId, computer: &str) -> String {
        super::status_row::cloud_status_row_for(self, project_id, cli, computer, true)
            .map(|row| match row.hint {
                Some(hint) => format!("{} · {hint}", row.text),
                None => row.text,
            })
            .unwrap_or_default()
    }

    /// `cli` is signed in on a cloud computer other than `project_id`.
    pub fn signed_in_elsewhere(&self, project_id: &str, cli: CliAgentId) -> bool {
        self.projects
            .iter()
            .any(|(id, project)| id != project_id && project.is_cli_logged_in(cli))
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
                s.advance_setup(&project, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn start_busy_ticker(&self, project_id: &str, cx: &mut Context<Self>) {
        let project = project_id.to_owned();
        cx.spawn(async move |this, cx| {
            for _ in 0..420 {
                cx.background_executor().timer(Duration::from_secs(1)).await;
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
                s.advance_setup(&project, cx);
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
        if entry.sign_in_requested.is_some() && entry.sign_in_requested != agent {
            entry.sign_in_requested = None;
        }
        // A sign-in still waiting for another CLI stops polling once the
        // person moves on.
        if entry
            .auth_in_flight
            .as_ref()
            .is_some_and(|active| Some(active.cli) != agent)
        {
            self.cancel_oauth_login(project_id, cx);
        }
        let entry = self.projects.entry(project_id.to_owned()).or_default();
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
    fn maybe_trigger_auto_install_or_update(&mut self, project_id: &str, cx: &mut Context<Self>) {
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

    /// Installs the catalog-pinned `cli` into `/home/node/.local` inside the
    /// caller's Personal Agent VM.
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
                        if let Some(existing) =
                            entry.agents.iter_mut().find(|a| a.id == installed_agent.id)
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
                s.advance_setup(&project, cx);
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

    /// Dev captures (`cloud-byo:<state>`): `project_id`'s computer is running,
    /// its catalog offers the three CLIs, and the chosen one stands at
    /// `state`: `menu` / `needs` (Codex never signed in here), `preparing`
    /// (Codex installing, sign-in asked for), `code` (Codex device code),
    /// `authorize` (Claude Code's browser sign-in), `failed`, or `ready`.
    /// Sets fields only; nothing reaches the network.
    #[cfg(feature = "dev-capture")]
    pub fn lab_state(&mut self, project_id: &str, state: &str, cx: &mut Context<Self>) {
        use crate::workspace::cloud::agent_compute_api::{CloudCliAuthMethod, CloudCliModel};
        let cli = if state == "authorize" {
            CliAgentId::Claude
        } else {
            CliAgentId::Codex
        };
        let model = |id: &str, label: &str, is_default: bool| CloudCliModel {
            id: id.into(),
            label: label.into(),
            is_default,
            ..Default::default()
        };
        let codex = match state {
            "ready" => DiscoveredCloudCliAgent {
                auth_state: "logged_in".into(),
                models: vec![
                    model("gpt-5.4", "GPT-5.4", true),
                    model("gpt-5.4-mini", "GPT-5.4 mini", false),
                ],
                installed: true,
                ..Default::default()
            },
            "preparing" => DiscoveredCloudCliAgent {
                auth_state: "not_installed".into(),
                ..Default::default()
            },
            _ => DiscoveredCloudCliAgent {
                auth_state: "logged_out".into(),
                installed: true,
                ..Default::default()
            },
        };
        let offered =
            |id: &str, name: &str, base: DiscoveredCloudCliAgent| DiscoveredCloudCliAgent {
                id: id.into(),
                name: name.into(),
                tier: 1,
                installable: true,
                ..base
            };
        let not_installed = || DiscoveredCloudCliAgent {
            auth_state: "not_installed".into(),
            ..Default::default()
        };
        let claude = if state == "authorize" {
            DiscoveredCloudCliAgent {
                auth_state: "logged_out".into(),
                installed: true,
                ..Default::default()
            }
        } else {
            not_installed()
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.vm_state = PersonalVmState::Running(PersonalAgentWorkbench {
            id: "wb-lab".into(),
            state: "running".into(),
            ..Default::default()
        });
        entry.apply_discovered_agents(vec![
            offered("codex", "Codex", codex),
            offered("claude", "Claude Code", claude),
            offered("copilot", "GitHub Copilot", not_installed()),
        ]);
        entry.selected_agent = Some(cli);
        match state {
            "preparing" => {
                entry.installing = Some(cli);
                entry.install_started_at = Some(Instant::now());
                entry.sign_in_requested = Some(cli);
            }
            "code" | "authorize" => {
                entry.auth_in_flight = Some(ActiveOAuthFlow {
                    cli,
                    method: if state == "code" {
                        CloudCliAuthMethod::DeviceCode
                    } else {
                        CloudCliAuthMethod::Loopback
                    },
                    cancel: Default::default(),
                    auth_url: Some(if state == "code" {
                        "https://auth.openai.com/codex/device".into()
                    } else {
                        "https://claude.ai/oauth/authorize".into()
                    }),
                    user_code: (state == "code").then(|| "K7QF-29XMP".into()),
                });
            }
            "failed" => {
                entry.last_error = Some(t("cloud.agentCompute.error.startFailed").to_owned());
            }
            _ => {}
        }
        cx.notify();
    }
}

impl ProjectPersonalAgent {
    pub(super) fn apply_discovered_agents(&mut self, agents: Vec<DiscoveredCloudCliAgent>) {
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
