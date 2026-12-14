//! The user's own CLIs (Claude Code, Codex, GitHub Copilot) on each cloud
//! computer, driven by core's [`ComputerAgents`], as on desktop: every new
//! cloud computer runs a PuppyOne Host that keeps the CLIs installed and runs
//! them; the phone reaches that Host to learn which are signed in there and
//! what models they offer, and its chats with them run there.
//!
//! A CLI signs in once, in a terminal on its computer. A phone has no
//! terminal, so the status row says where to sign in (PuppyOne on a
//! computer), and Retry asks the computer's Host again.
//!
//! Every action changes [`ComputerAgents`], wakes the app's listener, and runs
//! blocking [`Job`]s on background threads (ticking every second while the
//! computer wakes so the app can show the elapsed time).

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use po_client::features::chat_session::domain::session_controls::AgentSessionControlId;
use po_client::features::session_ports::cloud_computer::{
    Access, AgentChoice, CloudComputerSessionPort, ComputerAgents, ComputerState, Job, Pace, Reach,
    Readiness, StatusTone, Step, account_name, agent_icon_key, agent_label, cloud_agent,
    cloud_agents, reach_with, status_row_for,
};
use po_contracts::agent::contract::session_port::SessionSummary;
use po_contracts::wake::Wake;
use po_platform::localization::{Arg, tf};
use po_workspace::cloud::auth::Cancellation;
use po_workspace::workspace::cloud::{agent_compute_api, services};
use po_workspace::workspace::hosts::remote::{BrokerCloud, Hosts};

use crate::Shared;

/// Told each phase of reaching a cloud computer for a chat (the computer's
/// own, then [`HOST_PHASE`](po_client::features::session_ports::cloud_computer::HOST_PHASE)),
/// and `None` once it is reached or given up on.
pub(crate) type PhaseSink = Arc<dyn Fn(Option<&str>) + Send + Sync>;

/// The app's listener for the CLIs' state on each computer; called on
/// background threads.
#[uniffi::export(with_foreign)]
pub trait AgentsEvents: Send + Sync {
    /// State for `computer_id` changed: read [`MobileAgents::computer_info`].
    fn changed(&self, computer_id: String);
    /// Put `code` on the device clipboard and show it to the user. (No sign-in
    /// hands the phone a code any more: CLIs sign in on their computer.)
    fn copy_code(&self, computer_id: String, code: String);
    /// Open `url` in the system browser. (Not used by the CLIs' sign-in any
    /// more: it happens on their computer.)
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
    /// Not offered on a phone (no terminal); kept for the apps' switch.
    SignIn { label: String },
    /// Not offered any more (no device codes); kept for the apps' switch.
    Copy,
    /// Not offered any more (no sign-in page); kept for the apps' switch.
    Reopen,
    /// Ask the computer's Host again.
    Retry,
}

/// Core's status row projected for SwiftUI / Compose, with the elapsed
/// seconds while the computer wakes.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct AgentStatusInfo {
    pub cli_id: String,
    pub tone: AgentStatusTone,
    pub text: String,
    pub hint: Option<String>,
    /// Always `None`: no sign-in hands the phone a code.
    pub code: Option<String>,
    /// Always `None`: no sign-in opens a page on the phone.
    pub auth_url: Option<String>,
    pub actions: Vec<AgentStatusAction>,
    /// Elapsed seconds while the computer wakes and its Host answers.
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
    /// The apps' id (`"claude"`, `"codex"`, `"copilot"`).
    pub id: String,
    pub label: String,
    pub icon_key: String,
    /// The computer's Host keeps every CLI installed.
    pub installed: bool,
    pub installable: bool,
    /// Signed in on the computer: its Host offers it.
    pub logged_in: bool,
    /// Always `false`: CLIs sign in in a terminal on their computer.
    pub supports_device_code: bool,
    pub selected: bool,
    pub selected_model: Option<String>,
    pub selected_effort: Option<String>,
    pub models: Vec<AgentModelInfo>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct ComputerAgentsInfo {
    pub computer_id: String,
    /// `None` = the hosted PuppyOne Agent; `Some(cli_id)` = one of the
    /// computer's CLIs.
    pub selected_cli: Option<String>,
    pub unsupported: bool,
    /// The computer is being woken and its Host reached.
    pub busy: bool,
    /// The computer was reached: its Host answered.
    pub vm_running: bool,
    /// Elapsed seconds while the computer wakes and its Host answers.
    pub elapsed_secs: Option<u64>,
    pub clis: Vec<CliAgentInfo>,
    pub status: Option<AgentStatusInfo>,
}

/// The apps name GitHub Copilot `copilot`; core names it `github-copilot`.
fn app_id(agent: &str) -> String {
    if agent == "github-copilot" {
        "copilot".to_owned()
    } else {
        agent.to_owned()
    }
}

type AccessProvider = Arc<dyn Fn() -> Option<Access> + Send + Sync>;
type SessionsListener = Arc<dyn Fn(&str) + Send + Sync>;

