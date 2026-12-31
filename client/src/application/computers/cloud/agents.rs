//! [`ComputerAgents`]: the Agent CLIs on each of the person's cloud computers
//! as the apps know them, and the one place that decides what happens next:
//! read whether the computer runs, reach it (wake it and find its PuppyOne
//! Server), ask its Server which Agents it runs, and open a sign-in there.
//!
//! It never blocks and never spawns. Each call changes the state at once and
//! hands back a [`Step`]: the [`Job`]s to run (network work that blocks) and
//! the sign-in to open. A host runs each job off its UI thread
//! ([`Job::run`]) and gives the [`Done`] back to [`ComputerAgents::finish`],
//! which may ask for more. Desktop drives it from a GPUI entity; the phone
//! bridge from plain threads. Both see the same states in the same order.
//!
//! The computer's Server installs the CLIs itself; nothing here installs one.
//! A CLI signs in on the computer, in a terminal there running its own
//! sign-in ([`SignIn`]); the apps that can show a terminal open it. Whether a
//! CLI is signed in is what the Server says: it runs the ones that are, and a
//! turn of one that is not comes back refused
//! ([`ComputerAgents::signed_out`]).
use super::catalog::{
    agent_icon_key, agent_label, built_in_agent, cloud_agent, cloud_agents, cloud_computer_agent,
    is_built_in_agent,
};
use super::history::session_record_to_summary;
use super::reach::{CloudComputerEndpoint, is_missing_server, reach_reporting};
use crate::cloud_access::failure::Described;
use super::{AgentChoice, Observation, Pace};
use crate::agent::contract::session_port::{
    AgentAvailability, AgentCatalogMode, AgentListing, AgentSessionPort, MachineCapabilities,
    ProviderCapability, SessionPortError, SessionSummary,
};
use crate::application::chat::domain::session_controls::{
    AgentSessionControl, AgentSessionControlId, AgentSessionControlOption,
};
use crate::server_access::agent::channel::{CatalogUpdates, AgentCatalogStream, AgentClient};
use crate::cloud_access::computers::{CatalogAgent, Client, PersonalAgentWorkbench};
use crate::cloud_access::services::Error as ServiceError;
use crate::server_access::protocol::sign_in_launcher;
use crate::server_access::connections::ServerConnections;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The canonical id of one of the computer's Agents (`copilot` is
/// `github-copilot`); anything else as given.
fn canonical(agent: &str) -> String {
    cloud_computer_agent(agent).unwrap_or_else(|| agent.to_owned())
}

/// What a job needs to reach the person's cloud computers: their Cloud
/// status and the way to their computers' ServerConnections.
#[derive(Clone)]
pub struct Access {
    pub client: Client,
    pub servers: Arc<ServerConnections>,
}

/// What a call asks of its host once the state has changed.
#[must_use = "run its jobs and open its sign-in"]
#[derive(Default)]
pub struct Step {
    /// A bounded, read-only poll for an existing server operation.
    pub observe: Option<Observe>,
    /// Work to run off the UI thread; give each [`Done`] back to
    /// [`ComputerAgents::finish`].
    pub jobs: Vec<Job>,
    /// A sign-in to open on the computer.
    pub sign_in: Option<SignIn>,
    /// Only issued after the account epoch and reached Server were accepted.
    pub catalog_watch: Option<(String, CloudComputerEndpoint, CatalogUpdates)>,
}

impl Step {
    fn job(project: &str, epoch: u64, attempt: Arc<()>, work: Work) -> Self {
        Self {
            jobs: vec![Job {
                attempt,
                epoch,
                project: project.to_owned(),
                work,
            }],
            sign_in: None,
            observe: None,
            catalog_watch: None,
        }
    }
}

/// A CLI signing in on a cloud computer: a terminal on the computer's Server
/// running `launcher` (the CLI's own sign-in, without a browser there).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignIn {
    pub project: String,
    pub agent: String,
    pub endpoint: CloudComputerEndpoint,
    pub launcher: String,
}

/// Blocking work for one computer.
pub struct Job {
    attempt: Arc<()>,
    epoch: u64,
    project: String,
    work: Work,
}

pub struct Observe {
    pub project: String,
    pub delay: std::time::Duration,
    attempt: Arc<()>,
    until: Instant,
}

