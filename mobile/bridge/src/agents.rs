//! The user's own CLIs (Claude Code, Codex, GitHub Copilot, …) on each cloud
//! computer, driven by core's sans-IO [`PersonalAgents`] state machine.
//!
//! Every action mutates [`PersonalAgents`], emits a change wakeup through
//! `Wake::channel()`, hands any one-time device code to the app to display and
//! copy, and runs blocking [`Job`]s on background threads (ticking every second
//! during long wake / install jobs so the UI can show elapsed time).
//!
//! Mobile currently enables **device-code** sign-in only; browser loopback
//! (`127.0.0.1`) redirects remain disabled until verified on physical devices.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use po_contracts::wake::Wake;
use po_session::features::chat_session::domain::session_controls::AgentSessionControlId;
use po_session::features::session_ports::cloud_byo::agent_compute::{
    Access, Job, Pace, PersonalAgentSelection, PersonalAgents, PersonalVmState, StatusAction,
    StatusTone, Step, cloud_status_row_model, starter,
};
use po_session::features::session_ports::cloud_byo::{
    ByoExecContext, cli_icon_key, cli_label, default_cloud_byo_agents, reasoning_effort_as_str,
};
use po_workspace::cloud::auth::Cancellation;
use po_workspace::workspace::cloud::{agent_compute_api, services};

use crate::Shared;

/// The app's listener for Personal BYO CLI state changes, clipboard codes, and
/// browser URLs; called on background threads.
#[uniffi::export(with_foreign)]
pub trait AgentsEvents: Send + Sync {
    /// State for `computer_id` changed: read [`MobileAgents::computer_info`].
    fn changed(&self, computer_id: String);
    /// Put `code` on the device clipboard and show it to the user.
    fn copy_code(&self, computer_id: String, code: String);
    /// Open `url` in the system browser (`UIApplication.open` / `Intent.ACTION_VIEW`).
    fn open_url(&self, url: String);
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentStatusTone {
    Busy,
    Waiting,
    Failed,
}

#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum AgentStatusAction {
    SignIn { label: String },
    Copy,
    Reopen,
    Retry,
}

