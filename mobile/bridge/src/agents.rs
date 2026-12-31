//! The user's own CLIs (Claude Code, Codex, GitHub Copilot) on each cloud
//! computer, driven by core's [`ComputerAgents`], as on desktop: every new
//! cloud computer runs a PuppyOne Server that keeps the CLIs installed and runs
//! them; the phone reaches that Server to learn which are signed in there and
//! what models they offer, and its chats with them run there.
//!
//! A CLI signs in once, in a terminal on its computer. A phone has no
//! terminal, so the status row says where to sign in (PuppyOne on a
//! computer), and Retry asks the computer's Server again.
//!
//! Every action changes [`ComputerAgents`], wakes the app's listener, and runs
//! blocking [`Job`]s on background threads (ticking every second while the
//! computer wakes so the app can show the elapsed time).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use po_client::application::chat::domain::session_controls::AgentSessionControlId;
use po_client::application::computers::cloud::{
    Access, AgentChoice, CloudComputerSessionPort, ComputerAgents, ComputerState, Job, Pace, Reach,
    Readiness, StatusTone, Step, account_name, agent_icon_key, agent_label, cloud_agent,
    cloud_agents, reach_with, status_row_for,
};
use po_client::server_access::agent::channel::CatalogStart;
use po_contracts::agent::contract::session_port::{AgentAvailability, AgentCatalogMode};
#[cfg(test)]
use po_contracts::agent::contract::session_port::SessionSummary;
use po_contracts::wake::Wake;
use po_platform::localization::{Arg, tf};
use po_client::cloud_access::account::Cancellation;
use po_client::cloud_access::{computers, services};
use po_client::application::computers::access::ComputerAccess;

use crate::Shared;

/// Told each phase of reaching a cloud computer for a chat (the computer's
/// own, then [`SERVER_PHASE`](po_client::application::computers::cloud::SERVER_PHASE)),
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
    /// Ask the computer's Server again.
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
    /// Elapsed seconds while the computer wakes and its Server answers.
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
    /// The computer's Server keeps every CLI installed.
    pub installed: bool,
    pub installable: bool,
    /// Signed in on the computer: its Server offers it.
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
    /// The computer is being woken and its Server reached.
    pub busy: bool,
    /// The computer was reached: its Server answered.
    pub vm_running: bool,
    /// Elapsed seconds while the computer wakes and its Server answers.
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

type AccessProvider = Arc<dyn Fn(Option<&str>) -> Option<Access> + Send + Sync>;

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
    computers: Mutex<ComputerAccess>,
    watches: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
}

impl AgentsCore {
    pub(crate) fn new(pace: Pace) -> Arc<Self> {
        Arc::new(Self {
            agents: Mutex::new(ComputerAgents::new(pace)),
            access: Mutex::new(None),
            listener: Mutex::new(None),
            computers: Mutex::default(),
            watches: Mutex::default(),
        })
    }

