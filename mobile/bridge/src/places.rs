//! Where the account's work lives, as the desktop ADE sidebar shows it: the
//! account's computers — each Cloud Computer is one Cloud Project, wearing the
//! look saved in `projects.appearance` (or the same collision-free default
//! desktop picks) and sitting in a Space (a Cloud Machine: the own Personal
//! Machine or a Team Machine) — and the hosted Agent sessions on each, read
//! over the Control Plane without waking any compute.

use std::sync::Arc;

use po_platform::platform;
use po_client::features::cloud::machines_store::{CloudMachinesCore, Status as MachinesStatus};
use po_client::features::session_ports::cloud_computer::cloud_computer_agent;
use po_workspace::cloud::auth::model::Binding;
use po_workspace::workspace::cloud::{catalog, machines, services};
use po_workspace::workspace::computer_identity::{ComputerIdentity, ComputerShape, resolve_cloud_entries};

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
    /// The Space (Cloud Machine) it sits in.
    pub space_id: Option<String>,
    pub space_name: Option<String>,
    /// Last change, Unix milliseconds.
    pub updated_ms: Option<i64>,
    pub can_rename: bool,
    pub can_delete: bool,
}

/// A Space: one Cloud Machine (the account's own Personal Machine or a Team
/// Machine) that holds Cloud Computers.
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
    use po_client::features::session_ports::cloud_computer::map_run_state;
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
    pub peers: po_client::features::machine_directory::MachineDirectory,
    sessions: std::collections::HashMap<String, SessionDirectory>,
    pub load: LoadState,
    pub spaces: Vec<SpaceInfo>,
    pub computers: Vec<ComputerInfo>,
    /// Shared core Cloud Machines state machine + disk cache (`cloud-spaces.v1.json`).
    machines: CloudMachinesCore,
    generation: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            peers: Default::default(),
            sessions: Default::default(),
            load: LoadState::default(),
            spaces: Vec::new(),
            computers: Vec::new(),
            machines: CloudMachinesCore::new(Some(platform::data_dir().join("cloud"))),
            generation: 0,
        }
    }
}