/// Core's [`CloudStatusRow`] projected for SwiftUI / Compose, together with
/// elapsed seconds for long wake / install jobs and any waiting sign-in URL.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct AgentStatusInfo {
    pub cli_id: String,
    pub tone: AgentStatusTone,
    pub text: String,
    pub hint: Option<String>,
    pub code: Option<String>,
    pub auth_url: Option<String>,
    pub actions: Vec<AgentStatusAction>,
    /// Elapsed seconds while waking the computer or installing the CLI.
    pub elapsed_secs: Option<u64>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct AgentModelInfo {
    pub id: String,
    pub label: String,
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
    pub is_default: bool,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct CliAgentInfo {
    /// Canonical id (`"claude"`, `"codex"`, `"copilot"`, …).
    pub id: String,
    pub label: String,
    pub icon_key: String,
    pub installed: bool,
    pub installable: bool,
    pub logged_in: bool,
    pub supports_device_code: bool,
    pub selected: bool,
    pub selected_model: Option<String>,
    pub selected_effort: Option<String>,
    pub models: Vec<AgentModelInfo>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct ComputerAgentsInfo {
    pub computer_id: String,
    /// `None` = Hosted Puppyone Agent; `Some(cli_id)` = Personal BYO CLI.
    pub selected_cli: Option<String>,
    pub unsupported: bool,
    pub busy: bool,
    pub vm_running: bool,
    /// Elapsed seconds for any active wake or install job on this computer.
    pub elapsed_secs: Option<u64>,
    pub clis: Vec<CliAgentInfo>,
    pub status: Option<AgentStatusInfo>,
}

type AccessProvider = Arc<dyn Fn() -> Option<Access> + Send + Sync>;

struct ListenerHandle {
    events: Arc<dyn AgentsEvents>,
    wake: Wake,
    dirty: Arc<Mutex<HashSet<String>>>,
    closed: Arc<AtomicBool>,
}

impl ListenerHandle {
    fn new(events: Arc<dyn AgentsEvents>) -> Arc<Self> {
        let (wake, changes) = Wake::channel();
        let dirty: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
        let closed = Arc::new(AtomicBool::new(false));
        let stop = closed.clone();
        let dirty_thread = dirty.clone();
        let events_thread = events.clone();
        std::thread::spawn(move || {
            while changes.recv_blocking().is_ok() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let ids: Vec<String> = dirty_thread.lock().unwrap().drain().collect();
                for id in ids {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    events_thread.changed(id);
                }
            }
        });
        Arc::new(Self {
            events,
            wake,
            dirty,
            closed,
        })
    }

    fn notify(&self, computer_id: &str) {
        if self.closed.load(Ordering::SeqCst) {
            return;
        }
        self.dirty.lock().unwrap().insert(computer_id.to_owned());
        self.wake.notify();
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.wake.notify();
    }
}

/// Shared BYO CLI state owned by [`Shared`] (or a test harness) and exposed to
/// the mobile UI through [`MobileAgents`].
pub(crate) struct AgentsCore {
    agents: Mutex<PersonalAgents>,
    access: Mutex<Option<AccessProvider>>,
    listener: Mutex<Option<Arc<ListenerHandle>>>,
}

impl AgentsCore {
    pub(crate) fn new(pace: Pace) -> Arc<Self> {
        let mut inner = PersonalAgents::new(pace, Arc::new(|_| Ok(())));
        // Mobile currently enables device-code sign-in only; browser loopback
        // (127.0.0.1) redirects require physical-device validation first.
        inner.set_allow_loopback(false);
        Arc::new(Self {
            agents: Mutex::new(inner),
            access: Mutex::new(None),
            listener: Mutex::new(None),
        })
    }

    pub(crate) fn set_access_provider(&self, provider: AccessProvider) {
        *self.access.lock().unwrap() = Some(provider);
    }

    fn attach_events(self: &Arc<Self>, events: Arc<dyn AgentsEvents>) -> Arc<ListenerHandle> {
        let handle = ListenerHandle::new(events.clone());
        if let Some(prev) = self.listener.lock().unwrap().replace(handle.clone()) {
            prev.close();
        }
        let opener_events = events;
        self.agents.lock().unwrap().set_opener(Arc::new(move |url| {
            opener_events.open_url(url.to_owned());
            Ok(())
        }));
        handle
    }

    fn detach_handle(&self, handle: &Arc<ListenerHandle>) {
        handle.close();
        let mut slot = self.listener.lock().unwrap();
        if slot.as_ref().is_some_and(|cur| Arc::ptr_eq(cur, handle)) {
            *slot = None;
        }
    }

    fn current_access(&self) -> Option<Access> {
        let provider = self.access.lock().unwrap().clone()?;
        provider()
    }

    fn notify(&self, computer_id: &str) {
        if let Some(handle) = self.listener.lock().unwrap().clone() {
            handle.notify(computer_id);
        }
    }

    fn copy_code(&self, computer_id: &str, code: String) {
        if let Some(handle) = self.listener.lock().unwrap().clone()
            && !handle.closed.load(Ordering::SeqCst)
        {
            handle.events.copy_code(computer_id.to_owned(), code);
        }
    }

    pub(crate) fn clear_all(&self) {
        let ids: Vec<String> = {
            let mut agents = self.agents.lock().unwrap();
            let ids = agents.projects.keys().cloned().collect();
            agents.clear_all();
            ids
        };
        for id in ids {
            self.notify(&id);
        }
    }

    pub(crate) fn is_vm_running(&self, project_id: &str) -> bool {
        self.agents.lock().unwrap().is_vm_running(project_id)
    }

    pub(crate) fn active_selection(&self, project_id: &str) -> Option<PersonalAgentSelection> {
        self.agents.lock().unwrap().active_selection(project_id)
    }

    fn drive(self: &Arc<Self>, computer_id: &str, step: Step) {
        self.notify(computer_id);
        if let Some(code) = step.copy {
            self.copy_code(computer_id, code);
        }
        for job in step.jobs {
            self.spawn_job(job);
        }
    }

    fn spawn_job(self: &Arc<Self>, job: Job) {
        let core = self.clone();
        let project = job.project().to_owned();
        let long = job.is_long();
        std::thread::spawn(move || {
            let finished = Arc::new(AtomicBool::new(false));
            if long {
                let tick_core = core.clone();
                let tick_project = project.clone();
                let tick_done = finished.clone();
                std::thread::spawn(move || {
                    while !tick_done.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_secs(1));
                        if tick_done.load(Ordering::Acquire) {
                            break;
                        }
                        tick_core.notify(&tick_project);
                    }
                });
            }
            let done = job.run();
            finished.store(true, Ordering::Release);
            let access = core.current_access();
            let next = core.agents.lock().unwrap().finish(done, access);
            core.drive(&project, next);
        });
    }

    fn snapshot(&self, computer_id: &str, computer_name: &str) -> ComputerAgentsInfo {
        let agents = self.agents.lock().unwrap();
        let default_project = Default::default();
        let project = agents.project(computer_id).unwrap_or(&default_project);
        let elapsed_secs = project
            .wake_started_at
            .or(project.install_started_at)
            .map(|t| t.elapsed().as_secs());

        let mut clis = Vec::new();
        for cli in default_cloud_byo_agents() {
            let discovered = project.discovered_cli(cli);
            let controls = project.controls_for(cli);
            let selected_model = controls
                .iter()
                .find(|c| c.id == AgentSessionControlId::Model)
                .and_then(|c| c.value.clone())
                .or_else(|| project.selected_models.get(&cli).cloned());
            let selected_effort = controls
                .iter()
                .find(|c| c.id == AgentSessionControlId::Effort)
                .and_then(|c| c.value.clone())
                .or_else(|| {
                    project
                        .selected_efforts
                        .get(&cli)
                        .map(|e| reasoning_effort_as_str(*e).to_owned())
                });
            let models: Vec<AgentModelInfo> = discovered
                .map(|d| {
                    d.models
                        .iter()
                        .map(|m| AgentModelInfo {
                            id: m.id.clone(),
                            label: if m.label.trim().is_empty() {
                                m.id.clone()
                            } else {
                                m.label.clone()
                            },
                            efforts: m.reasoning.clone(),
                            default_effort: m.default_reasoning.clone(),
                            is_default: m.is_default,
                        })
                        .collect()
                })
                .unwrap_or_default();
            let supports_device_code = discovered
                .filter(|d| !d.auth_methods.is_empty())
                .map(|d| d.supports_device_code())
                .unwrap_or_else(|| {
                    po_session::features::session_ports::cloud_byo::agent_compute::preferred_auth_method(cli, None)
                        == agent_compute_api::CloudCliAuthMethod::DeviceCode
                });
            clis.push(CliAgentInfo {
                id: cli.as_str().to_owned(),
                label: cli_label(cli),
                icon_key: cli_icon_key(cli),
                installed: discovered.is_some_and(|d| d.installed),
                installable: discovered.map_or(true, |d| d.installable),
                logged_in: discovered.is_some_and(|d| d.is_logged_in()),
                supports_device_code,
                selected: project.selected_agent == Some(cli),
                selected_model,
                selected_effort,
                models,
            });
        }

        let status =
            cloud_status_row_model(&agents, computer_id, computer_name, false).map(|row| {
                let auth_url = project
                    .auth_in_flight
                    .as_ref()
                    .filter(|a| a.cli == row.cli)
                    .and_then(|a| a.auth_url.clone())
                    .filter(|u| !u.trim().is_empty());
                AgentStatusInfo {
                    cli_id: row.cli.as_str().to_owned(),
                    tone: match row.tone {
                        StatusTone::Busy => AgentStatusTone::Busy,
                        StatusTone::Waiting => AgentStatusTone::Waiting,
                        StatusTone::Failed => AgentStatusTone::Failed,
                    },
                    text: row.text,
                    hint: row.hint,
                    code: row.code,
                    auth_url,
                    actions: row
                        .actions
                        .into_iter()
                        .map(|a| match a {
                            StatusAction::SignIn { label } => AgentStatusAction::SignIn { label },
                            StatusAction::Copy => AgentStatusAction::Copy,
                            StatusAction::Reopen => AgentStatusAction::Reopen,
                            StatusAction::Retry => AgentStatusAction::Retry,
                        })
                        .collect(),
                    elapsed_secs: (row.tone == StatusTone::Busy)
                        .then_some(elapsed_secs)
                        .flatten(),
                }
            });

        ComputerAgentsInfo {
            computer_id: computer_id.to_owned(),
            selected_cli: project.selected_agent.map(|c| c.as_str().to_owned()),
            unsupported: matches!(project.vm_state, PersonalVmState::Unsupported),
            busy: project.is_busy_loading() || project.installing.is_some(),
            vm_running: project.is_vm_running(),
            elapsed_secs,
            clis,
            status,
        }
    }
}

