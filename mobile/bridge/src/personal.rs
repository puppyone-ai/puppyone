//! A catalog read never opens a tunnel. Only an explicit folder action uses the
//! owner's Server, with the same device/folder binding and grants as desktop.
use std::sync::{Arc, Weak};

use po_client::application::computers::directory::{DirectoryFailure, FolderAdmission};
use po_client::server_access::agent::AgentClient;
use po_client::server_access::agent::remote::LazyRemoteAgentSessionPort;
use po_client::cloud_access::account::model::Binding;
use po_client::application::workspace::Workspace;
use po_client::server_access::{files as device, protocol::Capability, connections::ServerConnections};

use crate::{
    ChatEvents, FileContent, FileEntry, LiveChat, MachineTarget, MobileError, SessionInfo, Shared, blocking, chat,
    files, places,
};

#[derive(uniffi::Record)]
pub struct PersonalComputerInfo {
    pub target: MachineTarget,
    pub registration: String,
    pub entry_folder: Option<String>,
    pub name: String,
    pub online: bool,
    pub paused: bool,
    pub platform: String,
    pub last_seen_at: Option<String>,
    pub folders: Vec<SharedFolderInfo>,
}

/// Display metadata only. The original SharedFolder remains the transport and authority.
#[derive(uniffi::Record)]
pub struct PersonalChatProject {
    pub id: String,
    pub name: String,
    pub sessions: Vec<String>,
}

#[derive(uniffi::Record)]
pub struct PersonalHistoryPage {
    pub projects: Vec<PersonalChatProject>,
    pub history_only: Vec<SessionInfo>,
    pub rows: Vec<SessionInfo>,
    pub complete: bool,
}

#[derive(uniffi::Record)]
pub struct SharedFolderInfo {
    pub id: String,
    pub label: String,
    pub read_admission: String,
    pub write_admission: Option<String>,
    pub agent_admission: Option<String>,
    pub handle: Arc<SharedFolder>,
}

#[derive(uniffi::Object)]
pub struct SharedFolder {
    owner: Weak<Shared>,
    account: Binding,
    servers: Arc<ServerConnections>,
    device: String,
    registration: String,
    folder: String,
    admission: FolderAdmission,
    revision: i64,
    pub(crate) is_home: bool,
    name: String,
    computer_name: String,
}

fn unavailable() -> MobileError {
    MobileError::Failed {
        reason: "This shared folder is not available. Refresh your computers.".into(),
    }
}

pub(crate) async fn catalog(shared: Arc<Shared>) -> Result<Vec<PersonalComputerInfo>, MobileError> {
    if !shared.directories().personal() {
        return Ok(Vec::new());
    }
    let account = shared.broker.signed_in_binding().ok_or_else(unavailable)?;
    let servers = shared.personal_connections.lock().unwrap()
        .connections(&shared.broker, &account)
        .ok_or_else(unavailable)?;
    // UniFFI's executor need not have a Tokio runtime.
    let pool = servers.clone();
    let revision = {
        let mut state = shared.places();
        if !state.belongs_to(&account) {
            return Err(unavailable());
        }
        state.peers.begin()
    };
    if let Some(mut revision) = revision {
        loop {
            let pool = pool.clone();
            let result = crate::runtime::get()
                .spawn(async move {
                    po_client::application::computers::directory::read_inventory(&pool).await
                })
                .await
                .map_err(|_| DirectoryFailure::Unavailable)
                .and_then(|r| r.map_err(DirectoryFailure::from));
            let next = {
                let mut state = shared.places();
                if !shared.directories().personal() || shared.broker.signed_in_binding().as_ref() != Some(&account) {
                    return Err(unavailable());
                }
                let again = state
                    .peers
                    .finish_connected(revision, result, &servers)
                    .ok_or_else(unavailable)?;
                if again { state.peers.begin() } else { None }
            };
            shared.events.changed(crate::Change::Computers);
            let Some(next) = next else { break };
            revision = next;
        }
    }
    let state = shared.places();
    if !shared.directories().personal() || !state.belongs_to(&account) || state.peers.failure.is_some() {
        return Err(unavailable());
    }
    Ok(project(&shared, &account, &servers, &state))
}

pub(crate) fn refresh(shared: &Arc<Shared>) {
    if !shared.directories().personal() {
        shared.places().peers.reset();
        shared.personal_connections.lock().unwrap().clear();
        shared.events.changed(crate::Change::Computers);
        return;
    }
    let s = shared.clone();
    crate::runtime::get().spawn(async move {
        let _ = catalog(s).await;
    });
}

#[derive(uniffi::Record)]
pub struct PersonalIssue {
    pub message: String,
    pub retryable: bool,
}

