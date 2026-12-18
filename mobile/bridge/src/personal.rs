//! A catalog read never opens a tunnel. Only an explicit folder action uses the
//! owner's Host, with the same device/folder binding and grants as desktop.
use std::sync::{Arc, Weak};

use po_client::features::session_ports::remote_host::LazyRemoteAgentSessionPort;
use po_contracts::agent::contract::session_port::AgentSessionPort;
use po_workspace::cloud::auth::model::Binding;
use po_workspace::workspace::Workspace;
use po_workspace::workspace::hosts::{
    device,
    remote::{Device, Hosts},
};

use crate::{
    ChatEvents, FileContent, FileEntry, LiveChat, MobileError, SessionInfo, Shared, blocking, chat,
    files, places,
};

#[derive(uniffi::Record)]
pub struct PersonalComputerInfo {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub folders: Vec<SharedFolderInfo>,
}

#[derive(uniffi::Record)]
pub struct SharedFolderInfo {
    pub id: String,
    pub label: String,
    pub agent: bool,
    pub handle: Arc<SharedFolder>,
}

#[derive(uniffi::Object)]
pub struct SharedFolder {
    owner: Weak<Shared>,
    account: Binding,
    hosts: Arc<Hosts>,
    device: String,
    folder: String,
    name: String,
    host: String,
    agent: bool,
}

fn unavailable() -> MobileError {
    MobileError::Failed {
        reason: "This shared folder is not available. Refresh your computers.".into(),
    }
}

pub(crate) async fn catalog(shared: Arc<Shared>) -> Result<Vec<PersonalComputerInfo>, MobileError> {
    let account = shared.broker.signed_in_binding().ok_or_else(unavailable)?;
    let hosts = shared
        .agents
        .current_access()
        .ok_or_else(unavailable)?
        .hosts;
    // UniFFI's executor need not have a Tokio runtime.
    let pool = hosts.clone();
    let devices = crate::runtime::get()
        .spawn(async move { pool.catalog().await })
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?;
    if shared.broker.signed_in_binding().as_ref() != Some(&account) {
        return Err(unavailable());
    }
    Ok(devices
        .iter()
        .filter_map(|device| computer(&shared, &account, &hosts, device))
        .collect())
}

fn computer(
    shared: &Arc<Shared>,
    account: &Binding,
    hosts: &Arc<Hosts>,
    device: &Device,
) -> Option<PersonalComputerInfo> {
    if device.managed_by.is_some() {
        return None;
    }
    let mut ids = std::collections::HashSet::new();
    let mut folders = Vec::new();
    for f in device.shared_paths() {
        if !ids.insert(&f.id) {
            return None;
        }
        folders.push(SharedFolderInfo {
            id: f.id.clone(),
            label: device.path_label(f),
            agent: f.agent(),
            handle: Arc::new(SharedFolder {
                owner: Arc::downgrade(shared),
                account: account.clone(),
                hosts: hosts.clone(),
                device: device.id.clone(),
                folder: f.id.clone(),
                name: f.name.clone(),
                host: device.name.clone(),
                agent: f.agent(),
            }),
        });
    }
    (!folders.is_empty()).then(|| PersonalComputerInfo {
        id: format!("device:{}", device.id),
        name: device.name.clone(),
        online: device.online,
        folders,
    })
}

impl SharedFolder {
    fn current(&self) -> Result<Arc<Shared>, MobileError> {
        self.owner
            .upgrade()
            .filter(|s| s.broker.signed_in_binding().as_ref() == Some(&self.account))
            .ok_or_else(unavailable)
    }

    fn port(&self) -> Result<Arc<LazyRemoteAgentSessionPort>, MobileError> {
        self.current()?;
        if !self.agent {
            return Err(unavailable());
        }
        self.hosts
            .bind_folder(&self.device, &self.folder)
            .map_err(|_| unavailable())?;
        Ok(Arc::new(LazyRemoteAgentSessionPort::new(
            self.hosts.clone(),
            self.folder.clone(),
            self.host.clone(),
        )))
    }

    fn workspace(&self) -> Result<Arc<Workspace>, MobileError> {
        self.current()?;
        let opened = device::Opened {
            api: self.account.environment.api().to_owned(),
            account: self.account.user.clone(),
            device: self.device.clone(),
            folder: self.folder.clone(),
            name: self.name.clone(),
            host: self.host.clone(),
            writable: false,
        };
        device::open(self.hosts.clone(), opened)
            .map(|(ws, _)| ws)
            .map_err(|e| MobileError::Failed {
                reason: e.to_string(),
            })
    }
}

#[uniffi::export]
impl SharedFolder {
    pub fn open_chat(
        &self,
        session_id: Option<String>,
        events: Arc<dyn ChatEvents>,
    ) -> Result<Arc<LiveChat>, MobileError> {
        let port = self.port()?;
        if let Some(id) = &session_id {
            port.restore_saved_session(id.clone(), None)
                .map_err(|e| MobileError::Failed { reason: e.message })?;
        }
        chat::open_personal(
            &self.current()?,
            self.account.clone(),
            port,
            session_id,
            events,
        )
    }

    pub async fn sessions(self: Arc<Self>) -> Result<Vec<SessionInfo>, MobileError> {
        blocking(move || {
            let rows = self
                .port()?
                .list_sessions(100)
                .map_err(|e| MobileError::Failed { reason: e.message })?;
            self.current()?;
            let cid = format!("device:{}", self.device);
            Ok(rows
                .iter()
                .filter(|s| !s.archived)
                .filter_map(|s| places::session_info(&cid, s, s.provider_id.clone()?))
                .collect())
        })
        .await
    }

    pub async fn list_files(self: Arc<Self>, path: String) -> Result<Vec<FileEntry>, MobileError> {
        blocking(move || {
            let rows = files::list_workspace(self.workspace()?.as_ref(), &path)?;
            self.current()?;
            Ok(rows)
        })
        .await
    }

    pub async fn read_file(self: Arc<Self>, path: String) -> Result<FileContent, MobileError> {
        blocking(move || {
            let content = files::read_workspace(self.workspace()?.as_ref(), &path)?;
            self.current()?;
            Ok(content)
        })
        .await
    }
}