fn client_for_binding(
    shared: &Shared,
    binding: po_workspace::cloud::auth::model::Binding,
) -> agent_compute_api::Client {
    agent_compute_api::Client::new(Arc::new(services::BrokerTransport {
        broker: shared.broker.clone(),
        binding,
        cancel: Cancellation::default(),
    }))
}

/// Builds a [`agent_compute_api::Client`] for the signed-in account.
pub(crate) fn personal_agent_client(shared: &Shared) -> Option<agent_compute_api::Client> {
    let binding = shared.broker.signed_in_binding()?;
    Some(client_for_binding(shared, binding))
}

/// Captures [`Access`] for [`PersonalAgents`] jobs from `shared`.
pub(crate) fn capture_access(shared: &Shared) -> Option<Access> {
    let binding = shared.broker.signed_in_binding()?;
    let client = client_for_binding(shared, binding.clone());
    Some(Access {
        client,
        broker_and_binding: Some((shared.broker.clone(), binding)),
    })
}

/// Captures [`ByoExecContext`] for [`CloudByoSessionPort`], mirroring desktop's
/// `capture_byo_exec_context`.
pub(crate) fn capture_byo_exec_context(shared: &Shared, computer_id: &str) -> ByoExecContext {
    let binding = shared.broker.signed_in_binding();
    let broker_and_binding = binding.as_ref().map(|b| (shared.broker.clone(), b.clone()));
    let client = binding.map(|b| client_for_binding(shared, b));
    ByoExecContext {
        broker_and_binding,
        client,
        vm_known_running: shared.agents.is_vm_running(computer_id),
        start_turn: starter(),
    }
}

/// UniFFI handle to core's [`PersonalAgents`] controller for the phone apps.
#[derive(uniffi::Object)]
pub struct MobileAgents {
    core: Arc<AgentsCore>,
    handle: Arc<ListenerHandle>,
}

pub(crate) fn open(shared: &Arc<Shared>, events: Arc<dyn AgentsEvents>) -> Arc<MobileAgents> {
    let handle = shared.agents.attach_events(events);
    Arc::new(MobileAgents {
        core: shared.agents.clone(),
        handle,
    })
}