fn spaces_from_machines(list: &[machines::CloudMachine]) -> Vec<SpaceInfo> {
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

pub(crate) fn clear(shared: &Shared) {
    let mut p = shared.places.lock().unwrap();
    p.machines.ensure_for_binding(true, false, false, true, None);
    let generation = p.generation + 1;
    p.load = LoadState::Idle;
    p.sessions.clear();
    p.peers = Default::default();
    p.spaces.clear();
    p.computers.clear();
    p.generation = generation;
    drop(p);
    shared.events.changed(Change::Computers);
}

pub(crate) fn refresh(shared: &Arc<Shared>) {
    let Some(binding) = binding(shared) else { return };
    let (generation, machines_job) = {
        let mut p = shared.places.lock().unwrap();
        p.generation += 1;
        p.load = LoadState::Loading;
        let step = p.machines.ensure_for_binding(
            true,
            true,
            true,
            false,
            Some((shared.broker.clone(), binding.clone())),
        );
        // Hydrate cached Spaces immediately from disk cache if available.
        let cached = p.machines.machines();
        if !cached.is_empty() {
            p.spaces = spaces_from_machines(cached);
        }
        (p.generation, step.job)
    };
    shared.events.changed(Change::Computers);
    let s = shared.clone();
    crate::runtime::get().spawn_blocking(move || {
        let machines_done = machines_job.map(|job| job.run());
        let projects_res = s
            .broker
            .request(&binding, &catalog::projects_request())
            .map(|listing| catalog::parse_projects(&listing))
            .map_err(|e| format!("{e:?}"));
        let mut p = s.places.lock().unwrap();
        if p.generation != generation || self::binding(&s).as_ref() != Some(&binding) {
            return;
        }
        if let Some(done) = machines_done {
            p.machines.finish(done);
        }
        let known_machines: Vec<machines::CloudMachine> = p.machines.machines().to_vec();
        let spaces = spaces_from_machines(&known_machines);
        let machines_failed =
            p.machines.status() == MachinesStatus::Error && known_machines.is_empty();
        match projects_res {
            Ok(projects) if !machines_failed => {
                let mut computers = build_computers(projects, &known_machines);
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
    machines: &[machines::CloudMachine],
) -> Vec<ComputerInfo> {
    // The look each computer saved, then desktop's defaults for the rest.
    let identities = resolve_cloud_entries(&projects);
    let mut computers: Vec<ComputerInfo> = projects
        .into_iter()
        .map(|p| {
            let identity = identities
                .get(&p.id)
                .cloned()
                .unwrap_or_else(|| ComputerIdentity::cloud_deterministic(&p.id));
            let space = p.org.as_deref().and_then(|org| machines.iter().find(|m| m.id == org));
            ComputerInfo {
                shape: identity.shape.id().to_owned(),
                color: services::format_hex_color(identity.color),
                space_id: space.map(|m| m.id.clone()),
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

/// Makes a new Cloud Computer, as desktop's New cloud machine sheet does: one
/// Cloud Project in the account's own Space (or the first Space that takes
/// new ones) wearing `shape` (`imacg3`, …) and `color` (`#RRGGBB`).
/// `operation` names the one intent, so a retried tap makes one computer.
/// The computer joins [`State::computers`] at once; its compute starts the
/// first time something opens it (a chat, its files, its screen).
pub(crate) fn create_computer(
    shared: &Arc<Shared>,
    name: &str,
    shape: &str,
    color: &str,
    operation: &str,
) -> Result<String, crate::MobileError> {
    let failed = |reason: &str| crate::MobileError::Failed { reason: reason.into() };
    let Some(binding) = binding(shared) else {
        return Err(failed("Sign in to make a cloud computer."));
    };
    let space = {
        let p = shared.places.lock().unwrap();
        space_for_new(&p.spaces).map(|s| (s.id.clone(), s.name.clone()))
    };
    let Some((space_id, space_name)) = space else {
        return Err(failed("No Space here can take a new cloud computer."));
    };
    let identity = ComputerIdentity {
        name: None,
        shape: ComputerShape::parse_id(shape).unwrap_or_default(),
        color: services::parse_hex_color(color)
            .unwrap_or_else(|| ComputerIdentity::cloud_deterministic(operation).color),
        banner_color: None,
        banner: None,
    };
    let client = services::Client::new(Arc::new(services::BrokerTransport {
        broker: shared.broker.clone(),
        binding: binding.clone(),
        cancel: po_workspace::cloud::auth::Cancellation::default(),
    }));
    let project = client
        .create_project_with_appearance(name, &space_id, operation, Some(&identity.to_cloud_appearance()))
        .map_err(|e| failed(create_error(&e)))?;

    let mut p = shared.places.lock().unwrap();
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
                color: services::format_hex_color(identity.color),
                space_id: Some(space_id),
                space_name: Some(space_name),
                updated_ms: Some(now_ms()),
                compute: ComputeStatus::Asleep,
                can_rename: true,
                can_delete: true,
            },
        );
    }
    drop(p);
    shared.events.changed(Change::Computers);
    refresh(shared);
    Ok(project.id)
}

/// Where a new computer goes: the account's own Space, else the first Space
/// that takes new computers.
fn space_for_new(spaces: &[SpaceInfo]) -> Option<&SpaceInfo> {
    spaces
        .iter()
        .find(|s| s.is_default && s.can_create_projects)
        .or_else(|| spaces.iter().find(|s| s.can_create_projects))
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
        (_, Some(403)) => "You can't make cloud computers in this Space.",
        _ => "Couldn't make the cloud computer. Try again.",
    }
}

/// Directory reconciliation never probes CLIs or opens a Host. A burst of
/// refreshes during a read requires exactly one subsequent read.
pub(crate) fn load_sessions(shared: &Arc<Shared>, computer_id: String) {
    if computer_id.starts_with("device:") { return; }
    let Some(account) = binding(shared) else { return };
    let Some(access) = shared.agents.current_access() else { return };
    {
        let mut p = shared.places.lock().unwrap();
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
        let host = status.as_ref().ok().map(|wb| wb.as_ref().and_then(|w| w.host_device_id.clone()));
        let result = status.and_then(|wb| {
            match wb.and_then(|wb| wb.host_device_id) {
                Some(device) => read_directory(&access.client, &computer_id, &device),
                None => Ok(Vec::new()),
            }
        });
        let mut p = s.places.lock().unwrap();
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
    shared.places.lock().unwrap().sessions.get(computer_id).is_some_and(|slot| slot.loading)
}

fn read_directory(
    client: &po_workspace::workspace::cloud::agent_compute_api::Client,
    id: &str,
    device: &str,
) -> services::Result<Vec<SessionInfo>> {
    use po_client::features::session_ports::cloud_computer::session_record_to_summary;
    let mut seen = std::collections::HashSet::new();
    let mut rows = Vec::new();
    const PAGE: usize = 100;
    for offset in (0..).step_by(PAGE) {
        let page = client.host_chat_page(device, PAGE, offset)?;
        let previous = seen.len();
        for record in &page {
            if seen.insert(record.id.clone())
                && record.archived_at.is_none()
                && let Some(mut row) = host_session_info(id, &session_record_to_summary(record))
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
    shared.places.lock().unwrap().sessions.get(computer_id)
        .map(|slot| slot.rows.clone()).unwrap_or_default()
}

/// A chat kept by the cloud computer's Host (built-in PuppyOne Agent or CLI).
pub(crate) fn host_session_info(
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