    pub(crate) fn set_access_provider(&self, provider: AccessProvider) {
        *self.access.lock().unwrap() = Some(provider);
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

    pub(crate) fn current_access(&self, project: Option<&str>) -> Option<Access> {
        let provider = self.access.lock().unwrap().clone()?;
        provider(project)
    }

    fn notify(&self, computer_id: &str) {
        if let Some(handle) = self.listener.lock().unwrap().clone() {
            handle.notify(computer_id);
        }
    }

    pub(crate) fn remove_projects(&self, projects: &[String]) {
        for id in projects {
            self.agents.lock().unwrap().forget(id);
            if let Some(watch) = self.watches.lock().unwrap().remove(id) { watch.abort(); }
            self.notify(id);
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
        for (_, watch) in self.watches.lock().unwrap().drain() {
            watch.abort();
        }
        self.computers.lock().unwrap().clear();
        for id in ids {
            self.notify(&id);
        }
    }

    /// The chats the computer's Server keeps, as of the last time it was
    /// reached (reading them wakes nothing).
    #[cfg(test)]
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
    /// turn (or reading its saved conversation) reaches the computer's Server,
    /// saying each phase to `on_phase` on the way (and `None` once done).
    /// A turn the Server refuses for the sign-in marks the CLI signed out.
    pub(crate) fn computer_port_with(
        self: &Arc<Self>,
        computer_id: &str,
        choice: AgentChoice,
        on_phase: PhaseSink,
    ) -> Result<Arc<CloudComputerSessionPort>, String> {
        let access = self
            .current_access(Some(computer_id))
            .ok_or_else(|| "Not signed in.".to_owned())?;
        let pace = self.agents.lock().unwrap().pace();
        let reach: Reach = {
            let Access { client, servers } = access.clone();
            let project = computer_id.to_owned();
            Arc::new(move || {
                let found = reach_with(&client, &servers, &project, pace, |phase| on_phase(Some(phase)));
                on_phase(None);
                found
            })
        };
        let core = Arc::downgrade(self);
        let project = computer_id.to_owned();
        let (cached_device_id, offered) = self.agents.lock().unwrap().project(computer_id)
            .map(|p| (p.server_device_id.clone(), p.offered.clone()))
            .unwrap_or_default();
        Ok(Arc::new(
            CloudComputerSessionPort::new(access.servers, reach, choice)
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
        if let Some(watch) = step.observe {
            let weak = Arc::downgrade(self);
            crate::runtime::get().spawn(async move {
                tokio::time::sleep(watch.delay).await;
                let Some(core) = weak.upgrade() else { return };
                let id = watch.project.clone();
                let access = core.current_access(Some(&id));
                let step = core.agents.lock().unwrap().observe(watch, access);
                core.drive(&id, step);
            });
        }
        if let Some((project, host, updates)) = step.catalog_watch {
            let core = Arc::downgrade(self);
            let key = project.clone();
            let task = crate::runtime::get().spawn(async move {
                let mut cursor = CatalogStart::Follow(updates);
                while let Some(result) = cursor.next(AgentCatalogMode::Detailed).await {
                    let Some(core) = core.upgrade() else { return };
                    let (caps, next) = match result {
                        Ok(snapshot) => (Ok(snapshot.capabilities), Some(snapshot.updates)),
                        Err(error) => (Err(error), None),
                    };
                    if !core.agents.lock().unwrap().update_catalog(&project, &host, caps) { return; }
                    core.notify(&project);
                    let Some(updates) = next else { return };
                    cursor = CatalogStart::Follow(updates);
                }
            });
            if let Some(old) = self.watches.lock().unwrap().insert(key, task) { old.abort(); }
        }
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
        if long && let Some(watch) = self.watches.lock().unwrap().remove(&project) { watch.abort(); }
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
            let access = core.current_access(Some(&project));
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
                    installed: project.is_some_and(|p| p.offered(&agent).is_some() || p.agent_list.iter().flatten().any(|row| {
                        row.id == agent && matches!(row.availability, AgentAvailability::Detected | AgentAvailability::Ready | AgentAvailability::SignInRequired)
                    })),
                    installable: false,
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
            // Retry asks the computer's Server again.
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

}

/// The signed-in account's [`Access`] to its cloud computers: their Cloud
/// status and the way to their ServerConnections.
pub(crate) fn capture_access(shared: &Shared, project: Option<&str>) -> Option<Access> {
    if !shared.directories().cloud() {
        return None;
    }
    let binding = shared.broker.signed_in_binding()?;
    let client = computers::Client::new(Arc::new(services::BrokerTransport {
        broker: shared.broker.clone(),
        binding: binding.clone(),
        cancel: match project {
            Some(id) => shared.project_lease_for(&binding, id)?,
            None => Cancellation::default(),
        },
    }));
    let servers = shared
        .agents
        .computers
        .lock()
        .unwrap()
        .connections(&shared.broker, &binding)?;
    Some(Access { client, servers })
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
    /// Asks the computer's Server again whether `agent` is signed in there.
    fn check_again(&self, computer_id: &str, agent: &str) {
        let access = self.core.current_access(Some(computer_id));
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

    /// Reads whether the computer runs (no wake); asks its Server which CLIs
    /// are signed in there if it does.
    pub fn probe_status(&self, computer_id: String) {
        let access = self.core.current_access(Some(&computer_id));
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
        let access = self.core.current_access(Some(&computer_id));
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
    /// PuppyOne on a computer, this asks the computer's Server again.
    pub fn request_sign_in(&self, computer_id: String, cli_id: String) {
        if let Some(agent) = cloud_agent(&cli_id) {
            self.check_again(&computer_id, &agent);
        }
    }

    /// Nothing to reopen: CLIs sign in on their computer.
    pub fn reopen_sign_in(&self, computer_id: String) {
        self.core.notify(&computer_id);
    }

    /// Asks the computer's Server again (after a failure or a sign-in elsewhere).
    pub fn retry(&self, computer_id: String, cli_id: String) {
        if let Some(agent) = cloud_agent(&cli_id) {
            self.check_again(&computer_id, &agent);
        }
    }

    /// Nothing to cancel: CLIs sign in on their computer.
    pub fn cancel_sign_in(&self, computer_id: String) {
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
        use po_client::application::computers::cloud::CloudComputerEndpoint;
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
            CloudComputerEndpoint {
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
#[path = "../../../tests/regression/agent/integration/po_mobile/agents.rs"]
mod integration_tests;