#[uniffi::export]
impl MobileAgents {
    /// Snapshot of one cloud computer's CLIs, selected agent/model/effort,
    /// long-job elapsed time, and status row.
    pub fn computer_info(&self, computer_id: String, computer_name: String) -> ComputerAgentsInfo {
        self.core.snapshot(&computer_id, &computer_name)
    }

    /// Reads whether the computer's Personal Agent VM is running (no wake);
    /// when already running, discovers its CLIs.
    pub fn probe_status(&self, computer_id: String) {
        let access = self.core.current_access();
        let step = self
            .core
            .agents
            .lock()
            .unwrap()
            .probe_status(&computer_id, access);
        self.core.drive(&computer_id, step);
    }

    /// Chooses Hosted (`cli_id = None`) or a Personal BYO CLI (`Some("codex")`),
    /// optionally updating its model and reasoning effort.
    pub fn select_agent(
        &self,
        computer_id: String,
        cli_id: Option<String>,
        model: Option<String>,
        effort: Option<String>,
    ) {
        let parsed = cli_id
            .as_deref()
            .and_then(agent_compute_api::CliAgentId::parse);
        let access = self.core.current_access();
        let step = {
            let mut agents = self.core.agents.lock().unwrap();
            let step = agents.select_agent(&computer_id, parsed, access);
            if let Some(cli) = parsed {
                if let Some(model) = model.filter(|m| !m.trim().is_empty()) {
                    agents.select_control_for_cli(
                        &computer_id,
                        cli,
                        AgentSessionControlId::Model,
                        model,
                    );
                }
                if let Some(effort) = effort.filter(|e| !e.trim().is_empty()) {
                    agents.select_control_for_cli(
                        &computer_id,
                        cli,
                        AgentSessionControlId::Effort,
                        effort,
                    );
                }
            }
            step
        };
        self.core.drive(&computer_id, step);
    }

    /// Starts the one-click setup & device-code sign-in flow for `cli_id`.
    pub fn request_sign_in(&self, computer_id: String, cli_id: String) {
        let Some(cli) = agent_compute_api::CliAgentId::parse(&cli_id) else {
            return;
        };
        let access = self.core.current_access();
        let step = {
            let mut agents = self.core.agents.lock().unwrap();
            agents.request_sign_in(&computer_id, cli, access)
        };
        self.core.drive(&computer_id, step);
    }

    /// Opens the waiting sign-in page again and re-copies the device code.
    pub fn reopen_sign_in(&self, computer_id: String) {
        let step = self
            .core
            .agents
            .lock()
            .unwrap()
            .reopen_sign_in_page(&computer_id);
        self.core.drive(&computer_id, step);
    }

    /// Retries a failed setup / sign-in or refreshes models for `cli_id`.
    pub fn retry(&self, computer_id: String, cli_id: String) {
        let Some(cli) = agent_compute_api::CliAgentId::parse(&cli_id) else {
            return;
        };
        let access = self.core.current_access();
        let step = self
            .core
            .agents
            .lock()
            .unwrap()
            .retry_setup(&computer_id, cli, access);
        self.core.drive(&computer_id, step);
    }

    /// Cancels an in-flight sign-in on `computer_id`.
    pub fn cancel_sign_in(&self, computer_id: String) {
        self.core
            .agents
            .lock()
            .unwrap()
            .cancel_sign_in(&computer_id);
        self.core.notify(&computer_id);
    }

    /// Signs `cli_id` out on `computer_id`.
    pub fn logout(&self, computer_id: String, cli_id: String) {
        let Some(cli) = agent_compute_api::CliAgentId::parse(&cli_id) else {
            return;
        };
        let access = self.core.current_access();
        let step = self
            .core
            .agents
            .lock()
            .unwrap()
            .logout_cli(&computer_id, cli, access);
        self.core.drive(&computer_id, step);
    }

    /// Detaches the listener (Kotlin owns `close()`).
    pub fn leave(&self) {
        self.core.detach_handle(&self.handle);
    }
}

impl Drop for MobileAgents {
    fn drop(&mut self) {
        self.leave();
    }
}

#[cfg(debug_assertions)]
mod byo_demo {
    use super::*;
    use po_workspace::cloud::auth::model::ApiRequest;
    use po_workspace::workspace::cloud::services::{Error as ServiceError, Transport};
    use serde_json::{Value, json};

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Mode {
        Menu,
        Waking,
        DeviceCode,
    }

    impl Mode {
        fn parse(raw: &str) -> Self {
            match raw.trim().to_ascii_lowercase().as_str() {
                "waking" | "installing" | "preparing" => Self::Waking,
                "device-code" | "device_code" | "devicecode" => Self::DeviceCode,
                _ => Self::Menu,
            }
        }
    }

    struct DemoTransport {
        mode: Mode,
        closed: Arc<AtomicBool>,
    }

    impl DemoTransport {
        fn running_wb() -> Value {
            json!({
                "personal_agent": {
                    "id": "wb-demo",
                    "state": "running",
                    "internet_access": true
                }
            })
        }

