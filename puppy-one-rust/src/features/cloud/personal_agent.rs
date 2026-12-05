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

use crate::agent::connections::legacy_local_agent_inventory::Installation;
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::cloud::auth::Cancellation;
use crate::features::cloud::agent::hosted_installation;
use crate::features::cloud::clients::personal_agent_client;
use crate::features::desktop_agent::{
    AgentSessionControl, AgentSessionControlId, AgentSessionControlOption,
    session_menu::{self, AgentChoice, SessionMenu, SessionMenuNotice},
};
use crate::localization::{Arg, t, tf};
use crate::ui::form_input::TextInput;
use crate::workspace::cloud::personal_agent::{
    CliAgentId, Client, DiscoveredCloudCliAgent, LoopbackRelayError, OAuthFlowError,
    PersonalAgentRunRequest, PersonalAgentRunResult, PersonalAgentWorkbench, ReasoningEffort,
    complete_oauth_via_loopback,
};
use crate::workspace::cloud::services::Error as ServiceError;
use gpui::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const WAKE_POLL_INTERVAL: Duration = Duration::from_secs(2);
const WAKE_TIMEOUT: Duration = Duration::from_secs(180);
const OAUTH_TIMEOUT: Duration = Duration::from_secs(180);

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

/// Per-project cached state for the caller's Personal BYO Agent VM.
#[derive(Clone, Default)]
pub struct ProjectPersonalAgent {
    pub vm_state: PersonalVmState,
    pub discovering: bool,
    pub discovered: bool,
    pub agents: Vec<DiscoveredCloudCliAgent>,
    pub inspected: HashSet<CliAgentId>,
    pub auth_in_flight: Option<(CliAgentId, Cancellation)>,
    pub installing: Option<CliAgentId>,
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
        let Some(agent) = self.discovered_cli(cli).filter(|a| a.is_logged_in()) else {
            return Vec::new();
        };
        if agent.models.is_empty() {
            return Vec::new();
        }
        let chosen_model = self
            .selected_models
            .get(&cli)
            .filter(|id| agent.models.iter().any(|m| &m.id == *id))
            .cloned()
            .or_else(|| agent.models.first().map(|m| m.id.clone()));

