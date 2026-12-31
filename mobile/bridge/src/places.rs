//! Each cloud computer has a persistent catalog identity. The legacy
//! SpaceInfo and space_id fields carry organizations across UniFFI.

use std::sync::Arc;

use po_platform::platform;
use po_client::application::computers::cloud::{
    cloud_computer_agent,
    directory::{CloudDirectory, NewComputer, Row},
    projects::{CreationDestinations, ListingFailure},
};
use po_client::cloud_access::account::{Cancellation, model::Binding};
use po_client::cloud_access::{organizations, projects};

use crate::{Change, CreationProblem, DirectoryStatus, MachineTarget, Shared};

#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ComputerKind {
    /// A hosted Cloud Computer (one Cloud Project).
    Cloud,
    /// One of the account's own computers, reached through the backend relay.
    Device,
}

/// Last observed lifecycle, independent of the existence of a Project or chats.
#[derive(uniffi::Enum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ComputeStatus {
    #[default]
    Unknown,
    Running,
    Waking,
    Asleep,
    NotCreated,
    Pausing,
    Retained,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ComputerInfo {
    pub compute: ComputeStatus,
    pub compute_issue: Option<String>,
    pub target: MachineTarget,
    pub name: String,
    /// One of the 12 retro silhouettes (`imacg3`, `nextcube`, …).
    pub shape: String,
    /// `#RRGGBB` from the quiet palette.
    pub color: String,
    /// Owning organization for a cloud computer.
    pub space_id: Option<String>,
    pub space_name: Option<String>,
    /// Last change, Unix milliseconds.
    pub updated_ms: Option<i64>,
    pub can_rename: bool,
    pub can_delete: bool,
}

/// Membership exposed to older mobile builds under its original name.
#[derive(uniffi::Record, Clone, Debug)]
pub struct SpaceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub can_create_projects: bool,
}

/// A read-only directory hint. Never a grant to resolve an interaction.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionActivity {
    Working,
    NeedsReview,
}

fn activity(raw: Option<&str>) -> Option<SessionActivity> {
    use po_client::application::computers::cloud::map_run_state;
    use po_contracts::agent::contract::session_port::DurableRunState as Run;
    let state = raw?.trim().to_ascii_lowercase();
    if matches!(state.as_str(), "needs_answer" | "waiting_answer") {
        return Some(SessionActivity::NeedsReview);
    }
    match map_run_state(&state, Run::OutcomeUnknown) {
        Run::WaitingApproval => Some(SessionActivity::NeedsReview),
        Run::Running | Run::Publishing | Run::Queued => Some(SessionActivity::Working),
        _ => None,
    }
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct SessionInfo {
    pub id: String,
    pub computer_id: String,
    pub title: String,
    /// Cloud picker id or the literal provider id reported by a personal Server.
    pub agent_id: String,
    pub owner_name: Option<String>,
    /// RFC 3339.
    pub updated_at: String,
    /// Visible to the Project's members.
    pub shared: bool,
    #[uniffi(default = None)]
    pub activity: Option<SessionActivity>,
}

#[derive(uniffi::Enum, Clone, Debug, Default, PartialEq, Eq)]
pub enum LoadState {
    #[default]
    Idle,
    Loading,
    Ready,
    Failed { message: String },
}

#[derive(uniffi::Record, Clone)]
pub struct CloudSessionPage {
    pub rows: Vec<SessionInfo>,
    pub status: DirectoryStatus,
}

#[derive(Default)]
struct SessionDirectory {
    page: Option<CloudSessionPage>,
    loading: bool,
    again: bool,
}

pub(crate) struct State {
    login: Option<Binding>,
    pub peers: po_client::application::computers::directory::ComputerDirectory,
    sessions: std::collections::HashMap<String, SessionDirectory>,
    pub load: LoadState,
    pub spaces: Vec<SpaceInfo>,
    pub computers: Vec<ComputerInfo>,
    cloud: CloudDirectory,
}

impl Default for State {
    fn default() -> Self {
        Self {
            login: None,
            peers: Default::default(),
            sessions: Default::default(),
            load: LoadState::default(),
            spaces: Vec::new(),
            computers: Vec::new(),
            cloud: CloudDirectory::new(Some(platform::data_dir().join("cloud"))),
        }
    }
}

fn spaces_from_organizations(list: &[organizations::OrganizationMembership], verified: bool) -> Vec<SpaceInfo> {
    let allowed = CreationDestinations::from_memberships(list);
    list.iter()
        .map(|m| SpaceInfo {
            id: m.id.clone(),
            name: m.name.clone(),
            is_default: m.is_default,
            can_create_projects: verified && allowed.contains(&m.id),
        })
        .collect()
}

fn binding(shared: &Shared) -> Option<Binding> {
    shared.broker.signed_in_binding()
}

impl State {
    pub(crate) fn belongs_to(&self, login: &Binding) -> bool {
        self.login.as_ref() == Some(login)
    }

    fn reset(&mut self, login: Option<Binding>) {
        if self.login.is_some() || login.is_none() { self.cloud.reset(); }
        self.load = LoadState::Idle;
        self.sessions.clear();
        self.peers.reset();
        self.spaces.clear();
        self.computers.clear();
        self.login = login;
    }
}

impl Shared {
    /// A navigation address alone never reopens a retired project.
    pub(crate) fn selected_project(&self, login: &Binding, target: &MachineTarget) -> Option<Cancellation> {
        let p = self.places();
        if !self.directories().cloud() || !p.belongs_to(login) || !p.contains_project(target)
        {
            return None;
        }
        p.cloud.admitted_lease(&target.id, &target.admission)
    }

    /// Bind each live operation to both a login and one admission of a project.
    pub(crate) fn project_lease_for(&self, binding: &Binding, id: &str) -> Option<Cancellation> {
        let mut p = self.places();
        if !p.belongs_to(binding) || !self.directories().cloud() { return None; }
        p.project_lease(id)
    }

    /// The account event arrives asynchronously. A synchronous snapshot or
    /// file/screen request in that gap must never use the previous account.
    pub(crate) fn places(&self) -> std::sync::MutexGuard<'_, State> {
        let mut state = self.places.lock().unwrap();
        let login = binding(self);
        if state.login != login {
            state.reset(login);
        }
        state
    }
}

