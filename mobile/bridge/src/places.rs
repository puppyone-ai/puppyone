//! Where the account's work lives, as the desktop ADE sidebar shows it: the
//! account's computers — each Cloud Computer is one Cloud Project, wearing the
//! look saved in `projects.appearance` (or the same collision-free default
//! desktop picks) and sitting in a Space (a Cloud Machine: the own Personal
//! Machine or a Team Machine) — and the hosted Agent sessions on each, read
//! over the Control Plane without waking any compute.

use std::collections::HashMap;
use std::sync::Arc;

use po_platform::platform;
use po_session::features::cloud::machines_store::{CloudMachinesCore, Status as MachinesStatus};
use po_session::features::session_ports::cloud_byo::{
    self as byo_store, ByoSessionSummary,
};
use po_session::features::session_ports::cloud_hosted::storage_dir;
use po_workspace::cloud::auth::Cancellation;
use po_workspace::cloud::auth::model::Binding;
use po_workspace::workspace::cloud::{agent, catalog, machines, services};
use po_workspace::workspace::computer_identity::{ComputerIdentity, cloud_defaults};

use crate::{Change, Shared};

#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum ComputerKind {
    /// A hosted Cloud Computer (one Cloud Project).
    Cloud,
    /// One of the account's own computers, reached through the backend relay.
    Device,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ComputerInfo {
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
}

#[derive(uniffi::Enum, Clone, Debug, Default, PartialEq, Eq)]
pub enum LoadState {
    #[default]
    Idle,
    Loading,
    Ready,
    Failed { message: String },
}

pub(crate) struct State {
    pub load: LoadState,
    pub spaces: Vec<SpaceInfo>,
    pub computers: Vec<ComputerInfo>,
    /// The sessions on each computer, as the Control Plane lists them.
    pub sessions: HashMap<String, Vec<agent::Session>>,
    /// Personal BYO sessions on each computer (synced + local index).
    pub byo_sessions: HashMap<String, Vec<ByoSessionSummary>>,
    /// Shared core Cloud Machines state machine + disk cache (`cloud-spaces.v1.json`).
    machines: CloudMachinesCore,
    generation: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            load: LoadState::default(),
            spaces: Vec::new(),
            computers: Vec::new(),
            sessions: HashMap::new(),
            byo_sessions: HashMap::new(),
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
    p.spaces.clear();
    p.computers.clear();
    p.sessions.clear();
    p.byo_sessions.clear();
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
        if p.generation != generation {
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
                let computers = build_computers(projects, &known_machines);
                p.spaces = spaces;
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
    let own: HashMap<String, ComputerIdentity> = projects
        .iter()
        .filter_map(|p| {
            let appearance = p.appearance.as_ref()?;
            Some((p.id.clone(), ComputerIdentity::from_cloud_appearance(&p.id, appearance, None)))
        })
        .collect();
    let defaults = cloud_defaults(projects.iter().map(|p| p.id.as_str()), &own);
    let mut computers: Vec<ComputerInfo> = projects
        .into_iter()
        .map(|p| {
            let identity = own
                .get(&p.id)
                .or_else(|| defaults.get(&p.id))
                .cloned()
                .unwrap_or_else(|| ComputerIdentity::cloud_deterministic(&p.id));
            let space = p.org.as_deref().and_then(|org| machines.iter().find(|m| m.id == org));
            ComputerInfo {
                shape: identity.shape.id().to_owned(),
                color: services::format_hex_color(identity.color),
                space_id: space.map(|m| m.id.clone()),
                space_name: space.map(|m| m.name.clone()),
                updated_ms: p.updated,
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

pub(crate) fn load_sessions(shared: &Arc<Shared>, computer_id: String) {
    let Some(binding) = binding(shared) else { return };
    let s = shared.clone();
    crate::runtime::get().spawn_blocking(move || {
        let storage = agent::AgentTarget::control_plane(s.broker.clone(), binding.clone(), computer_id.clone())
            .map(|t| t.storage);
        let transport = Arc::new(agent::BrokerTransport {
            broker: s.broker.clone(),
            binding: binding.clone(),
            cancel: Cancellation::default(),
            wait: std::time::Duration::from_secs(20),
        });
        let client = agent::Client::new_optional(transport, computer_id.clone(), None);
        let hosted = client.project_sessions().ok();
        let byo = storage.as_deref().map(|storage| {
            let dir = storage_dir();
            if let Some(pa_client) = crate::agents::personal_agent_client(&s)
                && let Ok(listed) = pa_client.list_sessions(&computer_id, 100)
            {
                let summaries: Vec<ByoSessionSummary> = listed
                    .sessions
                    .into_iter()
                    .filter_map(ByoSessionSummary::from_wire)
                    .collect();
                byo_store::merge_remote_summaries(&dir, storage, &summaries, &listed.deleted_session_ids);
            }
            byo_store::list(&dir, storage)
        });
        if hosted.is_none() && byo.is_none() {
            return;
        }
        {
            let mut places = s.places.lock().unwrap();
            if let Some(mut rows) = hosted {
                rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                places.sessions.insert(computer_id.clone(), rows);
            }
            if let Some(rows) = byo {
                places.byo_sessions.insert(computer_id.clone(), rows);
            }
        }
        s.events.changed(Change::Sessions { computer_id });
    });
}

pub(crate) fn sessions(shared: &Shared, computer_id: &str) -> Vec<SessionInfo> {
    let places = shared.places.lock().unwrap();
    let mut all: Vec<SessionInfo> = places
        .sessions
        .get(computer_id)
        .map(|rows| rows.iter().map(|r| session_info(computer_id, r)).collect())
        .unwrap_or_default();
    if let Some(byo) = places.byo_sessions.get(computer_id) {
        all.extend(byo.iter().map(|r| byo_session_info(computer_id, r)));
    }
    all.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    all
}

pub(crate) fn byo_session_info(computer_id: &str, r: &ByoSessionSummary) -> SessionInfo {
    SessionInfo {
        shared: false,
        id: r.session_id.clone(),
        computer_id: computer_id.to_owned(),
        title: if r.title.trim().is_empty() { "New chat".into() } else { r.title.clone() },
        agent_id: r.runtime_id.clone(),
        owner_name: None,
        updated_at: r.updated_at.clone(),
    }
}

pub(crate) fn session_info(computer_id: &str, r: &agent::Session) -> SessionInfo {
    SessionInfo {
        shared: r.is_shared(),
        id: r.id.clone(),
        computer_id: computer_id.to_owned(),
        title: r.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "New chat".into()),
        agent_id: r.agent_id.clone(),
        owner_name: r.owner_name.clone(),
        updated_at: r.updated_at.clone(),
    }
}