enum Work {
    Observe {
        client: Client,
        until: Instant,
    },
    Probe {
        access: Access,
    },
    Reach {
        refresh: bool,
        access: Access,
        phase: Arc<Mutex<Option<String>>>,
        pace: Pace,
    },
}

/// A finished [`Job`], for [`ComputerAgents::finish`].
pub struct Done {
    refusal: Option<Described>,
    attempt: Arc<()>,
    epoch: u64,
    project: String,
    outcome: Outcome,
}

/// How many of the computer's chats a reach lists.
const LISTED_CHATS: usize = 50;

/// A reached computer: its Server, what it runs and its chats.
struct Reached {
    endpoint: CloudComputerEndpoint,
    catalog: AgentCatalogStream,
    chats: Option<Vec<SessionSummary>>,
}

enum Outcome {
    Observed(
        Result<Option<PersonalAgentWorkbench>, ServiceError>,
        Instant,
    ),
    Probe {
        status: Result<Option<PersonalAgentWorkbench>, ServiceError>,
        catalog: Option<Vec<CatalogAgent>>,
        chats: Option<Vec<SessionSummary>>,
    },
    Reach(Result<Reached, SessionPortError>),
}

impl Job {
    /// The cloud computer (Cloud Project) it works on.
    pub fn project(&self) -> &str {
        &self.project
    }

    /// Reaching the computer: a wait the person watches, so the host may
    /// redraw its elapsed time while it runs.
    pub fn is_long(&self) -> bool {
        matches!(self.work, Work::Reach { .. })
    }

    /// Does the work. Blocks (network, polling); never call it on a UI thread.
    pub fn run(self) -> Done {
        let project = self.project;
        let mut refusal = None;
        let outcome = match self.work {
            Work::Observe { client, until } => Outcome::Observed(client.status(&project), until),
            Work::Probe { access } => {
                let client = access.client;
                let status = client.status(&project);
                let catalog = if status.is_ok() {
                    client.catalog(&project).ok().filter(|list| !list.is_empty())
                } else {
                    None
                };
                // A turn can be newer than the persisted directory. Reuse only
                // an existing connection to the exact enrolled Server.
                let chats = status
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .and_then(|wb| {
                        let device = wb.server_device_id.as_deref()?;
                        if wb.is_running()
                            && let Some(session) = super::reach::blocking(
                                access.servers.existing_agent_session(device),
                            )
                            && let Ok(rows) = AgentClient::direct(
                                session,
                                crate::agent::contract::session_port::MachineKind::Cloud,
                                None,
                            )
                            .list_sessions(LISTED_CHATS)
                        {
                            return Some(rows);
                        }
                        client
                            .list_server_chat_sessions(device, LISTED_CHATS)
                            .ok()
                            .map(|rows| rows.iter().map(session_record_to_summary).collect())
                    });
                Outcome::Probe {
                    status,
                    catalog,
                    chats,
                }
            }
            Work::Reach {
                refresh,
                access,
                phase,
                pace,
            } => Outcome::Reach((|| {
                let endpoint = reach_reporting(
                    &access.client,
                    &access.servers,
                    &project,
                    pace,
                    |p| {
                        *phase.lock().unwrap() = Some(p.to_owned());
                    },
                    |detail| refusal = Some(detail),
                )?;
                // Reach already runs on a worker and needs the full catalog.
                let port = AgentClient::remote_ssh(
                    access.servers.clone(),
                    endpoint.folder_id.clone(),
                    endpoint.name.clone(),
                );
                Ok(Reached {
                    catalog: port.agent_catalog(AgentCatalogMode::Detailed, refresh)?,
                    chats: port.list_sessions(LISTED_CHATS).ok(),
                    endpoint,
                })
            })()),
        };
        Done {
            epoch: self.epoch,
            attempt: self.attempt,
            project,
            outcome,
            refusal,
        }
    }
}

/// Where a cloud computer stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ComputerState {
    /// Nothing read yet.
    #[default]
    Unknown,
    /// Reading whether it runs.
    Checking,
    /// Read-only lifecycle result. Only an explicit reach can contact the Server.
    Observed(Observation),
    /// Waking it and waiting for its Server.
    Reaching,
    /// Its Server answers.
    Reached(CloudComputerEndpoint),
    /// Set up before Agents ran on it: it has no Server.
    NoServer,
    /// This server has no personal cloud computers (404/405).
    Unsupported,
    Failed(String),
}