struct ListenerHandle {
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
                    events.changed(id);
                }
            }
        });
        Arc::new(Self {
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

/// The CLIs' state owned by [`Shared`] (or a test harness), shown to the
/// app through [`MobileAgents`] and used by its chats with them.
pub(crate) struct AgentsCore {
    agents: Mutex<ComputerAgents>,
    access: Mutex<Option<AccessProvider>>,
    listener: Mutex<Option<Arc<ListenerHandle>>>,
    sessions_listener: Mutex<Option<SessionsListener>>,
    /// The signed-in account's way to its computers' Hosts, and whose it is.
    hosts: Mutex<Option<(String, Arc<Hosts>)>>,
}

impl AgentsCore {
    pub(crate) fn new(pace: Pace) -> Arc<Self> {
        Arc::new(Self {
            agents: Mutex::new(ComputerAgents::new(pace)),
            access: Mutex::new(None),
            listener: Mutex::new(None),
            sessions_listener: Mutex::new(None),
            hosts: Mutex::new(None),
        })
    }

    pub(crate) fn set_access_provider(&self, provider: AccessProvider) {
        *self.access.lock().unwrap() = Some(provider);
    }

    pub(crate) fn set_sessions_listener(&self, listener: SessionsListener) {
        *self.sessions_listener.lock().unwrap() = Some(listener);
    }

    pub(crate) fn probe_status(self: &Arc<Self>, computer_id: &str) {
        let access = self.current_access();
        let step = self
            .agents
            .lock()
            .unwrap()
            .probe_status(computer_id, access);
        self.drive(computer_id, step);
    }

    fn attach_events(self: &Arc<Self>, events: Arc<dyn AgentsEvents>) -> Arc<ListenerHandle> {
        let handle = ListenerHandle::new(events);
        if let Some(prev) = self.listener.lock().unwrap().replace(handle.clone()) {
            prev.close();
        }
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
        if let Some(cb) = self.sessions_listener.lock().unwrap().clone() {
            cb(computer_id);
        }
    }

    /// Drops everything known (sign-out or another account) and ends the
    /// connections to the account's computers.
    pub(crate) fn clear_all(&self) {
        let ids: Vec<String> = {
            let mut agents = self.agents.lock().unwrap();
            let ids = agents.projects().map(str::to_owned).collect();
            agents.clear_all();
            ids
        };
        if let Some((_, hosts)) = self.hosts.lock().unwrap().take() {
            hosts.close_all();
        }
        for id in ids {
            self.notify(&id);
        }
    }

    /// The chats the computer's Host keeps, as of the last time it was
    /// reached (reading them wakes nothing).
    pub(crate) fn chats(&self, computer_id: &str) -> Vec<SessionSummary> {
        self.agents
            .lock()
            .unwrap()
            .project(computer_id)
            .map(|p| p.chats.clone())
            .unwrap_or_default()
    }

    /// The model and reasoning effort chosen for `agent` on the computer.
    pub(crate) fn chosen(
        &self,
        computer_id: &str,
        agent: &str,
    ) -> (Option<String>, Option<String>) {
        let agents = self.agents.lock().unwrap();
        let Some(project) = agents.project(computer_id) else {
            return (None, None);
        };
        (
            project.models.get(agent).cloned(),
            project.efforts.get(agent).cloned(),
        )
    }

    /// [`Self::computer_port_with`], telling no one how reaching it goes.
    #[cfg(test)]
    pub(crate) fn computer_port(
        self: &Arc<Self>,
        computer_id: &str,
        choice: AgentChoice,
    ) -> Result<Arc<CloudComputerSessionPort>, String> {
        self.computer_port_with(computer_id, choice, Arc::new(|_| {}))
    }

    /// A chat of `choice` on the computer: showing it wakes nothing; its first
    /// turn (or reading its saved conversation) reaches the computer's Host,
    /// saying each phase to `on_phase` on the way (and `None` once done).
    /// A turn the Host refuses for the sign-in marks the CLI signed out.
    pub(crate) fn computer_port_with(
        self: &Arc<Self>,
        computer_id: &str,
        choice: AgentChoice,
        on_phase: PhaseSink,
    ) -> Result<Arc<CloudComputerSessionPort>, String> {
        let access = self
            .current_access()
            .ok_or_else(|| "Not signed in.".to_owned())?;
        let pace = self.agents.lock().unwrap().pace();
        let reach: Reach = {
            let Access { client, hosts } = access.clone();
            let project = computer_id.to_owned();
            Arc::new(move || {
                let found = reach_with(&client, &hosts, &project, pace, |phase| on_phase(Some(phase)));
                on_phase(None);
                found
            })
        };
        let core = Arc::downgrade(self);
        let project = computer_id.to_owned();
        let (cached_device_id, offered) = self.agents.lock().unwrap().project(computer_id)
            .map(|p| (p.host_device_id.clone(), p.offered.clone()))
            .unwrap_or_default();
        Ok(Arc::new(
            CloudComputerSessionPort::new(access.hosts, reach, choice)
                .with_offered(offered)
                .with_cloud_history(access.client, computer_id.to_owned(), cached_device_id)
                .on_signed_out(Arc::new(move |agent: &str| {
                    if let Some(core) = core.upgrade() {
                        core.agents.lock().unwrap().signed_out(&project, agent);
                        core.notify(&project);
                    }
                })),
        ))
    }

    fn drive(self: &Arc<Self>, computer_id: &str, step: Step) {
        self.notify(computer_id);
        // A phone has no terminal to open a sign-in in: its status row says
        // where to sign in instead.
        drop(step.sign_in);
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
        let project = agents.project(computer_id);
        let elapsed_secs = project
            .and_then(|p| p.reach_started_at)
            .filter(|_| project.is_some_and(|p| p.is_reaching()))
            .map(|t| t.elapsed().as_secs());
        let selected = agents.selected_agent(computer_id);

        let cli_ids = project
            .map(|p| p.cloud_cli_ids())
            .unwrap_or_else(cloud_agents);
        let clis = cli_ids
            .into_iter()
            .map(|agent| {
                let models: Vec<AgentModelInfo> = project
                    .and_then(|p| p.offered(&agent))
                    .map(|offered| {
                        let resolved = offered.resolved_models();
                        let has_explicit_default = resolved.iter().any(|m| m.is_default);
                        resolved
                            .into_iter()
                            .enumerate()
                            .map(|(index, m)| {
                                let label = m.display_label().to_owned();
                                let default_effort =
                                    m.effective_default_effort().map(str::to_owned);
                                AgentModelInfo {
                                    id: m.id,
                                    label,
                                    efforts: m.reasoning_efforts,
                                    default_effort,
                                    is_default: m.is_default
                                        || (!has_explicit_default && index == 0),
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let selected_model = project.and_then(|p| {
                    p.controls_for(&agent, None)
                        .into_iter()
                        .find(|c| c.id == AgentSessionControlId::Model)
                        .and_then(|c| c.value)
                        .or_else(|| p.models.get(&agent).cloned())
                });
                let selected_effort = project.and_then(|p| {
                    p.controls_for(&agent, None)
                        .into_iter()
                        .find(|c| c.id == AgentSessionControlId::Effort)
                        .and_then(|c| c.value)
                        .or_else(|| p.efforts.get(&agent).cloned())
                });
                CliAgentInfo {
                    id: app_id(&agent),
                    label: project
                        .map(|p| p.cli_label(&agent))
                        .unwrap_or_else(|| agent_label(&agent)),
                    icon_key: project
                        .map(|p| p.cli_icon_key(&agent))
                        .unwrap_or_else(|| agent_icon_key(&agent)),
                    installed: true,
                    installable: true,
                    logged_in: agents.readiness(computer_id, &agent) == Readiness::Ready,
                    supports_device_code: false,
                    selected: selected.as_deref() == Some(agent.as_str()),
                    selected_model,
                    selected_effort,
                    models,
                }
            })
            .collect();

        let status = selected.as_deref().and_then(|agent| {
            let row = status_row_for(&agents, computer_id, agent, computer_name, false)?;
            let readiness = agents.readiness(computer_id, agent);
            let tone = match row.tone {
                StatusTone::Busy => AgentStatusTone::Busy,
                StatusTone::Waiting => AgentStatusTone::Waiting,
                StatusTone::Failed => AgentStatusTone::Failed,
            };
            // No terminal here: sign in from PuppyOne on a computer, then
            // Retry asks the computer's Host again.
            let hint = match readiness {
                Readiness::NeedsSignIn | Readiness::SigningIn => Some(tf(
                    "cloud.computer.signInOnComputer",
                    &[
                        ("agent", Arg::Text(agent_label(agent))),
                        ("computer", Arg::Text(computer_name.to_owned())),
                        ("account", Arg::Text(account_name(agent))),
                    ],
                )),
                _ => row.hint,
            };
            let actions = if row.tone == StatusTone::Busy {
                Vec::new()
            } else {
                vec![AgentStatusAction::Retry]
            };
            Some(AgentStatusInfo {
                cli_id: app_id(agent),
                tone,
                text: row.text,
                hint,
                code: None,
                auth_url: None,
                actions,
                elapsed_secs: (row.tone == StatusTone::Busy)
                    .then_some(elapsed_secs)
                    .flatten(),
            })
        });

        ComputerAgentsInfo {
            computer_id: computer_id.to_owned(),
            selected_cli: selected.as_deref().map(app_id),
            unsupported: project.is_some_and(|p| p.state == ComputerState::Unsupported),
            busy: project.is_some_and(|p| p.is_reaching()),
            vm_running: project.is_some_and(|p| matches!(p.state, ComputerState::Reached(_))),
            elapsed_secs,
            clis,
            status,
        }
    }

    /// The account's way to its computers' Hosts (one pool per sign-in).
    fn hosts_for(
        &self,
        shared: &Shared,
        binding: &po_workspace::cloud::auth::model::Binding,
    ) -> Arc<Hosts> {
        let authority = format!(
            "{}|{}|{}",
            binding.environment.api(),
            binding.user,
            binding.epoch
        );
        let mut slot = self.hosts.lock().unwrap();
        if let Some((current, hosts)) = slot.as_ref() {
            if *current == authority {
                return hosts.clone();
            }
            hosts.close_all();
        }
        let hosts = Hosts::new(Arc::new(BrokerCloud {
            broker: shared.broker.clone(),
            binding: binding.clone(),
            cancel: Cancellation::default(),
        }));
        *slot = Some((authority, hosts.clone()));
        hosts
    }
}

/// The signed-in account's [`Access`] to its cloud computers: their Cloud
/// status and the way to their Hosts.
pub(crate) fn capture_access(shared: &Shared) -> Option<Access> {
    let binding = shared.broker.signed_in_binding()?;
    let client = agent_compute_api::Client::new(Arc::new(services::BrokerTransport {
        broker: shared.broker.clone(),
        binding: binding.clone(),
        cancel: Cancellation::default(),
    }));
    let hosts = shared.agents.hosts_for(shared, &binding);
    Some(Access { client, hosts })
}

/// UniFFI handle on the computers' CLIs for the phone apps.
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

impl MobileAgents {
    /// Asks the computer's Host again whether `agent` is signed in there.
    fn check_again(&self, computer_id: &str, agent: &str) {
        let access = self.core.current_access();
        let step = self
            .core
            .agents
            .lock()
            .unwrap()
            .sign_in_ended(computer_id, agent, access);
        self.core.drive(computer_id, step);
    }
}

#[uniffi::export]
impl MobileAgents {
    /// One cloud computer's CLIs, the chosen one with its model, the elapsed
    /// time while it wakes, and its status row.
    pub fn computer_info(&self, computer_id: String, computer_name: String) -> ComputerAgentsInfo {
        self.core.snapshot(&computer_id, &computer_name)
    }

    /// Reads whether the computer runs (no wake); asks its Host which CLIs
    /// are signed in there if it does.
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

    /// Chooses the hosted Agent (`cli_id = None`) or one of the computer's
    /// CLIs (`Some("codex")`), whose computer starts getting ready, with its
    /// model and reasoning effort.
    pub fn select_agent(
        &self,
        computer_id: String,
        cli_id: Option<String>,
        model: Option<String>,
        effort: Option<String>,
    ) {
        let agent = cli_id.as_deref().and_then(cloud_agent);
        let access = self.core.current_access();
        let step = {
            let mut agents = self.core.agents.lock().unwrap();
            let step = agents.select_agent(&computer_id, agent.clone(), access);
            if let Some(agent) = agent {
                if let Some(model) = model.filter(|m| !m.trim().is_empty()) {
                    agents.select_control_for(
                        &computer_id,
                        &agent,
                        AgentSessionControlId::Model,
                        model,
                    );
                }
                if let Some(effort) = effort.filter(|e| !e.trim().is_empty()) {
                    agents.select_control_for(
                        &computer_id,
                        &agent,
                        AgentSessionControlId::Effort,
                        effort,
                    );
                }
            }
            step
        };
        self.core.drive(&computer_id, step);
    }

    /// A phone has no terminal to sign `cli_id` in with: after signing in from
    /// PuppyOne on a computer, this asks the computer's Host again.
    pub fn request_sign_in(&self, computer_id: String, cli_id: String) {
        if let Some(agent) = cloud_agent(&cli_id) {
            self.check_again(&computer_id, &agent);
        }
    }

    /// Nothing to reopen: CLIs sign in on their computer.
    pub fn reopen_sign_in(&self, computer_id: String) {
        self.core.notify(&computer_id);
    }

    /// Asks the computer's Host again (after a failure or a sign-in elsewhere).
    pub fn retry(&self, computer_id: String, cli_id: String) {
        if let Some(agent) = cloud_agent(&cli_id) {
            self.check_again(&computer_id, &agent);
        }
    }

    /// Nothing to cancel: CLIs sign in on their computer.
    pub fn cancel_sign_in(&self, computer_id: String) {
        self.core.notify(&computer_id);
    }

    /// A CLI signs out on its computer (in a terminal there), not from a
    /// phone: this only redraws.
    pub fn logout(&self, computer_id: String, cli_id: String) {
        let _ = cli_id;
        self.core.notify(&computer_id);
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

/// Debug previews: a real [`MobileAgents`] whose computer stands at `mode`
/// without any network: `"menu"` (Claude Code and Codex signed in there,
/// Codex chosen), `"waking"` (the computer waking for Codex) or `"needs"` /
/// `"device-code"` (Codex not signed in there). In release builds, an inert
/// controller.
#[uniffi::export]
pub fn debug_demo_agents(
    mode: String,
    computer_id: String,
    events: Arc<dyn AgentsEvents>,
) -> Arc<MobileAgents> {
    let core = AgentsCore::new(Pace::REAL);
    let handle = core.attach_events(events);
    #[cfg(debug_assertions)]
    {
        use po_client::features::session_ports::cloud_computer::CloudComputerHost;
        use po_contracts::agent::contract::session_port::ProviderCapability;
        let offered = |id: &str, models: &[&str]| ProviderCapability {
            id: id.into(),
            display_name: agent_label(id),
            icon_key: Some(agent_icon_key(id)),
            models: models.iter().map(|m| (*m).to_owned()).collect(),
            ..ProviderCapability::default()
        };
        let mut agents = core.agents.lock().unwrap();
        let mut signed_in = vec![offered("claude", &["claude-opus-4-6", "claude-sonnet-4-6"])];
        // (`device-code`: the apps' older name for the sign-in state.)
        let needs = matches!(mode.as_str(), "needs" | "device-code");
        if !needs {
            signed_in.push(offered("codex", &["gpt-5.4", "gpt-5.3-codex"]));
        }
        agents.seed_reached(
            &computer_id,
            CloudComputerHost {
                device_id: "00000000-0000-4000-8000-00000000c0de".into(),
                folder_id: "00000000-0000-4000-8000-0000000f01de".into(),
                name: "Cloud computer".into(),
            },
            signed_in,
        );
        let _ = agents.select_agent(&computer_id, Some("codex".into()), None);
        if mode == "waking" {
            agents.lab_set_state(&computer_id, ComputerState::Reaching);
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = (mode, computer_id);
    Arc::new(MobileAgents { core, handle })
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use po_contracts::agent::contract::session_port::{
        AgentSessionPort, InputPart, ProviderCapability, SessionPortError,
        SessionPortErrorCode, SubmitTurn,
    };
    use po_workspace::cloud::auth::model::ApiRequest;
    use po_workspace::workspace::cloud::services::{Error as ServiceError, Transport};
    use po_workspace::workspace::hosts::testing::agent_peer::{Agent as TestAgent, fake_with_agent};
    use po_workspace::workspace::hosts::testing::DEVICE;
    use serde_json::{Value, json};
    use std::sync::Condvar;
    use std::time::Instant;

    /// The Cloud: the computer runs, its Host enrolled.
    struct Cloud;
    impl Transport for Cloud {
        fn request(&self, request: ApiRequest) -> Result<Value, ServiceError> {
            if request.path.ends_with("/personal-agent")
                || request.path.ends_with("/personal-agent/open")
            {
                return Ok(json!({"personal_agent": {
                    "id": "wb-1", "state": "running", "host_device_id": DEVICE,
                }}));
            }
            Err(ServiceError::Status(404))
        }
    }

    /// The computer's Host: Codex signed in there, the others not.
    struct CloudHost;
    impl TestAgent for CloudHost {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![ProviderCapability {
                id: "codex".into(),
                display_name: "Codex".into(),
                icon_key: Some("codex".into()),
                models: vec!["gpt-5.4".into(), "gpt-5.3-codex".into()],
                ..ProviderCapability::default()
            }]
        }
        fn reply(&self, turn: SubmitTurn) -> Result<String, SessionPortError> {
            let provider = turn.provider_id.as_deref().unwrap_or_default();
            if provider != "codex"
                && !po_client::features::session_ports::cloud_computer::is_built_in_agent(provider)
            {
                return Err(SessionPortError::new(
                    SessionPortErrorCode::Unauthorized,
                    "not signed in",
                    false,
                ));
            }
            Ok(format!("{provider} ran {}", turn.prompt_text()))
        }
    }

    struct RecordingEvents {
        changed: Mutex<Vec<String>>,
        cond: Condvar,
    }

    impl RecordingEvents {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                changed: Mutex::new(Vec::new()),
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
                let (next, _) = self
                    .cond
                    .wait_timeout(guard, remaining.min(Duration::from_millis(50)))
                    .unwrap();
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
        fn copy_code(&self, _: String, _: String) {}
        fn open_url(&self, _: String) {}
    }

    fn agents_on_a_computer() -> (Arc<MobileAgents>, Arc<RecordingEvents>, tempfile::TempDir) {
        po_provider_catalog::install();
        let root_dir = tempfile::tempdir().unwrap();
        let root = po_platform::platform::paths::canonical_user_path(root_dir.path()).unwrap();
        let access = Access {
            client: agent_compute_api::Client::new(Arc::new(Cloud)),
            hosts: Hosts::new(fake_with_agent(root, Arc::new(CloudHost))),
        };
        let core = AgentsCore::new(Pace::FAST);
        core.set_access_provider(Arc::new(move || Some(access.clone())));
        let events = RecordingEvents::new();
        let handle = core.attach_events(events.clone());
        (Arc::new(MobileAgents { core, handle }), events, root_dir)
    }

    #[test]
    fn choosing_a_cli_reaches_its_computer_and_lists_the_hosts_models() {
        let (agents, events, _root) = agents_on_a_computer();
        agents.select_agent("proj-1".into(), Some("codex".into()), None, None);
        let ready = events.wait_until(Duration::from_secs(20), || {
            let info = agents.computer_info("proj-1".into(), "Studio".into());
            info.clis.iter().any(|c| c.id == "codex" && c.logged_in)
        });
        assert!(ready, "Codex never became ready");

        let info = agents.computer_info("proj-1".into(), "Studio".into());
        assert!(info.vm_running);
        assert!(!info.busy);
        assert_eq!(info.selected_cli.as_deref(), Some("codex"));
        assert!(info.status.is_none(), "a ready CLI has no status row");
        let ids: Vec<&str> = info.clis.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["codex", "claude", "copilot"]);
        let codex = info.clis.iter().find(|c| c.id == "codex").unwrap();
        assert_eq!(codex.models.len(), 2);
        assert_eq!(codex.selected_model.as_deref(), Some("gpt-5.4"));
        let claude = info.clis.iter().find(|c| c.id == "claude").unwrap();
        assert!(!claude.logged_in);

        // Choosing another model shows at once.
        agents.select_agent(
            "proj-1".into(),
            Some("codex".into()),
            Some("gpt-5.3-codex".into()),
            None,
        );
        let info = agents.computer_info("proj-1".into(), "Studio".into());
        let codex = info.clis.iter().find(|c| c.id == "codex").unwrap();
        assert_eq!(codex.selected_model.as_deref(), Some("gpt-5.3-codex"));
        agents.leave();
    }

    #[test]
    fn a_cli_not_signed_in_there_says_to_sign_in_from_a_computer() {
        let (agents, events, _root) = agents_on_a_computer();
        agents.select_agent("proj-1".into(), Some("copilot".into()), None, None);
        let waiting = events.wait_until(Duration::from_secs(20), || {
            let info = agents.computer_info("proj-1".into(), "Studio".into());
            info.status
                .as_ref()
                .is_some_and(|s| s.tone == AgentStatusTone::Waiting)
        });
        assert!(waiting, "no sign-in row");
        let status = agents
            .computer_info("proj-1".into(), "Studio".into())
            .status
            .unwrap();
        assert_eq!(status.cli_id, "copilot");
        assert_eq!(
            status.hint.as_deref(),
            Some(
                tf(
                    "cloud.computer.signInOnComputer",
                    &[
                        ("agent", Arg::Text(agent_label("github-copilot"))),
                        ("computer", Arg::Text("Studio".into())),
                        ("account", Arg::Text(account_name("github-copilot"))),
                    ],
                )
                .as_str()
            )
        );
        assert_eq!(status.actions, vec![AgentStatusAction::Retry]);
        assert_eq!(status.code, None);
        assert_eq!(status.auth_url, None);

        // Retry asks the computer's Host again: still not signed in there.
        agents.retry("proj-1".into(), "copilot".into());
        let asked = events.wait_until(Duration::from_secs(20), || {
            let info = agents.computer_info("proj-1".into(), "Studio".into());
            !info.busy && info.status.is_some()
        });
        assert!(asked);
        agents.leave();
    }

    #[test]
    fn a_chat_runs_on_the_computers_host_and_a_refused_turn_asks_for_the_sign_in() {
        let (agents, events, _root) = agents_on_a_computer();
        let choice = |agent: &str| AgentChoice {
            agent: agent.into(),
            model: None,
            effort: None,
        };
        let turn = |id: &str| SubmitTurn {
            request_id: id.into(),
            parts: vec![InputPart::Text {
                text: "hello".into(),
            }],
            ..SubmitTurn::default()
        };

        let codex = agents
            .core
            .computer_port("proj-1", choice("codex"))
            .unwrap();
        let run = codex.submit(turn("turn-1")).expect("Codex runs there");
        assert_eq!(run.provider_id.as_deref(), Some("codex"));

        let claude = agents
            .core
            .computer_port("proj-1", choice("claude"))
            .unwrap();
        let refused = claude
            .submit(turn("turn-2"))
            .expect_err("not signed in there");
        assert_eq!(refused.code, SessionPortErrorCode::Unauthorized);
        assert!(events.wait_until(Duration::from_secs(5), || {
            agents
                .core
                .agents
                .lock()
                .unwrap()
                .readiness("proj-1", "claude")
                == Readiness::NeedsSignIn
        }));
        agents.leave();
    }

    #[test]
    fn a_chat_says_how_reaching_its_computer_goes() {
        let (agents, _events, _root) = agents_on_a_computer();
        let phases = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
        let heard = phases.clone();
        let port = agents
            .core
            .computer_port_with(
                "proj-1",
                AgentChoice {
                    agent: "codex".into(),
                    model: None,
                    effort: None,
                },
                Arc::new(move |phase: Option<&str>| heard.lock().unwrap().push(phase.map(str::to_owned))),
            )
            .unwrap();
        port.submit(SubmitTurn {
            request_id: "turn-1".into(),
            parts: vec![InputPart::Text { text: "hello".into() }],
            ..SubmitTurn::default()
        })
        .expect("Codex runs there");
        let phases = phases.lock().unwrap().clone();
        assert!(phases.contains(&Some(po_client::features::session_ports::cloud_computer::HOST_PHASE.to_owned())), "got {phases:?}");
        assert_eq!(phases.last(), Some(&None), "done reaching: got {phases:?}");
        agents.leave();
    }

    #[test]
    fn debug_demo_agents_shows_menu_waking_and_sign_in_states() {
        po_provider_catalog::install();
        let events = RecordingEvents::new();
        let menu = debug_demo_agents("menu".into(), "demo".into(), events.clone());
        let info = menu.computer_info("demo".into(), "Studio (Demo)".into());
        assert_eq!(info.selected_cli.as_deref(), Some("codex"));
        assert!(info.status.is_none());
        let codex = info.clis.iter().find(|c| c.id == "codex").unwrap();
        assert!(codex.logged_in);
        assert_eq!(codex.models.len(), 2);
        assert!(
            !info
                .clis
                .iter()
                .find(|c| c.id == "copilot")
                .unwrap()
                .logged_in
        );
        menu.leave();

        let waking = debug_demo_agents("waking".into(), "demo".into(), events.clone());
        let status = waking
            .computer_info("demo".into(), "Studio (Demo)".into())
            .status
            .expect("a waking row");
        assert_eq!(status.tone, AgentStatusTone::Busy);
        waking.leave();

        let needs = debug_demo_agents("needs".into(), "demo".into(), events);
        let status = needs
            .computer_info("demo".into(), "Studio (Demo)".into())
            .status
            .expect("a sign-in row");
        assert_eq!(status.tone, AgentStatusTone::Waiting);
        assert!(status.hint.is_some());
        needs.leave();
    }

    #[test]
    fn built_in_agent_chat_runs_on_host_and_lists_sessions_without_hub() {
        use po_client::features::session_ports::cloud_computer::built_in_agent;

        let (agents, events, _root) = agents_on_a_computer();
        let built_in = built_in_agent();
        let port = agents
            .core
            .computer_port(
                "proj-1",
                AgentChoice {
                    agent: built_in.clone(),
                    model: None,
                    effort: None,
                },
            )
            .unwrap();
        let run = port
            .submit(SubmitTurn {
                request_id: "built-in-turn-1".into(),
                parts: vec![InputPart::Text {
                    text: "check workspace".into(),
                }],
                ..SubmitTurn::default()
            })
            .expect("built-in Agent runs on the cloud computer Host");
        assert_eq!(run.provider_id.as_deref(), Some(built_in.as_str()));
        assert!(run.assistant_text.contains("check workspace"));

        // Probe refreshes chats from Host and projects built-in + CLI chats alike.
        agents.probe_status("proj-1".into());
        assert!(events.wait_until(Duration::from_secs(20), || {
            !agents.core.chats("proj-1").is_empty()
        }));
        let infos: Vec<_> = agents
            .core
            .chats("proj-1")
            .iter()
            .filter_map(|chat| crate::places::host_session_info("proj-1", chat))
            .collect();
        assert!(
            infos
                .iter()
                .any(|s| s.id == run.session_id && s.agent_id == built_in),
            "Host session list must expose built-in Agent chats on mobile: {infos:?}"
        );
        agents.leave();
    }

    #[test]
    fn sleeping_cloud_computer_lists_sessions_and_reads_transcript_without_waking() {
        use po_contracts::agent::contract::session_port::FollowedDisplay;
        po_provider_catalog::install();

        struct SleepingHistoryCloud {
            opened: Mutex<usize>,
        }
        impl Transport for SleepingHistoryCloud {
            fn request(&self, request: ApiRequest) -> Result<Value, ServiceError> {
                if request.path.ends_with("/personal-agent/open") {
                    *self.opened.lock().unwrap() += 1;
                    return Ok(json!({"personal_agent": {
                        "id": "wb-1", "state": "running", "host_device_id": DEVICE,
                    }}));
                }
                if request.path.ends_with("/personal-agent") {
                    return Ok(json!({"personal_agent": {
                        "id": "wb-1", "state": "paused", "host_device_id": DEVICE,
                    }}));
                }
                if request.path == format!("/hosts/devices/{DEVICE}/chat-history/sessions") {
                    return Ok(json!({
                        "sessions": [{
                            "id": "sess-mobile-sleep",
                            "workspace_root": "/workspace",
                            "provider_id": "codex",
                            "title": "Mobile sleeping chat",
                            "last_state": "completed",
                            "last_sequence": 2,
                            "created_at": "2026-12-11T00:00:00Z",
                            "updated_at": "2026-12-11T00:02:00Z"
                        }]
                    }));
                }
                if request.path
                    == format!(
                        "/hosts/devices/{DEVICE}/chat-history/sessions/sess-mobile-sleep/events"
                    )
                {
                    return Ok(json!({
                        "session": {
                            "id": "sess-mobile-sleep",
                            "workspace_root": "/workspace",
                            "provider_id": "codex",
                            "title": "Mobile sleeping chat",
                            "last_state": "completed",
                            "last_sequence": 2,
                            "created_at": "2026-12-11T00:00:00Z",
                            "updated_at": "2026-12-11T00:02:00Z"
                        },
                        "events": [
                            {
                                "sequence": 1,
                                "schema_version": 1,
                                "kind": "turn.started",
                                "turn_id": "t1",
                                "emitted_at": "2026-12-11T00:00:01Z",
                                "envelope": {"type": "turn.started", "turnId": "t1", "payload": {"prompt": "Hello from phone"}}
                            },
                            {
                                "sequence": 2,
                                "schema_version": 1,
                                "kind": "assistant.completed",
                                "turn_id": "t1",
                                "item_id": "a1",
                                "emitted_at": "2026-12-11T00:00:02Z",
                                "envelope": {"type": "assistant.completed", "turnId": "t1", "itemId": "a1", "payload": {"text": "Sleeping reply from DB"}}
                            }
                        ],
                        "last_sequence": 2
                    }));
                }
                Err(ServiceError::Status(404))
            }
        }

        let cloud = Arc::new(SleepingHistoryCloud {
            opened: Mutex::new(0),
        });
        let root_dir = tempfile::tempdir().unwrap();
        let root = po_platform::platform::paths::canonical_user_path(root_dir.path()).unwrap();
        let access = Access {
            client: agent_compute_api::Client::new(cloud.clone()),
            hosts: Hosts::new(fake_with_agent(root, Arc::new(CloudHost))),
        };
        let core = AgentsCore::new(Pace::FAST);
        core.set_access_provider(Arc::new(move || Some(access.clone())));
        let events = RecordingEvents::new();
        let handle = core.attach_events(events.clone());
        let agents = Arc::new(MobileAgents { core, handle });

        agents.probe_status("proj-1".into());
        assert!(events.wait_until(Duration::from_secs(10), || {
            !agents.core.chats("proj-1").is_empty()
        }));
        assert_eq!(*cloud.opened.lock().unwrap(), 0, "mobile probe must not wake");
        let chats = agents.core.chats("proj-1");
        assert_eq!(chats[0].id, "sess-mobile-sleep");

        let port = agents
            .core
            .computer_port(
                "proj-1",
                AgentChoice {
                    agent: "codex".into(),
                    model: None,
                    effort: None,
                },
            )
            .unwrap();
        let read = port.read_display(Some("sess-mobile-sleep"), 0).unwrap();
        let mut followed = FollowedDisplay::default();
        assert!(followed.apply(read), "mobile read_display must populate display");
        let text = format!("{:?}", followed.display.display());
        assert!(text.contains("Hello from phone"));
        assert!(text.contains("Sleeping reply from DB"));
        assert_eq!(
            *cloud.opened.lock().unwrap(),
            0,
            "mobile read_display on sleeping cloud computer must not wake"
        );
        agents.leave();
    }

    #[test]
    fn mobile_agents_sign_in_lifecycle_helpers_notify_listener_and_select_hosted_agent() {
        let (agents, events, _root) = agents_on_a_computer();

        let wait_for_change = |events: &RecordingEvents, before: usize| -> bool {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut guard = events.changed.lock().unwrap();
            while guard.iter().filter(|id| id.as_str() == "proj-1").count() <= before {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return false;
                }
                let (next, _) = events
                    .cond
                    .wait_timeout(guard, remaining.min(Duration::from_millis(50)))
                    .unwrap();
                guard = next;
            }
            true
        };
        let count = |events: &RecordingEvents| -> usize {
            events
                .changed
                .lock()
                .unwrap()
                .iter()
                .filter(|id| id.as_str() == "proj-1")
                .count()
        };

        let before = count(&events);
        agents.reopen_sign_in("proj-1".into());
        assert!(wait_for_change(&events, before));

        let before = count(&events);
        agents.cancel_sign_in("proj-1".into());
        assert!(wait_for_change(&events, before));

        let before = count(&events);
        agents.logout("proj-1".into(), "codex".into());
        assert!(wait_for_change(&events, before));

        // request_sign_in for a known CLI re-checks the computer's Host.
        agents.select_agent("proj-1".into(), Some("claude".into()), None, None);
        assert!(events.wait_until(Duration::from_secs(10), || {
            let info = agents.computer_info("proj-1".into(), "Studio".into());
            !info.busy
                && info
                    .status
                    .as_ref()
                    .is_some_and(|s| s.tone == AgentStatusTone::Waiting)
        }));
        let before = count(&events);
        agents.request_sign_in("proj-1".into(), "claude".into());
        assert!(wait_for_change(&events, before));
        assert!(events.wait_until(Duration::from_secs(10), || {
            let info = agents.computer_info("proj-1".into(), "Studio".into());
            !info.busy
                && info
                    .status
                    .as_ref()
                    .is_some_and(|s| s.tone == AgentStatusTone::Waiting)
        }));

        // Unknown CLI ids are safely ignored by request_sign_in and retry.
        agents.request_sign_in("proj-1".into(), "unknown-cli".into());
        agents.retry("proj-1".into(), "unknown-cli".into());

        // Selecting None switches back to the hosted PuppyOne Agent.
        agents.select_agent("proj-1".into(), None, None, None);
        let info = agents.computer_info("proj-1".into(), "Studio".into());
        assert_eq!(info.selected_cli, None);
        assert!(info.status.is_none());

        agents.leave();
    }
}