pub(crate) fn clear(shared: &Shared) {
    shared.places.lock().unwrap().reset(binding(shared));
    shared.events.changed(Change::Computers);
}

pub(crate) fn refresh(shared: &Arc<Shared>) {
    let Some(binding) = binding(shared) else { return };
    if !shared.directories().cloud() {
        let mut state = shared.places();
        state.cloud.reset();
        state.peers.retain_projects(|_| false);
        state.spaces.clear();
        state.computers.clear();
        state.sessions.clear();
        let discovery = shared.deployment.current();
        state.load = if discovery.unavailable() {
            LoadState::Failed {
                message: "Couldn’t check which computers are available. Retry.".into(),
            }
        } else if discovery.snapshot.is_none() {
            LoadState::Loading
        } else {
            LoadState::Ready
        };
        drop(state);
        shared.events.changed(Change::Computers);
        return;
    }
    let job = {
        let mut p = shared.places();
        if !p.belongs_to(&binding) { return; }
        let Some(job) = p.cloud.begin(&shared.broker, &binding) else { return };
        p.load = LoadState::Loading;
        p.spaces = spaces_from_organizations(p.cloud.organizations(), p.cloud.creation_available());
        job
    };
    shared.events.changed(Change::Computers);
    let weak = Arc::downgrade(shared);
    crate::runtime::get().spawn_blocking(move || {
        let response = job.run();
        let Some(s) = weak.upgrade() else { return };
        let mut p = s.places();
        if !p.belongs_to(&binding) || !s.directories().cloud() { return; }
        let Some(update) = p.cloud.finish(response) else { return };
        let removed = p.reconcile(None);
        p.load = match update.failure {
            None => LoadState::Ready,
            Some(ListingFailure::Denied) => LoadState::Failed {
                message: "Cloud computer access was refused. Check your account and retry.".into(),
            },
            Some(_) => LoadState::Failed {
                message: "Couldn’t refresh cloud computers. Retry.".into(),
            },
        };
        drop(p);
        crate::files::directory_changed(&s, &binding);
        if !s.places().belongs_to(&binding) { return; }
        if update.failure == Some(ListingFailure::Denied) {
            s.agents.clear_all();
        } else {
            s.agents.remove_projects(&removed);
        }
        for id in removed {
            s.events.changed(Change::Sessions { computer_id: id });
        }
        s.events.changed(Change::Computers);
        if let Some(retry) = update.retry {
            crate::runtime::get().spawn(async move {
                tokio::time::sleep(retry.after).await;
                let Some(s) = weak.upgrade() else { return };
                if s.directories().cloud() && self::binding(&s).as_ref() == Some(&binding)
                    && s.places().cloud.retry_current(&retry)
                {
                    refresh(&s);
                }
            });
        }
    });
}