impl From<DirectoryFailure> for PersonalIssue {
    fn from(issue: DirectoryFailure) -> Self {
        let message = match issue {
            DirectoryFailure::SessionRevoked => {
                "Computer access for this sign-in was revoked. Sign out and sign in again."
            }
            DirectoryFailure::DeviceRevoked => {
                "This device's computer access was revoked. Review access in Settings."
            }
            DirectoryFailure::Denied => {
                "Computer access was denied. Check your account in Settings."
            }
            DirectoryFailure::Unavailable => "Couldn’t refresh personal computers. Retry",
        };
        Self {
            message: message.into(),
            retryable: issue == DirectoryFailure::Unavailable,
        }
    }
}

#[derive(uniffi::Record)]
pub struct MachineSnapshot {
    pub cloud: Vec<crate::ComputerInfo>,
    pub personal: Vec<PersonalComputerInfo>,
    pub personal_issue: Option<PersonalIssue>,
    pub personal_loaded: bool,
}

pub(crate) fn snapshot(shared: &Arc<Shared>) -> MachineSnapshot {
    let binding = shared.broker.signed_in_binding();
    let directories = shared.directories();
    let enabled = directories.personal();
    let servers = binding.as_ref().filter(|_| enabled).and_then(|account| {
        shared.personal_connections.lock().unwrap().connections(&shared.broker, account)
    });
    let state = shared.places();
    let personal = match (binding, servers) {
        (Some(account), Some(servers)) if state.belongs_to(&account) => {
            project(shared, &account, &servers, &state)
        }
        _ => vec![],
    };
    MachineSnapshot {
        cloud: if directories.cloud() { state.computers.clone() } else { Vec::new() },
        personal,
        personal_issue: state.peers.failure.filter(|_| enabled).map(Into::into),
        personal_loaded: if enabled { state.peers.loaded } else { shared.deployment.current().snapshot.is_some() },
    }
}

fn project(
    shared: &Arc<Shared>,
    account: &Binding,
    servers: &Arc<ServerConnections>,
    state: &places::State,
) -> Vec<PersonalComputerInfo> {
    state
        .peers
        .peers()
        .filter_map(|view| computer(shared, account, servers, &state.peers, view))
        .collect()
}

fn computer(
    shared: &Arc<Shared>,
    account: &Binding,
    servers: &Arc<ServerConnections>,
    peers: &po_client::application::computers::directory::ComputerDirectory,
    view: po_client::application::computers::PeerView<'_>,
) -> Option<PersonalComputerInfo> {
    let device = view.device;
    let target = MachineTarget::personal(&device.id, peers.admission(&device.id)?);
    let online = view.reachable();
    let mut folders = Vec::new();
    for f in view.paths {
        let Some(admission) = peers.folder_admission(&device.id, &f.id) else { continue };
        let Some(read) = admission.key(Capability::Read) else { continue };
        folders.push(SharedFolderInfo {
            id: f.id.clone(),
            label: device.path_label(f),
            read_admission: read.to_owned(),
            write_admission: admission.key(Capability::Write).map(str::to_owned),
            agent_admission: admission.key(Capability::Agent).map(str::to_owned),
            handle: Arc::new(SharedFolder {
                owner: Arc::downgrade(shared),
                account: account.clone(),
                servers: servers.clone(),
                device: device.id.clone(),
                registration: device.registration().to_owned(),
                folder: f.id.clone(),
                admission: admission.clone(),
                revision: f.revision,
                is_home: f.is_home,
                name: f.name.clone(),
                computer_name: device.name.clone(),
            }),
        });
    }
    Some(PersonalComputerInfo {
        target,
        registration: device.registration().to_owned(),
        entry_folder: device
            .entry_project(None)
            .filter(|entry| online && folders.iter().any(|row| row.id == entry.id))
            .map(|entry| entry.id.clone()),
        name: device.name.clone(),
        online,
        paused: device.paused(),
        platform: device.platform.clone(),
        last_seen_at: device.last_seen_at.clone(),
        folders,
    })
}

impl SharedFolder {
    pub(crate) fn current(&self, need: Capability) -> Result<Arc<Shared>, MobileError> {
        let shared = self
            .owner
            .upgrade()
            .filter(|s| s.directories().personal() && s.broker.signed_in_binding().as_ref() == Some(&self.account))
            .ok_or_else(unavailable)?;
        {
            let state = shared.places();
            if !state.peers.folder_admission(&self.device, &self.folder)
                .is_some_and(|now| now.retains(&self.admission, need))
            {
                return Err(unavailable());
            }
            state.peers.peer(&self.device)
                .filter(|v| v.device.registration() == self.registration)
                .and_then(|v| v.path(&self.folder, need))
                .filter(|f| f.revision == self.revision && f.is_home == self.is_home)
                .ok_or_else(unavailable)?;
        }
        Ok(shared)
    }

    fn check_agent(&self) -> Result<(), MobileError> {
        self.current(Capability::Agent)?;
        self.servers
            .bind_folder(&self.device, &self.folder)
            .map_err(|_| unavailable())
    }

    pub(crate) fn agent_client(&self) -> Result<AgentClient, MobileError> {
        self.check_agent()?;
        Ok(AgentClient::remote_ssh(
            self.servers.clone(),
            self.folder.clone(),
            self.computer_name.clone(),
        ))
    }