/// One cloud computer's Agents as the apps know them.
#[derive(Clone, Debug, Default)]
pub struct Computer {
    pub refusal: Option<Described>,
    pub state: ComputerState,
    // A fresh token even if a project disappears and returns within one login.
    attempt: Arc<()>,
    inspected_at: Option<Instant>,
    /// What the computer is doing while it is reached (`queued`, `starting`,
    /// ..., `host`).
    pub phase: Arc<Mutex<Option<String>>>,
    pub reach_started_at: Option<Instant>,
    /// The computer's enrolled PuppyOne Server device id, once learned from
    /// status or reach (used to read persisted history without waking).
    pub server_device_id: Option<String>,
    /// What its Server runs, once reached.
    pub offered: Option<Vec<ProviderCapability>>,
    pub agent_list: Option<Vec<AgentListing>>,
    /// The backend's pinned CLI catalog (`GET /projects/{id}/agent-compute/catalog`),
    /// loaded without waking the cloud computer.
    pub catalog: Option<Vec<CatalogAgent>>,
    /// The chats its Server keeps (the Agents' records live there), newest
    /// first, as of the last time it was reached.
    pub chats: Vec<SessionSummary>,
    /// Agents its Server said are not signed in there.
    pub signed_out: HashSet<String>,
    /// The Agent whose sign-in terminal is open on the computer.
    pub signing_in: Option<String>,
    /// The person asked to sign this Agent in; its terminal opens once the
    /// computer is reached.
    pub sign_in_requested: Option<String>,
    /// The chosen Agent; `None` chooses the hosted PuppyOne Agent.
    pub selected: Option<String>,
    pub models: HashMap<String, String>,
    pub efforts: HashMap<String, String>,
}

/// How ready one Agent is on one cloud computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Readiness {
    /// Not reached yet: choosing it (or its first turn) reaches it.
    Unknown,
    /// Waking the computer or waiting for its Server.
    Preparing,
    /// Its Server runs it.
    Ready,
    /// Not signed in on the computer.
    NeedsSignIn,
    /// Its sign-in terminal is open on the computer.
    SigningIn,
    NoServer,
    Unsupported,
    Failed(String),
}

impl Computer {
    pub fn observation_stale(&self) -> bool {
        let ComputerState::Observed(row) = &self.state else { return false };
        let lifetime = match row.power {
            super::ComputeStatus::Waking | super::ComputeStatus::Pausing => 5,
            super::ComputeStatus::Unknown => 10,
            _ => 60,
        };
        self.inspected_at
            .is_some_and(|at| at.elapsed().as_secs() >= lifetime)
    }

    fn apply_catalog(&mut self, caps: MachineCapabilities) {
        self.signed_out
            .retain(|id| !caps.providers.iter().any(|p| &p.id == id));
        self.offered = Some(caps.providers);
        self.agent_list = caps.agent_list;
    }

    /// What the computer's Server offers for `agent`, once reached.
    pub fn offered(&self, agent: &str) -> Option<&ProviderCapability> {
        self.offered
            .as_ref()?
            .iter()
            .find(|p| p.id == agent || (is_built_in_agent(agent) && is_built_in_agent(&p.id)))
    }

