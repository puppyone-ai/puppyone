//! Where the account's work lives, as the desktop ADE sidebar shows it: the
//! account's computers — each Cloud Computer is one Cloud Project, wearing the
//! look saved in `projects.appearance` (or the same collision-free default
//! desktop picks) and sitting in a Space (a Cloud Machine: the own Personal
//! Machine or a Team Machine) — and the hosted Agent sessions on each, read
//! over the Control Plane without waking any compute.

use std::sync::Arc;

use po_platform::platform;
use po_client::features::cloud::machines_store::{CloudMachinesCore, Status as MachinesStatus};
use po_client::features::session_ports::cloud_computer::{built_in_agent, cloud_computer_agent};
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
        binding,
        cancel: po_workspace::cloud::auth::Cancellation::default(),
    }));
    let project = client
        .create_project_with_appearance(name, &space_id, operation, Some(&identity.to_cloud_appearance()))
        .map_err(|e| failed(create_error(&e)))?;

    let mut p = shared.places.lock().unwrap();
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

/// Probes whether the cloud computer is running (no wake) and, when it is,
/// reads its Host's chat list (both the built-in PuppyOne Agent and pinned
/// CLIs). The app hears `Change::Sessions` when the Host answers.
pub(crate) fn load_sessions(shared: &Arc<Shared>, computer_id: String) {
    if binding(shared).is_none() {
        return;
    }
    shared.agents.probe_status(&computer_id);
}

/// The computer's chat list, newest first: every chat its Host keeps (built-in
/// PuppyOne Agent and pinned CLIs), as of the last time the computer was
/// reached (reading them wakes nothing).
pub(crate) fn sessions(shared: &Shared, computer_id: &str) -> Vec<SessionInfo> {
    let mut rows: Vec<SessionInfo> = shared
        .agents
        .chats(computer_id)
        .iter()
        .filter_map(|chat| host_session_info(computer_id, chat))
        .collect();
    rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    rows
}

/// A chat kept by the cloud computer's Host (built-in PuppyOne Agent or CLI).
pub(crate) fn host_session_info(
    computer_id: &str,
    chat: &po_contracts::agent::contract::session_port::SessionSummary,
) -> Option<SessionInfo> {
    let agent = match chat.provider_id.as_deref() {
        Some(id) => cloud_computer_agent(id)?,
        None => built_in_agent(),
    };
    let title = chat.title.clone().filter(|t| !t.trim().is_empty());
    Some(SessionInfo {
        shared: false,
        id: chat.id.clone(),
        computer_id: computer_id.to_owned(),
        title: title.unwrap_or_else(|| "New chat".into()),
        agent_id: agent,
        owner_name: None,
        updated_at: chat.updated_at.clone(),
    })
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use po_contracts::agent::contract::session_port::SessionSummary;

    fn space(id: &str, is_default: bool, can_create_projects: bool) -> SpaceInfo {
        SpaceInfo { id: id.into(), name: id.into(), is_default, can_create_projects }
    }

    #[test]
    fn a_new_computer_goes_to_the_own_space_first() {
        let spaces = [space("team", false, true), space("me", true, true)];
        assert_eq!(space_for_new(&spaces).map(|s| s.id.as_str()), Some("me"));
    }

    #[test]
    fn without_room_in_the_own_space_it_goes_to_a_team_that_takes_it() {
        let spaces = [space("me", true, false), space("viewer", false, false), space("team", false, true)];
        assert_eq!(space_for_new(&spaces).map(|s| s.id.as_str()), Some("team"));
        assert!(space_for_new(&[space("me", true, false)]).is_none());
        assert!(space_for_new(&[]).is_none());
    }

    #[test]
    fn creation_errors_read_like_desktops() {
        assert_eq!(
            create_error(&services::Error::ProjectLimitReached),
            "Your plan has no room for another cloud computer."
        );
        assert_eq!(create_error(&services::Error::Status(401)), "Sign in again to make a cloud computer.");
        assert_eq!(create_error(&services::Error::Status(403)), "You can't make cloud computers in this Space.");
        assert_eq!(create_error(&services::Error::Status(500)), "Couldn't make the cloud computer. Try again.");
    }

    #[test]
    fn build_computers_sorts_latest_first_and_attaches_space_metadata() {
        let machines = vec![machines::CloudMachine {
            id: "org-1".into(),
            name: "Personal".into(),
            is_default: true,
            can_create_projects: true,
            ..Default::default()
        }];
        let entries = vec![
            catalog::CloudEntry {
                id: "proj-old".into(),
                name: "Older".into(),
                org: Some("org-1".into()),
                updated: Some(1_000),
                can_rename: true,
                can_delete: false,
                appearance: None,
            },
            catalog::CloudEntry {
                id: "proj-new".into(),
                name: "Newer".into(),
                org: Some("org-1".into()),
                updated: Some(2_000),
                can_rename: true,
                can_delete: true,
                appearance: None,
            },
        ];
        let computers = build_computers(entries, &machines);
        assert_eq!(computers.len(), 2);
        assert_eq!(computers[0].id, "proj-new");
        assert_eq!(computers[0].kind, ComputerKind::Cloud);
        assert_eq!(computers[0].space_id.as_deref(), Some("org-1"));
        assert_eq!(computers[0].space_name.as_deref(), Some("Personal"));
        assert!(computers[0].color.starts_with('#'));
        assert!(!computers[0].shape.is_empty());
        assert_eq!(computers[1].id, "proj-old");
        assert!(!computers[1].can_delete);
    }

    #[test]
    fn host_session_info_maps_agents_falls_back_title_and_filters_unknown_provider() {
        // This test calls the mapper without constructing the mobile client.
        po_provider_catalog::install();
        assert!(!built_in_agent().is_empty());

        let built_in_chat = SessionSummary {
            id: "s-1".into(),
            title: Some("   ".into()),
            provider_id: None,
            updated_at: "2026-12-11T01:00:00Z".into(),
            ..Default::default()
        };
        let info = host_session_info("comp-1", &built_in_chat).expect("built-in session");
        assert_eq!(info.title, "New chat");
        assert_eq!(info.agent_id, built_in_agent());
        assert_eq!(info.computer_id, "comp-1");

        let cli_chat = SessionSummary {
            id: "s-2".into(),
            title: Some("Fix tests".into()),
            provider_id: Some("codex".into()),
            updated_at: "2026-12-11T02:00:00Z".into(),
            ..Default::default()
        };
        let cli_info = host_session_info("comp-1", &cli_chat).expect("codex session");
        assert_eq!(cli_info.title, "Fix tests");
        assert_eq!(cli_info.agent_id, "codex");

        let unknown_chat = SessionSummary {
            id: "s-3".into(),
            title: Some("Unknown".into()),
            provider_id: Some("unsupported-agent".into()),
            updated_at: "2026-12-11T03:00:00Z".into(),
            ..Default::default()
        };
        assert!(host_session_info("comp-1", &unknown_chat).is_none());
    }
}