impl State {
    pub(crate) fn contains_project(&self, target: &MachineTarget) -> bool {
        target.kind == ComputerKind::Cloud && self.computers.iter().any(|c| &c.target == target)
    }

    pub(crate) fn project_lease(&mut self, id: &str) -> Option<Cancellation> {
        self.cloud.lease(id)
    }

    fn reconcile(&mut self, created: Option<&str>) -> Vec<String> {
        self.spaces = spaces_from_organizations(self.cloud.organizations(), self.cloud.creation_available());
        let mut computers = build_computers(self.cloud.rows(), &mut self.cloud);
        for computer in &mut computers {
            if let Some(old) = self.computers.iter().find(|c| c.target == computer.target) {
                computer.compute = old.compute;
                computer.compute_issue = old.compute_issue.clone();
            } else if created == Some(&computer.target.id) {
                computer.compute = ComputeStatus::NotCreated;
            }
        }
        let removed = self.computers.iter()
            .filter(|computer| self.cloud.excludes(&computer.target.id))
            .map(|computer| computer.target.id.clone()).collect();
        self.sessions.retain(|id, _| !self.cloud.excludes(id));
        self.peers.retain_projects(|id| !self.cloud.excludes(id));
        self.computers = computers;
        removed
    }
}

fn build_computers(rows: Vec<Row>, directory: &mut CloudDirectory) -> Vec<ComputerInfo> {
    rows.into_iter()
        .filter_map(
            |Row {
                 identity,
                 organization,
                 entry,
             }| Some(ComputerInfo {
                shape: identity.shape.id().to_owned(),
                color: projects::format_hex_color(identity.color),
                space_id: entry.org,
                space_name: organization,
                updated_ms: entry.updated,
                compute: ComputeStatus::Unknown,
                compute_issue: None,
                can_rename: entry.can_rename,
                can_delete: entry.can_delete,
                target: MachineTarget::cloud(entry.id.clone(), directory.admission(&entry.id)?),
                name: entry.name,
            }),
        )
        .collect()
}

/// Create one cloud computer in the selected organization. Legacy callers
/// can only use their unique, writable default membership.
/// `operation` names the one intent, so a retried tap makes one computer.
/// The computer joins [`State::computers`] at once; its compute starts the
/// first time something opens it (a chat, its files, its screen).
pub(crate) fn create_computer(
    shared: &Arc<Shared>,
    name: &str,
    shape: &str,
    color: &str,
    operation: &str,
    organization: Option<&str>,
) -> Result<String, crate::MobileError> {
    if !shared.directories().cloud() {
        return Err(CreationProblem::Unavailable.into());
    }
    let Some(binding) = binding(shared) else {
        return Err(CreationProblem::SignInRequired.into());
    };
    let creation = shared.places().cloud.prepare_create(
        &shared.broker, &binding, NewComputer { name, shape, color, operation, organization },
    ).ok_or(CreationProblem::ScopeChanged)?;
    let result = creation.run();
    let mut p = shared.places();
    if !p.belongs_to(&binding) || !shared.directories().cloud()
        || shared.broker.signed_in_binding().as_ref() != Some(&binding)
    {
        return Err(CreationProblem::ScopeChanged.into());
    }
    let created = result.map_err(|error| CreationProblem::from(&error))?;
    let id = p.cloud.publish(created).ok_or(CreationProblem::ScopeChanged)?;
    p.reconcile(Some(&id));
    drop(p);
    shared.events.changed(Change::Computers);
    refresh(shared);
    Ok(id)
}

