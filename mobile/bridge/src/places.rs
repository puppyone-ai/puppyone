//! Each cloud computer has a persistent catalog identity. The legacy
//! SpaceInfo and space_id fields carry organizations across UniFFI.

use std::sync::Arc;

use po_platform::platform;
use po_client::application::account::organizations_store::{
    OrganizationStore, Status as OrganizationStatus,
};
use po_client::application::computers::cloud::cloud_computer_agent;
use po_client::cloud_access::account::model::Binding;
use po_client::cloud_access::{catalog, organizations, projects, services};
use po_client::application::computers::identity::{
    ComputerIdentity, ComputerShape, resolve_cloud_entries,
};

use crate::{Change, Shared};

#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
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
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ComputerInfo {
    pub compute: ComputeStatus,
    pub id: String,
    pub name: String,
    pub kind: ComputerKind,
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

#[derive(Default)]
struct SessionDirectory {
    rows: Vec<SessionInfo>,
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
    /// Shared core Cloud Machines state machine + disk cache (`cloud-spaces.v1.json`).
    memberships: OrganizationStore,
    generation: u64,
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
            memberships: OrganizationStore::new(Some(platform::data_dir().join("cloud"))),
            generation: 0,
        }
    }
}

fn spaces_from_organizations(list: &[organizations::OrganizationMembership]) -> Vec<SpaceInfo> {
    list.iter()
        .map(|m| SpaceInfo {
            id: m.id.clone(),
            name: m.name.clone(),
            is_default: m.is_default,
            can_create_projects: m.can_create_projects,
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
        self.memberships
            .ensure_for_binding(true, false, false, true, None);
        self.generation += 1;
        self.load = LoadState::Idle;
        self.sessions.clear();
        self.peers.reset();
        self.spaces.clear();
        self.computers.clear();
        self.login = login;
    }
}

impl Shared {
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
        state.generation += 1;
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
    let (generation, machines_job) = {
        let mut p = shared.places();
        if !p.belongs_to(&binding) {
            return;
        }
        p.generation += 1;
        p.load = LoadState::Loading;
        let step = p.memberships.ensure_for_binding(
            true,
            true,
            true,
            false,
            Some((shared.broker.clone(), binding.clone())),
        );
        // Hydrate cached Spaces immediately from disk cache if available.
        let cached = p.memberships.organizations();
        if !cached.is_empty() {
            p.spaces = spaces_from_organizations(cached);
        }
        (p.generation, step.job)
    };
    shared.events.changed(Change::Computers);
    let s = shared.clone();
    crate::runtime::get().spawn_blocking(move || {
        let machines_done = machines_job.map(|job| job.run());
        let projects_res =
            catalog::read_projects(&s.broker, &binding).map_err(|e| format!("{e:?}"));
        let mut p = s.places();
        if p.generation != generation || !s.directories().cloud() || self::binding(&s).as_ref() != Some(&binding) {
            return;
        }
        if let Some(done) = machines_done {
            p.memberships.finish(done);
        }
        let known_memberships: Vec<organizations::OrganizationMembership> =
            p.memberships.organizations().to_vec();
        let spaces = spaces_from_organizations(&known_memberships);
        let machines_failed =
            p.memberships.status() == OrganizationStatus::Error && known_memberships.is_empty();
        match projects_res {
            Ok(projects) if !machines_failed => {
                let mut computers = build_computers(projects, &known_memberships);
                for computer in &mut computers {
                    if let Some(old) = p.computers.iter().find(|c| c.id == computer.id) {
                        computer.compute = old.compute;
                    }
                }
                p.spaces = spaces;
                p.sessions.retain(|id, _| computers.iter().any(|c| &c.id == id));
                p.peers.retain_projects(|id| computers.iter().any(|c| c.id == id));
                p.computers = computers;
                p.load = LoadState::Ready;
            }
            Ok(_) => {
                p.load = LoadState::Failed {
                    message: "Unable to load Cloud Machines".into(),
                };
            }
            Err(message) => {
                if !spaces.is_empty() {
                    p.spaces = spaces;
                }
                p.load = LoadState::Failed { message };
            }
        }
        drop(p);
        s.events.changed(Change::Computers);
    });
}

fn build_computers(
    projects: Vec<catalog::CloudEntry>,
    memberships: &[organizations::OrganizationMembership],
) -> Vec<ComputerInfo> {
    // The look each computer saved, then desktop's defaults for the rest.
    let projects: Vec<_> = projects
        .into_iter()
        .filter(|p| {
            // Old authorized responses without an owner keep their original
            // address. Never show an explicitly revoked organization.
            p.org
                .as_ref()
                .is_none_or(|org| memberships.iter().any(|m| &m.id == org))
        })
        .collect();
    let identities = resolve_cloud_entries(&projects);
    let mut computers: Vec<ComputerInfo> = projects
        .into_iter()
        .map(|p| {
            let identity = identities
                .get(&p.id)
                .cloned()
                .unwrap_or_else(|| ComputerIdentity::cloud_deterministic(&p.id));
            let space = p
                .org
                .as_deref()
                .and_then(|org| memberships.iter().find(|m| m.id == org));
            ComputerInfo {
                shape: identity.shape.id().to_owned(),
                color: projects::format_hex_color(identity.color),
                space_id: p.org.clone(),
                space_name: space.map(|m| m.name.clone()),
                updated_ms: p.updated,
                compute: ComputeStatus::Unknown,
                can_rename: p.can_rename,
                can_delete: p.can_delete,
                kind: ComputerKind::Cloud,
                id: p.id,
                name: p.name,
            }
        })
        .collect();
    // Latest first, as desktop's catalog lists them.
    computers.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms).then_with(|| a.name.cmp(&b.name)));
    computers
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
    let failed = |reason: &str| crate::MobileError::Failed { reason: reason.into() };
    if !shared.directories().cloud() {
        return Err(failed("Cloud computers are disabled on this deployment."));
    }
    let Some(binding) = binding(shared) else {
        return Err(failed("Sign in to make a cloud computer."));
    };
    let space = {
        let p = shared.places();
        if !p.belongs_to(&binding) {
            return Err(failed("Account changed."));
        }
        space_for_new(&p.spaces, organization).map(|s| (s.id.clone(), s.name.clone()))
    };
    let Some((space_id, space_name)) = space else {
        return Err(failed("Choose an organization where you can create a cloud computer."));
    };
    let identity = ComputerIdentity {
        name: None,
        shape: ComputerShape::parse_id(shape).unwrap_or_default(),
        color: projects::parse_hex_color(color)
            .unwrap_or_else(|| ComputerIdentity::cloud_deterministic(operation).color),
        banner_color: None,
        banner: None,
    };
    let client = services::Client::new(Arc::new(services::BrokerTransport {
        broker: shared.broker.clone(),
        binding: binding.clone(),
        cancel: po_client::cloud_access::account::Cancellation::default(),
    }));
    let project = client
        .create_project_with_appearance(name, &space_id, operation, Some(&identity.to_cloud_appearance()))
        .map_err(|e| failed(create_error(&e)))?;

    let mut p = shared.places();
    if self::binding(shared).as_ref() != Some(&binding) {
        return Err(failed("Account changed."));
    }
    if !p.computers.iter().any(|c| c.id == project.id) {
        p.computers.insert(
            0,
            ComputerInfo {
                id: project.id.clone(),
                name: project.name.clone(),
                kind: ComputerKind::Cloud,
                shape: identity.shape.id().to_owned(),
                color: projects::format_hex_color(identity.color),
                space_id: Some(space_id),
                space_name: Some(space_name),
                updated_ms: Some(now_ms()),
                compute: ComputeStatus::Asleep,
                can_rename: project.can("project.settings.manage"),
                can_delete: project.can("project.delete"),
            },
        );
    }
    drop(p);
    shared.events.changed(Change::Computers);
    refresh(shared);
    Ok(project.id)
}