    /// The third-party Agent CLIs on this cloud computer: prefers the backend's
    /// pinned catalog (`GET /agent-compute/catalog`), falling back to the
    /// offline pure-data provider catalog before the server has answered.
    pub fn cloud_cli_ids(&self) -> Vec<String> {
        // The deployment policy still bounds what may run on a VM.
        let mut allowed = self
            .catalog
            .as_ref()
            .filter(|list| !list.is_empty())
            .map(|rows| {
                rows.iter()
                    .filter_map(|entry| cloud_agent(&entry.id))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(cloud_agents);
        if let Some(rows) = &self.agent_list {
            allowed.retain(|id| self.listed_action(rows, id).is_some());
        }
        allowed
    }

    /// Once the Server answered, only offer actions it can actually perform.
    fn listed_action(&self, rows: &[AgentListing], agent: &str) -> Option<Readiness> {
        let row = rows.iter().find(|row| row.id == agent)?;
        match row.availability {
            AgentAvailability::Ready if self.offered(agent).is_some() => Some(Readiness::Ready),
            AgentAvailability::SignInRequired if row.can_sign_in => Some(Readiness::NeedsSignIn),
            _ => None,
        }
    }

    /// Display name for `agent`: prefers Server's `ProviderCapability`, then the
    /// backend catalog name, then the offline pure-data provider catalog.
    pub fn cli_label(&self, agent: &str) -> String {
        if let Some(offered) = self.offered(agent)
            && !offered.display_name.is_empty()
        {
            return offered.display_name.clone();
        }
        if let Some(entry) = self
            .catalog
            .as_ref()
            .and_then(|list| list.iter().find(|c| c.id == agent && !c.name.is_empty()))
        {
            return entry.name.clone();
        }
        agent_label(agent)
    }

    /// Icon key for `agent`: prefers Server's `ProviderCapability`, then the
    /// offline pure-data provider catalog.
    pub fn cli_icon_key(&self, agent: &str) -> String {
        if let Some(icon) = self.offered(agent).and_then(|p| p.icon_key.as_deref())
            && !icon.is_empty()
        {
            return icon.to_owned();
        }
        agent_icon_key(agent)
    }

    pub fn readiness(&self, agent: &str) -> Readiness {
        match &self.state {
            ComputerState::NoServer => return Readiness::NoServer,
            ComputerState::Unsupported => return Readiness::Unsupported,
            ComputerState::Failed(message) => return Readiness::Failed(message.clone()),
            _ => {}
        }
        if is_built_in_agent(agent) {
            return match self.state {
                ComputerState::Reaching => Readiness::Preparing,
                ComputerState::Reached(_) => Readiness::Ready,
                _ => Readiness::Unknown,
            };
        }
        if self.signing_in.as_deref() == Some(agent) {
            return Readiness::SigningIn;
        }
        if matches!(self.state, ComputerState::Reaching) {
            return Readiness::Preparing;
        }
        if self.signed_out.contains(agent) {
            if self
                .agent_list
                .as_ref()
                .is_some_and(|rows| !rows.iter().any(|row| row.id == agent && row.can_sign_in))
            {
                return Readiness::Failed(crate::localization::t("hosts.agent.chooseAgain").into());
            }
            return Readiness::NeedsSignIn;
        }
        if let Some(rows) = &self.agent_list
            && matches!(self.state, ComputerState::Reached(_))
        {
            return self.listed_action(rows, agent).unwrap_or_else(|| {
                Readiness::Failed(crate::localization::t("hosts.agent.chooseAgain").into())
            });
        }
        match (&self.state, &self.offered) {
            (ComputerState::Reached(_), Some(_)) if self.offered(agent).is_some() => {
                Readiness::Ready
            }
            // Installed by the Server but not runnable: not signed in there.
            (ComputerState::Reached(_), Some(_)) => Readiness::NeedsSignIn,
            _ => Readiness::Unknown,
        }
    }

    /// The model and reasoning-effort controls for `agent`: its Server's models
    /// (and per-model reasoning efforts) once reached, with a chat's own
    /// `saved` model (or the computer's choice) selected.
    pub fn controls_for(&self, agent: &str, saved: Option<&str>) -> Vec<AgentSessionControl> {
        let Some(offered) = self.offered(agent) else {
            return Vec::new();
        };
        let resolved = offered.resolved_models();
        if resolved.is_empty() {
            return Vec::new();
        }
        let known = |id: &&str| resolved.iter().any(|m| m.id == *id);
        let selected_model = saved
            .filter(known)
            .or_else(|| self.models.get(agent).map(String::as_str).filter(known))
            .or_else(|| {
                resolved
                    .iter()
                    .find(|m| m.is_default)
                    .map(|m| m.id.as_str())
            })
            .or_else(|| resolved.first().map(|m| m.id.as_str()))
            .map(str::to_owned);
        let mut controls = vec![AgentSessionControl {
            id: AgentSessionControlId::Model,
            value: selected_model.clone(),
            options: resolved
                .iter()
                .map(|m| AgentSessionControlOption {
                    value: m.id.clone(),
                    label: m.display_label().to_owned(),
                    description: m.description.clone(),
                    efforts: m.reasoning_efforts.clone(),
                    default_effort: m.effective_default_effort().map(str::to_owned),
                    ..Default::default()
                })
                .collect(),
        }];
        if let Some(active_id) = selected_model.as_deref()
            && let Some(active_model) = resolved.iter().find(|m| m.id == active_id)
            && !active_model.reasoning_efforts.is_empty()
        {
            let known_effort =
                |e: &&str| active_model.reasoning_efforts.iter().any(|opt| opt == *e);
            let selected_effort = self
                .efforts
                .get(agent)
                .map(String::as_str)
                .filter(known_effort)
                .or_else(|| active_model.effective_default_effort())
                .map(str::to_owned);
            controls.push(AgentSessionControl {
                id: AgentSessionControlId::Effort,
                value: selected_effort,
                options: active_model
                    .reasoning_efforts
                    .iter()
                    .map(|effort| AgentSessionControlOption {
                        value: effort.clone(),
                        label: effort.clone(),
                        ..Default::default()
                    })
                    .collect(),
            });
        }
        controls
    }

    /// The Agent chosen for new chats on this computer (`Some` when a CLI is
    /// selected; `None` when the default built-in PuppyOne Agent is active).
    pub fn active_selection(&self) -> Option<AgentChoice> {
        let agent = self.selected.clone()?;
        Some(self.choice_for(&agent))
    }

    /// The effective Agent choice for new chats on this computer: the chosen
    /// CLI if one is selected, otherwise the built-in PuppyOne Agent.
    pub fn effective_choice(&self) -> AgentChoice {
        let agent = self.selected.clone().unwrap_or_else(built_in_agent);
        self.choice_for(&agent)
    }

    fn choice_for(&self, agent: &str) -> AgentChoice {
        let controls = self.controls_for(agent, None);
        let model = controls
            .iter()
            .find(|c| c.id == AgentSessionControlId::Model)
            .and_then(|c| c.value.clone())
            .or_else(|| self.models.get(agent).cloned());
        let effort = controls
            .iter()
            .find(|c| c.id == AgentSessionControlId::Effort)
            .and_then(|c| c.value.clone())
            .or_else(|| self.efforts.get(agent).cloned());
        AgentChoice {
            effort,
            agent: agent.to_owned(),
            model,
        }
    }

    /// Reaching it is under way.
    pub fn is_reaching(&self) -> bool {
        matches!(self.state, ComputerState::Reaching)
    }
}

/// Every cloud computer's Agents, by Cloud Project.
pub struct ComputerAgents {
    epoch: u64,
    projects: HashMap<String, Computer>,
    pace: Pace,
}

impl ComputerAgents {
    pub fn new(pace: Pace) -> Self {
        Self {
            epoch: 0,
            projects: HashMap::new(),
            pace,
        }
    }

    pub fn pace(&self) -> Pace {
        self.pace
    }

    /// Forgets everything (sign-out or another account).
    pub fn clear_all(&mut self) {
        self.epoch += 1;
        self.projects.clear();
    }

    /// A membership can disappear while unrelated computers remain available.
    pub fn forget(&mut self, project: &str) {
        self.projects.remove(project);
    }

    /// The cloud computers (Cloud Projects) known so far.
    pub fn projects(&self) -> impl Iterator<Item = &str> {
        self.projects.keys().map(String::as_str)
    }

    pub fn project(&self, project_id: &str) -> Option<&Computer> {
        self.projects.get(project_id)
    }

    /// The Agent chosen on `project_id`'s computer (`None`: the hosted one).
    pub fn selected_agent(&self, project_id: &str) -> Option<String> {
        self.project(project_id)?.selected.clone()
    }

    pub fn active_selection(&self, project_id: &str) -> Option<AgentChoice> {
        self.project(project_id)?.active_selection()
    }

    pub fn readiness(&self, project_id: &str, agent: &str) -> Readiness {
        self.project(project_id)
            .map_or(Readiness::Unknown, |p| p.readiness(&canonical(agent)))
    }

    /// Records a reached computer and what its Server runs (tests, captures).
    pub fn seed_reached(
        &mut self,
        project_id: &str,
        endpoint: CloudComputerEndpoint,
        offered: Vec<ProviderCapability>,
    ) {
        let entry = self.entry(project_id);
        entry.state = ComputerState::Reached(endpoint);
        entry.offered = Some(offered);
    }

    /// Dev captures: puts the computer at `state` (nothing runs).
    #[doc(hidden)]
    pub fn lab_set_state(&mut self, project_id: &str, state: ComputerState) {
        self.entry(project_id).state = state;
    }

    fn entry(&mut self, project_id: &str) -> &mut Computer {
        self.projects.entry(project_id.to_owned()).or_default()
    }

    /// Discovery only reads the Cloud catalog, status and saved chats. A
    /// remembered picker selection is not permission to start compute.
    pub fn probe_status(&mut self, project_id: &str, access: Option<Access>) -> Step {
        if let Some(entry) = self.project(project_id) {
            match &entry.state {
                ComputerState::Unknown | ComputerState::Failed(_) => {}
                ComputerState::Observed(_) if entry.observation_stale() => {}
                _ => return Step::default(),
            }
        }
        let Some(access) = access else {
            return Step::default();
        };
        let epoch = self.epoch;
        let entry = self.entry(project_id);
        entry.attempt = Arc::new(());
        entry.refusal = None;
        entry.state = ComputerState::Checking;
        Step::job(
            project_id,
            epoch,
            entry.attempt.clone(),
            Work::Probe { access },
        )
    }

    /// Re-check the token after the timer fires. A removed/readded project,
    /// a new login, or a concurrent user action cancels this watch.
    pub fn observe(&mut self, watch: Observe, access: Option<Access>) -> Step {
        let Some(entry) = self.projects.get_mut(&watch.project) else { return Step::default() };
        if !Arc::ptr_eq(&entry.attempt, &watch.attempt) {
            return Step::default();
        }
        let Some(access) = access.filter(|_| Instant::now() < watch.until) else {
            entry.state = ComputerState::Unknown;
            return Step::default();
        };
        entry.attempt = Arc::new(());
        Step::job(
            &watch.project,
            self.epoch,
            entry.attempt.clone(),
            Work::Observe {
                client: access.client,
                until: watch.until,
            },
        )
    }

    /// Wakes the computer if it sleeps and asks its Server which Agents it
    /// runs. Never twice at once; a computer without a Server stays so.
    pub fn reach(&mut self, project_id: &str, access: Option<Access>) -> Step {
        self.reach_catalog(project_id, access, false)
    }

    fn reach_catalog(&mut self, project_id: &str, access: Option<Access>, refresh: bool) -> Step {
        if self.project(project_id).is_some_and(|p| {
            matches!(
                p.state,
                ComputerState::Reaching | ComputerState::NoServer | ComputerState::Unsupported
            )
        }) {
            return Step::default();
        }
        let Some(access) = access else {
            return Step::default();
        };
        let pace = self.pace;
        let epoch = self.epoch;
        let entry = self.entry(project_id);
        entry.attempt = Arc::new(());
        entry.refusal = None;
        entry.state = ComputerState::Reaching;
        entry.reach_started_at = Some(Instant::now());
        *entry.phase.lock().unwrap() = Some("queued".into());
        Step::job(
            project_id,
            epoch,
            entry.attempt.clone(),
            Work::Reach {
                refresh,
                access,
                phase: entry.phase.clone(),
                pace,
            },
        )
    }

    /// `None` chooses the hosted PuppyOne Agent; `Some(agent)` one of the
    /// computer's CLIs, whose computer starts getting ready.
    pub fn select_agent(
        &mut self,
        project_id: &str,
        agent: Option<String>,
        access: Option<Access>,
    ) -> Step {
        let agent = match agent {
            Some(id) => {
                let Some(agent) = cloud_agent(&id) else {
                    return Step::default();
                };
                Some(agent)
            }
            None => None,
        };
        let entry = self.entry(project_id);
        entry.selected = agent.clone();
        if agent.is_none() || matches!(entry.state, ComputerState::Reached(_)) {
            return Step::default();
        }
        self.reach(project_id, access)
    }

    /// Picks a model or reasoning effort for the computer's chosen Agent (or
    /// the built-in Agent when no CLI is selected).
    pub fn select_control(&mut self, project_id: &str, id: AgentSessionControlId, value: String) {
        let agent = self
            .selected_agent(project_id)
            .unwrap_or_else(built_in_agent);
        self.select_control_for(project_id, &agent, id, value);
    }

    /// Picks a model or reasoning effort for a chat of `agent`.
    pub fn select_control_for(
        &mut self,
        project_id: &str,
        agent: &str,
        id: AgentSessionControlId,
        value: String,
    ) {
        let agent = canonical(agent);
        let entry = self.entry(project_id);
        match id {
            AgentSessionControlId::Model => {
                entry.models.insert(agent, value);
            }
            AgentSessionControlId::Effort => {
                entry.efforts.insert(agent, value);
            }
            AgentSessionControlId::Mode => {}
        }
    }

    /// The person signs `agent` in on the computer: its terminal opens there
    /// now, or once the computer is reached.
    pub fn request_sign_in(
        &mut self,
        project_id: &str,
        agent: &str,
        access: Option<Access>,
    ) -> Step {
        let Some(agent) = cloud_agent(agent) else {
            return Step::default();
        };
        let entry = self.entry(project_id);
        entry.sign_in_requested = Some(agent);
        if matches!(entry.state, ComputerState::Reached(_)) {
            return Step {
                jobs: Vec::new(),
                observe: None,
                catalog_watch: None,
                sign_in: self.take_sign_in(project_id),
            };
        }
        self.reach(project_id, access)
    }

    /// The asked-for sign-in, once the computer is reached.
    fn take_sign_in(&mut self, project_id: &str) -> Option<SignIn> {
        let entry = self.projects.get_mut(project_id)?;
        let ComputerState::Reached(endpoint) = &entry.state else {
            return None;
        };
        let agent = entry.sign_in_requested.take()?;
        if let Some(rows) = &entry.agent_list
            && !rows.iter().any(|row| row.id == agent && row.can_sign_in)
        {
            return None;
        }
        entry.signing_in = Some(agent.clone());
        Some(SignIn {
            project: project_id.to_owned(),
            launcher: sign_in_launcher(&agent),
            endpoint: endpoint.clone(),
            agent,
        })
    }

    /// The computer's Server refused a turn of `agent`: nobody signed it in
    /// there.
    pub fn signed_out(&mut self, project_id: &str, agent: &str) {
        let agent = canonical(agent);
        let entry = self.entry(project_id);
        if entry.signing_in == Some(agent.clone()) {
            entry.signing_in = None;
        }
        entry.signed_out.insert(agent);
    }

    /// `agent`'s sign-in terminal ended (or the person says it is done):
    /// ask its Server again.
    pub fn sign_in_ended(&mut self, project_id: &str, agent: &str, access: Option<Access>) -> Step {
        let agent = canonical(agent);
        let entry = self.entry(project_id);
        if entry.signing_in == Some(agent.clone()) {
            entry.signing_in = None;
        }
        entry.signed_out.remove(&agent);
        self.check_again(project_id, access)
    }

    /// The status row's Retry / Check again: forget what failed and reach
    /// the computer again (a new computer's Server may have enrolled since).
    pub fn check_again(&mut self, project_id: &str, access: Option<Access>) -> Step {
        let entry = self.entry(project_id);
        if let Some(agent) = entry.selected.clone() {
            entry.signed_out.remove(&agent);
        }
        if matches!(
            entry.state,
            ComputerState::Failed(_) | ComputerState::Reached(_) | ComputerState::NoServer
        ) {
            entry.state = ComputerState::Unknown;
        }
        self.reach_catalog(project_id, access, true)
    }

    /// Only the already-reached Server can update this project. No wake,
    /// history reload or follow-up sign-in on an invalidation.
    pub fn update_catalog(
        &mut self,
        project: &str,
        endpoint: &CloudComputerEndpoint,
        result: Result<MachineCapabilities, SessionPortError>,
    ) -> bool {
        let Some(entry) = self.projects.get_mut(project) else {
            return false;
        };
        if !matches!(&entry.state, ComputerState::Reached(active) if active == endpoint) {
            return false;
        }
        match result {
            Ok(caps) => entry.apply_catalog(caps),
            Err(err) => {
                entry.state = ComputerState::Failed(err.message);
                entry.offered = None;
                entry.agent_list = None;
            }
        }
        true
    }

    /// Takes in a finished job and decides what comes next.
    pub fn finish(&mut self, done: Done, _access: Option<Access>) -> Step {
        // Even a successful reply may have been queued before logout. Do not
        // recreate a project or start a follow-up job under a new identity.
        if done.epoch != self.epoch
            || !self
                .projects
                .get(&done.project)
                .is_some_and(|p| Arc::ptr_eq(&p.attempt, &done.attempt))
        {
            return Step::default();
        }
        let project = done.project;
        match done.outcome {
            Outcome::Probe {
                status,
                catalog,
                chats,
            } => self.finish_probe(&project, status, catalog, chats, None),
            Outcome::Observed(status, until) => self.finish_probe(&project, status, None, None, Some(until)),
            Outcome::Reach(result) => self.finish_reach(&project, result, done.refusal),
        }
    }

    fn finish_probe(
        &mut self,
        project: &str,
        result: Result<Option<PersonalAgentWorkbench>, ServiceError>,
        catalog: Option<Vec<CatalogAgent>>,
        chats: Option<Vec<SessionSummary>>,
        until: Option<Instant>,
    ) -> Step {
        // Discovery can finish after an explicit reach already supplied newer
        // information. Never recreate a removed project from an old probe.
        let Some(entry) = self.projects.get_mut(project) else { return Step::default() };
        if until.is_none() && entry.state != ComputerState::Checking {
            return Step::default();
        }
        if let Some(catalog) = catalog {
            entry.catalog = Some(catalog);
        }
        let denied = result.as_ref().err().is_some_and(|e| {
            crate::application::account::directory_refused(e.status_code())
        });
        if result.is_ok() || denied {
            let device = result
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .and_then(|wb| wb.server_device_id.clone());
            if denied || device.is_none() || entry.server_device_id != device {
                entry.chats.clear();
                entry.offered = None;
                entry.agent_list = None;
            }
            entry.server_device_id = device;
        }
        if let Some(chats) = chats {
            entry.chats = chats;
        }
        entry.inspected_at = Some(Instant::now());
        entry.state = if result.as_ref().is_err_and(Client::is_route_missing) {
            entry.selected = None;
            ComputerState::Unsupported
        } else {
            ComputerState::Observed(Observation::inspect(&result))
        };
        if let ComputerState::Observed(row) = &entry.state
            && matches!(
                row.power,
                super::ComputeStatus::Waking | super::ComputeStatus::Pausing
            )
        {
            let now = Instant::now();
            let mut until = until.unwrap_or(now + self.pace.wake_timeout);
            if let Some(deadline) = row.deadline_ms {
                let ms = deadline
                    .saturating_sub(chrono::Utc::now().timestamp_millis())
                    .max(0);
                until = until.min(now + std::time::Duration::from_millis(ms.min(620_000) as u64));
            }
            if now >= until {
                entry.state = ComputerState::Unknown;
            } else {
                return Step {
                    observe: Some(Observe {
                        project: project.to_owned(),
                        delay: self.pace.wake_poll.min(until - now),
                        attempt: entry.attempt.clone(),
                        until,
                    }),
                    ..Step::default()
                };
            }
        }
        Step::default()
    }

    fn finish_reach(&mut self, project: &str, result: Result<Reached, SessionPortError>, refusal: Option<Described>) -> Step {
        let Some(entry) = self.projects.get_mut(project) else { return Step::default() };
        if entry.state != ComputerState::Reaching {
            return Step::default();
        }
        entry.reach_started_at = None;
        entry.refusal = refusal;
        *entry.phase.lock().unwrap() = None;
        match result {
            Ok(Reached {
                endpoint,
                catalog,
                chats,
            }) => {
                // Its registration, which chat history is read by, comes from the
                // computer's status; a `vm:` address is not one.
                if !endpoint.device_id.starts_with("vm:") {
                    entry.server_device_id = Some(endpoint.device_id.clone());
                }
                entry.state = ComputerState::Reached(endpoint.clone());
                entry.apply_catalog(catalog.capabilities);
                if let Some(chats) = chats {
                    entry.chats = chats;
                }
                Step {
                    jobs: Vec::new(),
                    observe: None,
                    catalog_watch: Some((project.to_owned(), endpoint, catalog.updates)),
                    sign_in: self.take_sign_in(project),
                }
            }
            Err(error) => {
                entry.offered = None;
                entry.agent_list = None;
                entry.sign_in_requested = None;
                entry.state = if refusal.is_none() && is_missing_server(&error) {
                    ComputerState::NoServer
                } else {
                    ComputerState::Failed(error.message)
                };
                Step::default()
            }
        }
    }
}