        let model_options: Vec<AgentSessionControlOption> = agent
            .models
            .iter()
            .map(|m| {
                let default_effort = m
                    .reasoning
                    .iter()
                    .find(|e| e.eq_ignore_ascii_case("medium"))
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

        let active_model_efforts = chosen_model
            .as_deref()
            .and_then(|id| agent.models.iter().find(|m| m.id == id))
            .map(|m| m.reasoning.clone())
            .unwrap_or_default();

        let mut controls = vec![AgentSessionControl {
            id: AgentSessionControlId::Model,
            value: chosen_model,
            options: model_options,
        }];

        if !active_model_efforts.is_empty() {
            let default_effort = active_model_efforts
                .iter()
                .find(|e| e.eq_ignore_ascii_case("medium"))
                .or_else(|| active_model_efforts.first())
                .cloned();
            let chosen_effort = self
                .selected_efforts
                .get(&cli)
                .map(|e| reasoning_effort_as_str(*e).to_owned())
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

/// Window-shared store managing Personal BYO Agent VM status, discovery, OAuth
/// sign-in, and model/effort selections per Cloud Project.
#[derive(Default)]
pub struct PersonalAgentStore {
    projects: HashMap<String, ProjectPersonalAgent>,
    #[cfg(test)]
    client_factory: Option<ClientFactory>,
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

#[derive(Debug)]
enum WakeError {
    Api(ServiceError),
    Operation(String),
    TimedOut { state: String, phase: Option<String> },
}

fn format_wake_error(err: WakeError) -> String {
    match err {
        WakeError::Api(api) => format_api_error(api),
        WakeError::Operation(code) => format!("Personal Agent VM failed to start ({code})."),
        WakeError::TimedOut { state, phase } => match phase {
            Some(phase) => format!(
                "Personal Agent VM timed out while starting ({state}/{phase}). Please retry."
            ),
            None => format!("Personal Agent VM timed out while starting ({state}). Please retry."),
        },
    }
}

fn open_and_wait_until_running_detailed(
    client: &Client,
    project_id: &str,
) -> std::result::Result<PersonalAgentWorkbench, WakeError> {
    let wb = client.open(project_id).map_err(WakeError::Api)?;
    if wb.is_running() {
        return Ok(wb);
    }
    if let Some(error) = wb.operation_error() {
        crate::platform::diagnostics::note(
            "[personal-agent] open operation failed",
            &[("project", project_id), ("state", &wb.state), ("error", error)],
        );
        return Err(WakeError::Operation(error.to_owned()));
    }
    let deadline = Instant::now() + WAKE_TIMEOUT;
    let mut latest = wb;
    while Instant::now() < deadline && latest.is_waking() {
        std::thread::sleep(WAKE_POLL_INTERVAL);
        match client.status(project_id).map_err(WakeError::Api)? {
            Some(next) if next.is_running() => return Ok(next),
            Some(next) => {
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
                latest = next;
            }
            None => {}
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
    open_and_wait_until_running_detailed(client, project_id).map_err(|err| match err {
        WakeError::Api(api) => api,
        WakeError::Operation(_) | WakeError::TimedOut { .. } => ServiceError::Unavailable,
    })
}

/// Discovers installed CLIs and enriches each installed CLI with `inspect_agent`
/// model & reasoning capabilities.
fn discover_and_inspect_all(
    client: &Client,
    project_id: &str,
) -> std::result::Result<Vec<DiscoveredCloudCliAgent>, ServiceError> {
    let mut agents = client.discover_agents(project_id)?;
    for agent in &mut agents {
        if !agent.installed {
            continue;
        }
        let Some(cli) = cloud_byo_agent_from_installation_id(&agent.id) else {
            continue;
        };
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
        Err(ServiceError::Status(409)) if vm_known_running => {
            open_and_wait_until_running(client, project_id).map_err(format_api_error)?;
            client.run_turn(project_id, req).map_err(format_api_error)
        }
        Err(err) => Err(format_api_error(err)),
    }
}

fn format_api_error(err: ServiceError) -> String {
    match err {
        ServiceError::Status(401) => "Sign in to PuppyOne Cloud first.".to_owned(),
        ServiceError::Status(code) => format!("Server returned HTTP {code}"),
        ServiceError::Invalid(ctx) => format!("Unexpected server response ({ctx})"),
        ServiceError::Unknown => "Request outcome was unknown. Please retry.".to_owned(),
        ServiceError::Unavailable => "Personal Agent VM is temporarily unavailable.".to_owned(),
        ServiceError::BillingDisabled => {
            "Cloud billing is not enabled for this workspace.".to_owned()
        }
        ServiceError::ProjectLimitReached => "Project limit reached for this workspace.".to_owned(),
    }
}

fn format_oauth_error(err: OAuthFlowError) -> String {
    match err {
        OAuthFlowError::MissingAuthUrl => {
            "Could not obtain an authorization URL from the Personal Agent VM.".to_owned()
        }
        OAuthFlowError::UnsupportedMode(mode) => {
            format!("This CLI requires interactive sign-in mode ({mode}) in the browser.")
        }
        OAuthFlowError::Relay(LoopbackRelayError::TimedOut) => {
            "Browser sign-in timed out. Please retry.".to_owned()
        }
        OAuthFlowError::Relay(LoopbackRelayError::BindFailed(msg)) => {
            format!("Could not bind local OAuth callback port: {msg}")
        }
        OAuthFlowError::Relay(LoopbackRelayError::Cancelled) => "Sign-in cancelled.".to_owned(),
        OAuthFlowError::Relay(LoopbackRelayError::MalformedRequest) => {
            "Received malformed OAuth redirect.".to_owned()
        }
        OAuthFlowError::Relay(LoopbackRelayError::Io(msg)) => {
            format!("Local OAuth relay error: {msg}")
        }
        OAuthFlowError::BrowserOpen(msg) => format!("Could not open browser: {msg}"),
        OAuthFlowError::Api(err) => format_api_error(err),
    }
}

impl PersonalAgentStore {
    #[cfg(test)]
    pub fn set_client_factory(&mut self, factory: Option<ClientFactory>) {
        self.client_factory = factory;
    }

    fn client(&self, cx: &App) -> Option<Client> {
        #[cfg(test)]
        if let Some(factory) = &self.client_factory {
            return factory();
        }
        personal_agent_client(cx)
    }

    /// Cancels in-flight OAuth listeners and drops all cached Personal Agent
    /// state (called when the user signs out or switches accounts).
    pub fn clear_all(&mut self, cx: &mut Context<Self>) {
        for project in self.projects.values_mut() {
            if let Some((_, cancel)) = project.auth_in_flight.take() {
                cancel.cancel();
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
        let key = match self.projects.get(project_id) {
            Some(project) if project.installing == Some(cli) => "cloud.personalAgent.installing",
            Some(project)
                if project
                    .discovered_cli(cli)
                    .is_some_and(|agent| !agent.installed) =>
            {
                "cloud.personalAgent.installRequiredNotice"
            }
            _ => "cloud.personalAgent.signInRequiredNotice",
        };
        tf(key, &[("agent", Arg::Text(agent_name))])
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
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.vm_state = PersonalVmState::Waking;
        entry.last_error = None;
        let project = project_id.to_owned();
        cx.notify();

        let project_bg = project.clone();
        let task = cx.background_executor().spawn(async move {
            let wb = open_and_wait_until_running_detailed(&client, &project_bg)?;
            let agents = discover_and_inspect_all(&client, &project_bg).map_err(WakeError::Api)?;
            Ok::<_, WakeError>((wb, agents))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                entry.discovering = false;
                match result {
                    Ok((wb, agents)) => {
                        entry.vm_state = PersonalVmState::Running(wb);
                        entry.apply_discovered_agents(agents);
                        entry.last_error = None;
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

    /// Re-runs `discover_agents` + `inspect_agent` against an already running VM.
    pub fn refresh_agents(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if self.projects.get(project_id).is_some_and(|e| e.discovering) {
            return;
        }
        let Some(client) = self.client(cx) else {
            return;
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.discovering = true;
        entry.last_error = None;
        let project = project_id.to_owned();
        cx.notify();

        let project_bg = project.clone();
        let task = cx
            .background_executor()
            .spawn(async move { discover_and_inspect_all(&client, &project_bg) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                entry.discovering = false;
                match result {
                    Ok(agents) => {
                        entry.apply_discovered_agents(agents);
                        entry.last_error = None;
                    }
                    Err(err) if Client::is_route_missing(&err) => {
                        entry.vm_state = PersonalVmState::Unsupported;
                        entry.selected_agent = None;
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
        }
    }

    /// Selects a model or reasoning effort for the active BYO CLI in `project_id`.
    pub fn select_control(
        &mut self,
        project_id: &str,
        id: AgentSessionControlId,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.projects.get_mut(project_id) else {
            return;
        };
        let Some(cli) = entry.selected_agent else {
            return;
        };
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

    /// Starts one-click browser PKCE OAuth for `cli` inside the caller's own
    /// Personal Agent VM via [`complete_oauth_via_loopback`].
    pub fn start_oauth_login(&mut self, project_id: &str, cli: CliAgentId, cx: &mut Context<Self>) {
        let Some(client) = self.client(cx) else {
            return;
        };
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        if let Some((_, prev)) = entry.auth_in_flight.take() {
            prev.cancel();
        }
        let cancel = Cancellation::default();
        let vm_running = entry.is_vm_running();
        entry.auth_in_flight = Some((cli, cancel.clone()));
        entry.last_error = None;
        let project = project_id.to_owned();
        cx.notify();

        let project_bg = project.clone();
        let task = cx.background_executor().spawn(async move {
            let woken = if vm_running {
                None
            } else {
                Some(
                    open_and_wait_until_running(&client, &project_bg)
                        .map_err(OAuthFlowError::Api)?,
                )
            };
            if cancel.is_cancelled() {
                return Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled));
            }
            let start = client
                .start_auth(&project_bg, cli)
                .map_err(OAuthFlowError::Api)?;
            if start.callback_port.is_none() {
                if let Some(url) = start.auth_url.as_deref().filter(|u| !u.trim().is_empty()) {
                    let _ = crate::platform::desktop::open_url(url);
                }
                return Err(OAuthFlowError::UnsupportedMode(start.mode));
            }
            let completed = complete_oauth_via_loopback(
                &client,
                &project_bg,
                cli,
                &start,
                OAUTH_TIMEOUT,
                &cancel,
                |url| crate::platform::desktop::open_url(url),
            )?;
            Ok::<(Option<PersonalAgentWorkbench>, bool), OAuthFlowError>((
                woken,
                completed.is_logged_in(),
            ))
        });

        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                let still_matching = entry
                    .auth_in_flight
                    .as_ref()
                    .is_some_and(|(active_cli, _)| *active_cli == cli);
                if still_matching {
                    entry.auth_in_flight = None;
                }
                match result {
                    Ok((woken, logged_in)) => {
                        if let Some(wb) = woken {
                            entry.vm_state = PersonalVmState::Running(wb);
                        }
                        if logged_in {
                            entry.last_error = None;
                            s.refresh_agents(&project, cx);
                            return;
                        }
                        entry.last_error = Some(
                            "Authorization completed, but CLI still reports logged out.".to_owned(),
                        );
                    }
                    Err(OAuthFlowError::Relay(LoopbackRelayError::Cancelled)) => {
                        // User explicitly cancelled; keep UI clean.
                    }
                    Err(err) => {
                        entry.last_error = Some(format_oauth_error(err));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Cancels any in-flight OAuth loopback listener for `project_id`.
    pub fn cancel_oauth_login(&mut self, project_id: &str, cx: &mut Context<Self>) {
        if let Some(entry) = self.projects.get_mut(project_id)
            && let Some((_, cancel)) = entry.auth_in_flight.take()
        {
            cancel.cancel();
            cx.notify();
        }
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
        entry.last_error = None;
        let project = project_id.to_owned();
        cx.notify();

        let project_bg = project.clone();
        let task = cx
            .background_executor()
            .spawn(async move { client.install_agent(&project_bg, cli) });

        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                let entry = s.projects.entry(project.clone()).or_default();
                entry.installing = None;
                match result {
                    Ok(_) => {
                        entry.last_error = None;
                        s.refresh_agents(&project, cx);
                        return;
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
                if agent.is_logged_in()
                    && !self.selected_models.contains_key(&cli)
                    && let Some(first) = agent.models.first()
                {
                    self.selected_models.insert(cli, first.id.clone());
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
    } else if project.discovered_cli(cli).is_some_and(|a| !a.installed) {
        Some(t("cloud.personalAgent.notInstalledChip").to_owned())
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

/// Builds the complete [`SessionMenu`] for a Cloud Computer (shared between the
/// L1 Hero Composer and active [`crate::features::cloud::agent::CloudAgentConversation`]s).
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
            message: SharedString::default(),
            action_label: None,
            on_action: None,
            loading: false,
            is_error: false,
            selector: "cloud-hosted-notice",
        });
    };

    let badge = Some(t("cloud.personalAgent.personalQuota").into());
    let agent_name = cli_label(cli);

    // 1. OAuth sign-in currently waiting on browser redirect.
    if project
        .auth_in_flight
        .as_ref()
        .is_some_and(|(active, _)| *active == cli)
    {
        let store = store_entity.clone();
        let pid = project_id.to_owned();
        return Some(SessionMenuNotice {
            badge,
            message: t("cloud.personalAgent.waitingAuth").into(),
            action_label: Some(t("cloud.personalAgent.cancelAuth").into()),
            on_action: Some(Rc::new(move |_, cx| {
                store.update(cx, |s, cx| s.cancel_oauth_login(&pid, cx));
            })),
            loading: true,
            is_error: false,
            selector: "cloud-byo-auth-waiting",
        });
    }

    // 2. Tier-2 CLI currently installing.
    if project.installing == Some(cli) {
        return Some(SessionMenuNotice {
            badge,
            message: tf(
                "cloud.personalAgent.installing",
                &[("agent", Arg::Text(agent_name.to_owned()))],
            )
            .into(),
            action_label: None,
            on_action: None,
            loading: true,
            is_error: false,
            selector: "cloud-byo-installing",
        });
    }

    // 3. VM waking / checking / discovering CLIs.
    if project.is_busy_loading() {
        let key = match project.vm_state {
            PersonalVmState::Waking => "cloud.personalAgent.waking",
            PersonalVmState::Checking => "cloud.personalAgent.checking",
            _ => "cloud.personalAgent.discovering",
        };
        return Some(SessionMenuNotice {
            badge,
            message: t(key).into(),
            action_label: None,
            on_action: None,
            loading: true,
            is_error: false,
            selector: "cloud-byo-loading",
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
            .is_some_and(|a| a.installed && !a.is_logged_in());
        return Some(SessionMenuNotice {
            badge,
            message: error.to_owned().into(),
            action_label: Some(
                t(if retry_sign_in {
                    "cloud.personalAgent.signInButton"
                } else {
                    "cloud.personalAgent.retry"
                })
                .into(),
            ),
            on_action: Some(Rc::new(move |_, cx| {
                store.update(cx, |s, cx| {
                    if retry_sign_in {
                        s.start_oauth_login(&pid, cli, cx);
                    } else {
                        s.ensure_ready(&pid, cx);
                    }
                });
            })),
            loading: false,
            is_error: true,
            selector: "cloud-byo-error",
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
                loading: false,
                is_error: false,
                selector: "cloud-byo-not-installed",
            });
        }

        if !discovered.is_logged_in() {
            let store = store_entity.clone();
            let pid = project_id.to_owned();
            return Some(SessionMenuNotice {
                badge,
                message: tf(
                    "cloud.personalAgent.signInHint",
                    &[("agent", Arg::Text(agent_name.to_owned()))],
                )
                .into(),
                action_label: Some(t("cloud.personalAgent.signInButton").into()),
                on_action: Some(Rc::new(move |_, cx| {
                    store.update(cx, |s, cx| s.start_oauth_login(&pid, cli, cx));
                })),
                loading: false,
                is_error: false,
                selector: "cloud-byo-sign-in",
            });
        }

        // Logged in! Keep the badge pill in the header and let SessionMenu
        // render the flat model list + reasoning slider.
        return Some(SessionMenuNotice {
            badge,
            message: SharedString::default(),
            action_label: None,
            on_action: None,
            loading: false,
            is_error: false,
            selector: "cloud-byo-ready",
        });
    }

    // 6. Idle / not yet discovered: offer Sign in / wake button.
    let store = store_entity.clone();
    let pid = project_id.to_owned();
    Some(SessionMenuNotice {
        badge,
        message: tf(
            "cloud.personalAgent.signInHint",
            &[("agent", Arg::Text(agent_name.to_owned()))],
        )
        .into(),
        action_label: Some(t("cloud.personalAgent.signInButton").into()),
        on_action: Some(Rc::new(move |_, cx| {
            store.update(cx, |s, cx| s.start_oauth_login(&pid, cli, cx));
        })),
        loading: false,
        is_error: false,
        selector: "cloud-byo-idle",
    })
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
            auth_state: if logged_in {
                "logged_in".into()
            } else {
                "logged_out".into()
            },
            models: vec![
                CloudCliModel {
                    id: "gpt-5.4".into(),
                    label: "GPT-5.4".into(),
                    reasoning: vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()],
                },
                CloudCliModel {
                    id: "gpt-5.3-codex".into(),
                    label: "GPT-5.3 Codex".into(),
                    reasoning: vec!["medium".into(), "high".into()],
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
            auth_state: "not_installed".into(),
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
}