/// Check the destination again at submission. Old bridge callers can use
/// their default but can never fall through to an unrelated membership.
fn space_for_new<'a>(spaces: &'a [SpaceInfo], requested: Option<&str>) -> Option<&'a SpaceInfo> {
    let mut matches = spaces.iter().filter(|s| match requested {
        Some(id) => !id.is_empty() && s.id == id,
        None => s.is_default,
    });
    let space = matches.next()?;
    (matches.next().is_none() && space.can_create_projects).then_some(space)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// What went wrong, in the words desktop's sheet uses.
fn create_error(error: &services::Error) -> &'static str {
    match (error, error.status_code()) {
        (services::Error::ProjectLimitReached, _) => "Your plan has no room for another cloud computer.",
        (services::Error::Unavailable, _) => "Can't reach PuppyOne Cloud. Check your connection and try again.",
        (_, Some(401)) => "Sign in again to make a cloud computer.",
        (_, Some(403)) => "You cannot create cloud computers in this organization.",
        _ => "Couldn't make the cloud computer. Try again.",
    }
}

/// Directory reconciliation never probes CLIs or opens a Server. A burst of
/// refreshes during a read requires exactly one subsequent read.
pub(crate) fn load_sessions(shared: &Arc<Shared>, computer_id: String) {
    if computer_id.starts_with("device:") { return; }
    let Some(account) = binding(shared) else { return };
    let Some(access) = shared.agents.current_access() else { return };
    {
        let mut p = shared.places();
        if binding(shared).as_ref() != Some(&account) { return; }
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
        let status = access.client.status(&computer_id);
        let compute = match &status {
            Ok(Some(wb)) if wb.is_running() => ComputeStatus::Running,
            Ok(Some(wb)) if wb.is_waking() => ComputeStatus::Waking,
            Ok(Some(wb)) if wb.operation_error().is_some() => ComputeStatus::Unknown,
            Ok(_) => ComputeStatus::Asleep,
            Err(_) => ComputeStatus::Unknown,
        };
        let host = status.as_ref().ok().map(|wb| wb.as_ref().and_then(|w| w.server_device_id.clone()));
        let result = status.and_then(|wb| {
            match wb.and_then(|wb| wb.server_device_id) {
                Some(device) => read_directory(&access.client, &computer_id, &device),
                None => Ok(Vec::new()),
            }
        });
        let mut p = s.places();
        if binding(&s).as_ref() != Some(&account) { return; }
        let Some(slot) = p.sessions.get_mut(&computer_id) else { return };
        // Never replace a good directory with an incomplete page or a network error.
        let publish = result.is_ok();
        if let Ok(rows) = result { slot.rows = rows; }
        let again = std::mem::take(&mut slot.again);
        slot.loading = again;
        let routes_changed = host.is_some_and(|id| p.peers.link(&computer_id, id));
        let changed = p.computers.iter_mut().find(|c| c.id == computer_id).is_some_and(|c| {
            std::mem::replace(&mut c.compute, compute) != compute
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

fn read_directory(
    client: &po_client::cloud_access::computers::Client,
    id: &str,
    device: &str,
) -> services::Result<Vec<SessionInfo>> {
    use po_client::application::computers::cloud::session_record_to_summary;
    let mut seen = std::collections::HashSet::new();
    let mut rows = Vec::new();
    const PAGE: usize = 100;
    for offset in (0..).step_by(PAGE) {
        let page = client.server_chat_page(device, PAGE, offset)?;
        let previous = seen.len();
        for record in &page {
            if seen.insert(record.id.clone())
                && record.archived_at.is_none()
                && let Some(mut row) = server_session_info(id, &session_record_to_summary(record))
            {
                row.activity = activity(record.last_state.as_deref());
                rows.push(row);
            }
        }
        if page.len() < PAGE { break; }
        if previous == seen.len() {
            return Err(services::Error::Invalid("host chat directory cursor"));
        }
    }
    rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(rows)
}

pub(crate) fn sessions(shared: &Shared, computer_id: &str) -> Vec<SessionInfo> {
    shared.places().sessions.get(computer_id)
        .map(|slot| slot.rows.clone()).unwrap_or_default()
}

/// A chat kept by the cloud computer's Server (built-in PuppyOne Agent or CLI).
pub(crate) fn server_session_info(
    computer_id: &str,
    chat: &po_contracts::agent::contract::session_port::SessionSummary,
) -> Option<SessionInfo> {
    let agent = cloud_computer_agent(chat.provider_id.as_deref()?)?;
    session_info(computer_id, chat, agent)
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