        fn waking_wb() -> Value {
            json!({
                "personal_agent": {
                    "id": "wb-demo",
                    "state": "starting",
                    "operation": {
                        "id": "op-demo-wake",
                        "pending": true,
                        "phase": "booting"
                    },
                    "internet_access": true
                }
            })
        }

        fn codex_logged_in() -> Value {
            json!({
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "binary_path": "/home/node/.local/bin/codex",
                "installed_version": "0.174.0",
                "wanted_version": "0.174.0",
                "auth_state": "logged_in",
                "auth_methods": ["device_code", "loopback"],
                "models": [
                    {
                        "id": "gpt-5.4",
                        "label": "GPT-5.4",
                        "reasoning": ["low", "medium", "high"],
                        "default_reasoning": "medium",
                        "is_default": true
                    },
                    {
                        "id": "gpt-5.3-codex",
                        "label": "GPT-5.3 Codex",
                        "reasoning": ["medium", "high"],
                        "default_reasoning": "high",
                        "is_default": false
                    }
                ]
            })
        }

        fn claude_logged_in() -> Value {
            json!({
                "id": "claude",
                "name": "Claude Code",
                "tier": 1,
                "installed": true,
                "installable": true,
                "binary_path": "/home/node/.local/bin/claude",
                "installed_version": "2.1.0",
                "wanted_version": "2.1.0",
                "auth_state": "logged_in",
                "auth_methods": ["device_code", "loopback"],
                "models": [
                    {
                        "id": "claude-opus-4-6",
                        "label": "Claude Opus 4.6",
                        "reasoning": ["medium", "high"],
                        "default_reasoning": "high",
                        "is_default": true
                    },
                    {
                        "id": "claude-sonnet-4-6",
                        "label": "Claude Sonnet 4.6",
                        "reasoning": ["low", "medium"],
                        "default_reasoning": "medium",
                        "is_default": false
                    }
                ]
            })
        }

        fn copilot_uninstalled() -> Value {
            json!({
                "id": "copilot",
                "name": "GitHub Copilot",
                "tier": 1,
                "installed": false,
                "installable": true,
                "auth_state": "needs_auth",
                "auth_methods": ["device_code"],
                "models": []
            })
        }

        fn codex_needs_auth() -> Value {
            json!({
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "binary_path": "/home/node/.local/bin/codex",
                "installed_version": "0.174.0",
                "wanted_version": "0.174.0",
                "auth_state": "needs_auth",
                "auth_methods": ["device_code", "loopback"],
                "models": []
            })
        }
    }

    impl Transport for DemoTransport {
        fn request(&self, request: ApiRequest) -> Result<Value, ServiceError> {
            if self.closed.load(Ordering::SeqCst) {
                return Err(ServiceError::Unavailable);
            }
            let path = request.path.as_str();
            match self.mode {
                Mode::Menu => {
                    if path.ends_with("/workbench/personal-agent")
                        || path.ends_with("/workbench/personal-agent/open")
                    {
                        Ok(Self::running_wb())
                    } else if path.ends_with("/workbench/personal-agent/agents") {
                        Ok(json!({
                            "agents": [
                                Self::claude_logged_in(),
                                Self::codex_logged_in(),
                                Self::copilot_uninstalled(),
                            ]
                        }))
                    } else if path.ends_with("/workbench/personal-agent/agents/codex") {
                        Ok(Self::codex_logged_in())
                    } else if path.ends_with("/workbench/personal-agent/agents/claude") {
                        Ok(Self::claude_logged_in())
                    } else {
                        Err(ServiceError::Unavailable)
                    }
                }
                Mode::Waking => {
                    if path.ends_with("/workbench/personal-agent/open")
                        || path.ends_with("/workbench/personal-agent")
                    {
                        Ok(Self::waking_wb())
                    } else {
                        Err(ServiceError::Unavailable)
                    }
                }
                Mode::DeviceCode => {
                    if path.ends_with("/workbench/personal-agent")
                        || path.ends_with("/workbench/personal-agent/open")
                    {
                        Ok(Self::running_wb())
                    } else if path.ends_with("/workbench/personal-agent/agents") {
                        Ok(json!({
                            "agents": [
                                Self::codex_needs_auth(),
                                Self::copilot_uninstalled(),
                            ]
                        }))
                    } else if path.ends_with("/workbench/personal-agent/agents/codex/auth/start") {
                        Ok(json!({
                            "session_id": "demo-auth-1",
                            "agent_id": "codex",
                            "mode": "device_code",
                            "auth_url": "https://auth.openai.com/codex/device",
                            "user_code": "WXYZ-9876",
                            "callback_port": null,
                            "expires_at": "2099-01-01T00:00:00Z"
                        }))
                    } else if path.ends_with("/workbench/personal-agent/agents/codex/auth/status") {
                        Ok(json!({
                            "status": "pending",
                            "agent_id": "codex",
                            "mode": "device_code",
                            "auth_state": "needs_auth"
                        }))
                    } else {
                        Err(ServiceError::Unavailable)
                    }
                }
            }
        }
    }