/// Directory reconciliation never probes CLIs or opens a Server. A burst of
/// refreshes during a read requires exactly one subsequent read.
pub(crate) fn load_sessions(shared: &Arc<Shared>, target: MachineTarget) {
    let Some(account) = binding(shared) else { return };
    let Some(lifetime) = shared.selected_project(&account, &target) else { return };
    let computer_id = target.id;
    let Some(access) = shared.agents.current_access(Some(&computer_id)) else { return };
    {
        let mut p = shared.places();
        if !p.belongs_to(&account) || lifetime.is_cancelled() { return; }
        let slot = p.sessions.entry(computer_id.clone()).or_default();
        if slot.loading {
            slot.again = true;
            return;
        }
        slot.loading = true;
    }
    shared.events.changed(Change::SessionLoading { computer_id: computer_id.clone() });
    let s = shared.clone();
    crate::runtime::get().spawn_blocking(move || loop {
        use po_client::application::computers::cloud::{ComputeStatus as Power, list_sessions, session_record_to_summary};
        let listing = list_sessions(&access.client, &computer_id);
        let compute = match listing.compute {
            Power::Running => ComputeStatus::Running,
            Power::Waking => ComputeStatus::Waking,
            Power::Asleep => ComputeStatus::Asleep,
            Power::Unknown => ComputeStatus::Unknown,
            Power::NotCreated => ComputeStatus::NotCreated,
            Power::Pausing => ComputeStatus::Pausing,
            Power::Retained => ComputeStatus::Retained,
        };
        let issue = listing.observation.failure.and_then(|failure| {
            use po_client::application::computers::cloud::Presence;
            let status = Presence::refusal(failure.code, false);
            (!matches!(status, Presence::Failed) && compute != ComputeStatus::Running)
                .then(|| po_platform::localization::t(status.label_key()).to_owned())
        });
        let result = listing.rows.map(|records| {
            let count = records.len();
            let rows: Vec<_> = records.into_iter().filter_map(|record| {
                let mut row = server_session_info(&computer_id, &session_record_to_summary(&record))?;
                row.activity = activity(record.last_state.as_deref());
                Some(row)
            }).collect();
            let status = if listing.denied {
                DirectoryStatus::Denied
            } else if rows.len() < count {
                DirectoryStatus::Partial
            } else {
                DirectoryStatus::Complete
            };
            CloudSessionPage { rows, status }
        });
        let mut p = s.places();
        if !p.belongs_to(&account) || lifetime.is_cancelled() { return; }
        let Some(slot) = p.sessions.get_mut(&computer_id) else { return };
        // Never replace a good directory with an incomplete page or a network error.
        let publish = result.is_some();
        if let Some(page) = result { slot.page = Some(page); }
        let again = std::mem::take(&mut slot.again);
        slot.loading = again;
        let routes_changed = listing.registration.is_some_and(|id| p.peers.link(&computer_id, id));
        let changed = p.computers.iter_mut().find(|c| c.target.id == computer_id).is_some_and(|c| {
            let changed = c.compute != compute || c.compute_issue != issue;
            c.compute = compute;
            c.compute_issue = issue;
            changed
        });
        drop(p);
        if changed || routes_changed { s.events.changed(Change::Computers); }
        if publish { s.events.changed(Change::Sessions { computer_id: computer_id.clone() }); }
        if !again {
            s.events.changed(Change::SessionLoading { computer_id });
            break;
        }
    });
}

pub(crate) fn sessions_loading(shared: &Shared, computer_id: &str) -> bool {
    shared.places().sessions.get(computer_id).is_some_and(|slot| slot.loading)
}

pub(crate) fn session_page(shared: &Shared, target: &MachineTarget) -> Option<CloudSessionPage> {
    let p = shared.places();
    if !shared.directories().cloud() || !p.contains_project(target) {
        return None;
    }
    p.sessions.get(&target.id)?.page.clone()
}

/// A chat kept by the cloud computer's Server (built-in PuppyOne Agent or CLI).
pub(crate) fn server_session_info(
    computer_id: &str,
    chat: &po_contracts::agent::contract::session_port::SessionSummary,
) -> Option<SessionInfo> {
    let agent = cloud_computer_agent(chat.provider_id.as_deref()?)?;
    session_info(computer_id, chat, crate::agents::app_id(&agent))
}

/// Personal computers may run products outside the cloud CLI catalog.
pub(crate) fn session_info(
    computer_id: &str,
    chat: &po_contracts::agent::contract::session_port::SessionSummary,
    agent: String,
) -> Option<SessionInfo> {
    if agent.trim().is_empty() || chat.id.trim().is_empty() {
        return None;
    }
    let title = chat.title.clone().filter(|t| !t.trim().is_empty());
    Some(SessionInfo {
        shared: false,
        activity: None,
        id: chat.id.clone(),
        computer_id: computer_id.to_owned(),
        title: title.unwrap_or_else(|| "New chat".into()),
        agent_id: agent,
        owner_name: None,
        updated_at: chat.updated_at.clone(),
    })
}

#[cfg(test)]
#[path = "../../../tests/regression/workbench/unit/po_mobile/places.rs"]
mod unit_tests;