    fn port(&self) -> Result<LazyRemoteAgentSessionPort, MobileError> {
        self.check_agent()?;
        Ok(LazyRemoteAgentSessionPort::new(
            self.servers.clone(),
            self.folder.clone(),
            self.computer_name.clone(),
        ))
    }

    fn workspace(&self) -> Result<Arc<Workspace>, MobileError> {
        self.file_workspace(false)
    }

    pub(crate) fn file_workspace(&self, writable: bool) -> Result<Arc<Workspace>, MobileError> {
        if writable {
            self.current(Capability::Write)?;
        }
        self.current(Capability::Read)?;
        let opened = device::Opened {
            api: self.account.environment.api().to_owned(),
            account: self.account.user.clone(),
            device: self.device.clone(),
            folder: self.folder.clone(),
            name: self.name.clone(),
            computer_name: self.computer_name.clone(),
            writable,
        };
        device::workspace(self.servers.clone(), opened).map_err(|e| MobileError::Failed {
            reason: e.to_string(),
        })
    }
}

#[uniffi::export]
impl SharedFolder {
    pub fn open_chat(
        self: Arc<Self>,
        session_id: Option<String>,
        choice: crate::ServerAgentChoice,
        events: Arc<dyn ChatEvents>,
    ) -> Result<Arc<LiveChat>, MobileError> {
        let mut port = self.port()?;
        if choice.provider.trim().is_empty() {
            return Err(MobileError::Failed {
                reason: "Choose an Agent on this computer.".into(),
            });
        }
        if let Some(id) = &session_id {
            port.restore_saved_session(id.clone(), Some(choice.provider.clone()))
                .map_err(|e| MobileError::Failed { reason: e.message })?;
            if choice.model.is_some() {
                port = port.with_saved_model(choice.into());
            }
        } else {
            port = port.with_selection(choice.into());
        }
        chat::open_personal(
            self.account.user.clone(),
            self,
            Arc::new(port),
            session_id,
            events,
        )
    }

    pub async fn sessions(self: Arc<Self>) -> Result<PersonalHistoryPage, MobileError> {
        blocking(move || {
            let client = self.agent_client()?;
            let grant = po_client::application::chat::directory::DirectoryGrant::for_share(
                self.is_home, self.name.clone(),
            );
            let result = grant.subscribe(&client, Vec::new());
            self.current(Capability::Agent)?;
            let (snapshot, _) = result.map_err(|e| {
                use po_contracts::agent::contract::session_port::SessionPortErrorCode::*;
                match e.code {
                    Unauthorized | PermissionDenied => {
                        MobileError::DirectoryDenied { reason: e.message }
                    }
                    _ => MobileError::Failed { reason: e.message },
                }
            })?;
            Ok(project_page(&MachineTarget::personal_key(&self.device), snapshot))
        })
        .await
    }

    pub async fn list_files(self: Arc<Self>, path: String) -> Result<Vec<FileEntry>, MobileError> {
        blocking(move || {
            let rows = files::list_workspace(self.workspace()?.as_ref(), &path)?;
            self.current(Capability::Read)?;
            Ok(rows)
        })
        .await
    }

    pub async fn read_file(self: Arc<Self>, path: String) -> Result<FileContent, MobileError> {
        blocking(move || {
            let content = files::read_workspace(self.workspace()?.as_ref(), &path)?;
            self.current(Capability::Read)?;
            Ok(content)
        })
        .await
    }
}

fn project_page(
    cid: &str,
    snapshot: po_contracts::agent::contract::chat_directory::ProjectDirectory,
) -> PersonalHistoryPage {
    let mut page = directory_page(cid, &snapshot.sessions);
    let mut members = std::collections::HashMap::<String, Vec<String>>::new();
    for session in snapshot.sessions {
        if !session.archived
            && !session.history_only
            && let Some(id) = session.project_id
        {
            members.entry(id).or_default().push(session.id);
        }
    }
    page.projects = snapshot
        .projects
        .into_iter()
        .map(|p| PersonalChatProject {
            sessions: members.remove(&p.id).unwrap_or_default(),
            id: p.id,
            name: p.name,
        })
        .collect();
    page
}

fn directory_page(
    cid: &str,
    rows: &[po_contracts::agent::contract::session_port::SessionSummary],
) -> PersonalHistoryPage {
    let mut page = PersonalHistoryPage {
        projects: Vec::new(),
        rows: Vec::new(),
        history_only: Vec::new(),
        complete: true,
    };
    for chat in rows.iter().filter(|s| !s.archived) {
        let Some(row) = chat
            .provider_id
            .clone()
            .and_then(|agent| places::session_info(cid, chat, agent))
        else {
            page.complete = false;
            continue;
        };
        if chat.history_only {
            page.history_only.push(row);
        } else {
            page.rows.push(row);
        }
    }
    page
}

#[cfg(test)]
#[path = "../../../tests/regression/workbench/unit/po_mobile/personal.rs"]
mod unit_tests;