    pub(super) fn build(
        mode: &str,
        computer_id: String,
        events: Arc<dyn AgentsEvents>,
    ) -> Arc<MobileAgents> {
        let parsed_mode = Mode::parse(mode);
        let core = AgentsCore::new(Pace::REAL);
        let handle = core.attach_events(events);
        let transport = Arc::new(DemoTransport {
            mode: parsed_mode,
            closed: handle.closed.clone(),
        });
        let client = agent_compute_api::Client::new(transport);
        core.set_access_provider(Arc::new(move || {
            Some(Access {
                client: client.clone(),
                broker_and_binding: None,
            })
        }));
        let mobile = Arc::new(MobileAgents { core, handle });
        match parsed_mode {
            Mode::Menu => {
                mobile.select_agent(
                    computer_id,
                    Some("codex".into()),
                    Some("gpt-5.4".into()),
                    Some("medium".into()),
                );
            }
            Mode::Waking | Mode::DeviceCode => {
                mobile.select_agent(computer_id.clone(), Some("codex".into()), None, None);
                mobile.request_sign_in(computer_id, "codex".into());
            }
        }
        mobile
    }
}

/// Debug-only helper that drives a real [`MobileAgents`] controller through a
/// scripted fake [`agent_compute_api::Client`] (`"menu"`, `"waking"`, or
/// `"device-code"`). In release builds, returns an inert controller with no
/// transport attached.
#[uniffi::export]
pub fn debug_byo_demo_agents(
    mode: String,
    computer_id: String,
    events: Arc<dyn AgentsEvents>,
) -> Arc<MobileAgents> {
    #[cfg(debug_assertions)]
    {
        byo_demo::build(&mode, computer_id, events)
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = (mode, computer_id);
        let core = AgentsCore::new(Pace::REAL);
        let handle = core.attach_events(events);
        Arc::new(MobileAgents { core, handle })
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use po_workspace::cloud::auth::model::ApiRequest;
    use po_workspace::workspace::cloud::agent_compute_api::{
        Client, CloudCliModel, DiscoveredCloudCliAgent, PersonalAgentWorkbench,
    };
    use po_workspace::workspace::cloud::services::{Error as ServiceError, Transport};
    use std::collections::VecDeque;
    use std::sync::Condvar;
    use std::time::Instant;

    struct ScriptedTransport {
        responses: Mutex<VecDeque<Result<serde_json::Value, ServiceError>>>,
        paths: Mutex<Vec<String>>,
    }

    impl ScriptedTransport {
        fn new(responses: Vec<Result<serde_json::Value, ServiceError>>) -> Arc<Self> {
            Arc::new(Self {
                responses: Mutex::new(responses.into()),
                paths: Mutex::new(Vec::new()),
            })
        }
    }

    impl Transport for ScriptedTransport {
        fn request(&self, request: ApiRequest) -> Result<serde_json::Value, ServiceError> {
            self.paths.lock().unwrap().push(request.path);
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(ServiceError::Unavailable))
        }
    }

    struct RecordingEvents {
        changed: Mutex<Vec<String>>,
        copied: Mutex<Vec<(String, String)>>,
        opened: Mutex<Vec<String>>,
        cond: Condvar,
    }

    impl RecordingEvents {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                changed: Mutex::new(Vec::new()),
                copied: Mutex::new(Vec::new()),
                opened: Mutex::new(Vec::new()),
                cond: Condvar::new(),
            })
        }

        fn wait_until(&self, timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
            let deadline = Instant::now() + timeout;
            let mut guard = self.changed.lock().unwrap();
            while !pred() {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return false;
                }
                let (next, _) = self.cond.wait_timeout(guard, remaining).unwrap();
                guard = next;
            }
            true
        }
    }

    impl AgentsEvents for RecordingEvents {
        fn changed(&self, computer_id: String) {
            self.changed.lock().unwrap().push(computer_id);
            self.cond.notify_all();
        }
        fn copy_code(&self, computer_id: String, code: String) {
            self.copied.lock().unwrap().push((computer_id, code));
            self.cond.notify_all();
        }
        fn open_url(&self, url: String) {
            self.opened.lock().unwrap().push(url);
            self.cond.notify_all();
        }
    }

    fn new_test_agents(
        responses: Vec<Result<serde_json::Value, ServiceError>>,
    ) -> (
        Arc<MobileAgents>,
        Arc<RecordingEvents>,
        Arc<ScriptedTransport>,
    ) {
        let transport = ScriptedTransport::new(responses);
        let client = Client::new(transport.clone());
        let core = AgentsCore::new(Pace::FAST);
        core.set_access_provider(Arc::new(move || {
            Some(Access {
                client: client.clone(),
                broker_and_binding: None,
            })
        }));
        let events = RecordingEvents::new();
        let handle = core.attach_events(events.clone());
        let mobile = Arc::new(MobileAgents { core, handle });
        (mobile, events, transport)
    }

    #[test]
    fn request_sign_in_walks_wake_install_device_code_and_models() {
        let running_wb = serde_json::json!({
            "personal_agent": {
                "id": "wb-1",
                "state": "running",
                "internet_access": true
            }
        });
        let codex_uninstalled = serde_json::json!({
            "agents": [{
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": false,
                "installable": true,
                "auth_state": "needs_auth",
                "auth_methods": ["device_code", "loopback"],
                "models": []
            }]
        });
        let codex_installed = serde_json::json!({
            "id": "codex",
            "name": "Codex",
            "tier": 1,
            "installed": true,
            "installable": true,
            "binary_path": "/home/node/.local/bin/codex",
            "installed_version": "0.174.0",
            "wanted_version": "0.174.0",
            "auth_state": "needs_auth",
            "auth_methods": ["device_code", "loopback"],
            "models": []
        });
        let codex_installed_list = serde_json::json!({
            "agents": [codex_installed]
        });
        let auth_start = serde_json::json!({
            "session_id": "auth-sess-1",
            "agent_id": "codex",
            "mode": "device_code",
            "auth_url": "https://auth.openai.com/codex/device",
            "user_code": "WXYZ-9876",
            "callback_port": null,
            "expires_at": "2099-01-01T00:00:00Z"
        });
        let auth_done = serde_json::json!({
            "status": "logged_in",
            "agent_id": "codex",
            "mode": "device_code",
            "auth_state": "logged_in"
        });
        let codex_logged_in_list = serde_json::json!({
            "agents": [{
                "id": "codex",
                "name": "Codex",
                "tier": 1,
                "installed": true,
                "installable": true,
                "auth_state": "logged_in",
                "auth_methods": ["device_code", "loopback"],
                "models": []
            }]
        });
        let codex_inspected = serde_json::json!({
            "id": "codex",
            "name": "Codex",
            "tier": 1,
            "installed": true,
            "installable": true,
            "auth_state": "logged_in",
            "auth_methods": ["device_code", "loopback"],
            "models": [
                {
                    "id": "gpt-5.4",
                    "label": "GPT-5.4",
                    "reasoning": ["low", "medium", "high"],
                    "default_reasoning": "medium",
                    "is_default": true
                },
                {
                    "id": "gpt-5.3-codex",
                    "label": "GPT-5.3 Codex",
                    "reasoning": ["medium", "high"],
                    "default_reasoning": "high",
                    "is_default": false
                }
            ]
        });

        let (agents, events, _transport) = new_test_agents(vec![
            Ok(running_wb),
            Ok(codex_uninstalled),
            Ok(codex_installed),
            Ok(codex_installed_list),
            Ok(auth_start),
            Ok(auth_done),
            Ok(codex_logged_in_list),
            Ok(codex_inspected),
        ]);

        // Select codex first, then trigger one-click request_sign_in (wakes -> installs -> device code -> polls -> lists models).
        agents.select_agent("proj-1".into(), Some("codex".into()), None, None);
        agents.request_sign_in("proj-1".into(), "codex".into());

        let settled = events.wait_until(Duration::from_secs(5), || {
            let info = agents.computer_info("proj-1".into(), "Studio".into());
            info.clis
                .iter()
                .any(|c| c.id == "codex" && c.logged_in && c.models.len() == 2)
        });
        assert!(settled, "sign-in flow did not reach logged_in + models");

        let info = agents.computer_info("proj-1".into(), "Studio".into());
        assert!(info.vm_running);
        assert_eq!(info.selected_cli.as_deref(), Some("codex"));
        assert!(
            info.status.is_none(),
            "ready CLI should clear status row, got {:?}",
            info.status
        );
        let codex = info.clis.iter().find(|c| c.id == "codex").unwrap();
        assert!(codex.installed);
        assert!(codex.logged_in);
        assert_eq!(codex.selected_model.as_deref(), Some("gpt-5.4"));
        assert_eq!(codex.selected_effort.as_deref(), Some("medium"));
        assert_eq!(codex.models.len(), 2);

        assert_eq!(
            events.copied.lock().unwrap().as_slice(),
            &[("proj-1".to_owned(), "WXYZ-9876".to_owned())]
        );
        assert_eq!(
            events.opened.lock().unwrap().as_slice(),
            &["https://auth.openai.com/codex/device".to_owned()]
        );

        // Selecting a different model & effort updates the projection immediately.
        agents.select_agent(
            "proj-1".into(),
            Some("codex".into()),
            Some("gpt-5.3-codex".into()),
            Some("high".into()),
        );
        let updated = agents.computer_info("proj-1".into(), "Studio".into());
        let codex = updated.clis.iter().find(|c| c.id == "codex").unwrap();
        assert_eq!(codex.selected_model.as_deref(), Some("gpt-5.3-codex"));
        assert_eq!(codex.selected_effort.as_deref(), Some("high"));

        agents.leave();
    }

    #[test]
    fn loopback_only_cli_is_rejected_on_mobile_without_opening_browser() {
        let (agents, events, _transport) = new_test_agents(vec![]);
        {
            let mut inner = agents.core.agents.lock().unwrap();
            inner.seed_running(
                "proj-1",
                PersonalAgentWorkbench {
                    id: "wb-1".into(),
                    state: "running".into(),
                    operation: None,
                    profile: None,
                    workbench_kind: None,
                    host_workbench_id: None,
                    collaboration_mode: None,
                    internet_access: true,
                },
                vec![DiscoveredCloudCliAgent {
                    id: "claude".into(),
                    name: "Claude Code".into(),
                    tier: 1,
                    installed: true,
                    installable: true,
                    binary_path: Some("/home/node/.local/bin/claude".into()),
                    version: Some("2.0.0".into()),
                    installed_version: Some("2.0.0".into()),
                    wanted_version: Some("2.0.0".into()),
                    needs_update: false,
                    auth_state: "logged_out".into(),
                    auth_methods: vec!["loopback".into()],
                    account: None,
                    models: vec![CloudCliModel {
                        id: "claude-opus-4-6".into(),
                        label: "Opus".into(),
                        reasoning: vec![],
                        default_reasoning: None,
                        is_default: true,
                        provider_id: None,
                    }],
                    modes: vec![],
                }],
            );
        }

        agents.select_agent("proj-1".into(), Some("claude".into()), None, None);
        agents.request_sign_in("proj-1".into(), "claude".into());

        let info = agents.computer_info("proj-1".into(), "Studio".into());
        assert!(
            events.opened.lock().unwrap().is_empty(),
            "loopback URL must not be opened on mobile"
        );
        let status = info.status.expect("expected failed status row");
        assert_eq!(status.tone, AgentStatusTone::Failed);
        agents.leave();
    }

    #[test]
    fn debug_byo_demo_agents_drives_menu_waking_and_device_code_states() {
        // (a) Menu: core discovers logged-in CLIs with live models and unauthenticated Copilot.
        let events = RecordingEvents::new();
        let menu = debug_byo_demo_agents("menu".into(), "demo-studio".into(), events.clone());
        let menu_ready = events.wait_until(Duration::from_secs(5), || {
            let info = menu.computer_info("demo-studio".into(), "Studio (Demo)".into());
            info.clis
                .iter()
                .any(|c| c.id == "codex" && c.logged_in && c.models.len() == 2)
                && info
                    .clis
                    .iter()
                    .any(|c| c.id == "claude" && c.logged_in && c.models.len() == 2)
        });
        assert!(menu_ready, "menu demo did not discover CLI models");
        let menu_info = menu.computer_info("demo-studio".into(), "Studio (Demo)".into());
        assert_eq!(menu_info.selected_cli.as_deref(), Some("codex"));
        assert!(menu_info.status.is_none());
        let codex = menu_info.clis.iter().find(|c| c.id == "codex").unwrap();
        assert_eq!(codex.selected_model.as_deref(), Some("gpt-5.4"));
        assert_eq!(codex.models[0].label, "GPT-5.4");
        assert_eq!(codex.models[1].label, "GPT-5.3 Codex");
        let claude = menu_info.clis.iter().find(|c| c.id == "claude").unwrap();
        assert_eq!(claude.models[0].label, "Claude Opus 4.6");
        let copilot = menu_info.clis.iter().find(|c| c.id == "copilot").unwrap();
        assert!(!copilot.logged_in);
        menu.leave();

        // (b) Waking / preparing: long job ticks elapsed_secs while waiting for VM boot.
        let events = RecordingEvents::new();
        let waking = debug_byo_demo_agents("waking".into(), "demo-studio".into(), events.clone());
        let waking_ticked = events.wait_until(Duration::from_secs(5), || {
            let info = waking.computer_info("demo-studio".into(), "Studio (Demo)".into());
            info.status.as_ref().is_some_and(|s| {
                s.tone == AgentStatusTone::Busy && s.elapsed_secs.unwrap_or(0) >= 1
            })
        });
        assert!(waking_ticked, "waking demo did not tick elapsed_secs");
        let waking_info = waking.computer_info("demo-studio".into(), "Studio (Demo)".into());
        let waking_status = waking_info.status.expect("expected waking status row");
        assert_eq!(waking_status.tone, AgentStatusTone::Busy);
        assert!(waking_status.elapsed_secs.unwrap_or(0) >= 1);
        assert!(waking_status.hint.is_some());
        waking.leave();

        // (c) Device-code card: displays one-time code, auth_url, Copy and Reopen actions.
        let events = RecordingEvents::new();
        let device =
            debug_byo_demo_agents("device-code".into(), "demo-studio".into(), events.clone());
        let device_ready = events.wait_until(Duration::from_secs(5), || {
            let info = device.computer_info("demo-studio".into(), "Studio (Demo)".into());
            info.status
                .as_ref()
                .and_then(|s| s.code.as_deref())
                == Some("WXYZ-9876")
        });
        assert!(device_ready, "device-code demo did not reach code card");
        let device_info = device.computer_info("demo-studio".into(), "Studio (Demo)".into());
        let device_status = device_info.status.expect("expected device-code status");
        assert_eq!(device_status.code.as_deref(), Some("WXYZ-9876"));
        assert_eq!(
            device_status.auth_url.as_deref(),
            Some("https://auth.openai.com/codex/device")
        );
        assert!(device_status.actions.contains(&AgentStatusAction::Copy));
        assert!(device_status.actions.contains(&AgentStatusAction::Reopen));
        device.leave();
    }
}
