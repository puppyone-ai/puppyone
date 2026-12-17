//! Which folders this computer shares, and where they are
//! (`host-folder-registry.mjs`): folder ID → local root, kept only here; the
//! Cloud never receives a path. What may run in a folder is decided here
//! too: off by default, per folder, only for a folder that may be edited.
//! A removal is denied locally before the Cloud is asked.
use super::{
    files::{Folders, Grant},
    identity::{Owner, save_private},
    protocol::Capability,
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

/// What may run in a folder for the owner's other computers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Execution {
    #[serde(default)]
    pub terminal: bool,
    #[serde(default)]
    pub git: bool,
    #[serde(default)]
    pub agent: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub deployment: String,
    pub account_id: String,
    pub device_id: String,
    pub folder_id: String,
    pub root_path: PathBuf,
    pub name: String,
    pub writable: bool,
    /// "pending" until the Cloud confirmed it, then "active"; "removed".
    pub state: String,
    #[serde(default)]
    pub execution: Execution,
    /// A target-signed personal home, never derived from the folder name.
    #[serde(default)]
    pub personal_home: bool,
}
impl Row {
    /// `capabilitiesOf`: what this computer itself grants for the folder.
    pub fn capabilities(&self) -> Vec<Capability> {
        super::access::FolderAccess {
            read: true,
            write: self.writable,
            execution: self.execution,
        }
        .capabilities()
    }
}

pub struct Registry {
    file: PathBuf,
    deployment: String,
    serial: Mutex<()>,
    personal_home: Option<PathBuf>,
}
/// Preflight before publishing an upgrade, checked again under the registry
/// lock. Removed directories, redirects, home and volume roots are ineligible.
pub fn eligible_owner_path(root: &Path) -> bool {
    root.is_absolute()
        && root.parent().is_some()
        && !super::agent_session::is_home_directory(root)
        && std::fs::symlink_metadata(root)
            .is_ok_and(|m| m.is_dir() && !crate::platform::fs::is_redirect(&m))
        && crate::platform::paths::canonical_user_path(root).is_ok_and(|p| p == root)
}

impl Registry {
    pub fn new(file: PathBuf, deployment: &str) -> Self {
        Self {
            file,
            deployment: deployment.to_owned(),
            serial: Mutex::new(()),
            personal_home: None,
        }
    }
    /// Set once by a native personal Host, never by the visiting computer.
    pub(super) fn with_home(mut self, root: &Path) -> Self {
        if root.is_absolute()
            && root.parent().is_some()
            && std::fs::symlink_metadata(root)
                .is_ok_and(|m| m.is_dir() && !crate::platform::fs::is_redirect(&m))
        {
            self.personal_home = crate::platform::paths::canonical_user_path(root)
                .ok()
                .filter(|path| path.parent().is_some());
        }
        self
    }

    /// Called after verifying the local sign-in. Pending IDs survive a lost
    /// reply. An explicit grant or tombstone always wins over first use.
    pub(super) fn register_home(
        &self,
        owner: &Owner,
        initial: bool,
        confirm: impl FnOnce(&str) -> Result<bool, String>,
    ) -> Result<Option<(String, PathBuf)>, String> {
        let _serial = self.serial.lock().unwrap();
        let root = self.personal_home.as_ref().ok_or("folder_unavailable")?;
        if !std::fs::symlink_metadata(root)
            .is_ok_and(|m| m.is_dir() && !crate::platform::fs::is_redirect(&m))
            || !crate::platform::paths::canonical_user_path(root).is_ok_and(|p| p == *root)
        {
            return Err("root_changed".into());
        }
        let mut rows = self.load()?;
        let mine = |r: &&Row| self.mine(r, owner);
        if let Some(row) = rows
            .iter()
            .filter(mine)
            .find(|r| r.personal_home && r.state == "active")
        {
            // Reconnect the existing grant only, preserving any narrower access.
            return Ok((row.root_path == *root).then(|| (row.folder_id.clone(), root.clone())));
        }
        if initial
            && rows
                .iter()
                .filter(mine)
                .any(|r| !r.personal_home || r.state != "pending")
        {
            return Ok(None);
        }
        let index = match rows.iter().position(|r| {
            self.mine(r, owner) && r.personal_home && r.state == "pending" && r.root_path == *root
        }) {
            Some(index) => index,
            None => {
                if rows.len() >= 1024 {
                    return Err("Invalid host folder registry.".into());
                }
                rows.push(Row {
                    deployment: self.deployment.clone(),
                    account_id: owner.account_id.clone(),
                    device_id: owner.device_id.clone(),
                    folder_id: uuid::Uuid::new_v4().to_string(),
                    root_path: root.clone(),
                    name: "Home".into(),
                    writable: true,
                    state: "pending".into(),
                    execution: Execution {
                        agent: true,
                        ..Default::default()
                    },
                    personal_home: true,
                });
                self.save(&rows)?;
                rows.len() - 1
            }
        };
        let folder = rows[index].folder_id.clone();
        let accepted = confirm(&folder)?;
        rows[index].state = if accepted { "active" } else { "removed" }.into();
        self.save(&rows)?;
        Ok(accepted.then(|| (folder, root.clone())))
    }

    fn load(&self) -> Result<Vec<Row>, String> {
        match std::fs::read(&self.file) {
            Ok(bytes) => {
                let rows: Vec<Row> =
                    serde_json::from_slice(&bytes).map_err(|_| "Invalid host folder registry.")?;
                if rows.len() > 1024 {
                    return Err("Invalid host folder registry.".into());
                }
                Ok(rows)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        }
    }
    fn save(&self, rows: &[Row]) -> Result<(), String> {
        save_private(
            &self.file,
            &serde_json::to_vec(rows).map_err(|e| e.to_string())?,
        )
    }
    fn mine(&self, row: &Row, owner: &Owner) -> bool {
        row.deployment == self.deployment
            && row.account_id == owner.account_id
            && row.device_id == owner.device_id
    }
    pub fn has_active(&self, owner: &Owner) -> bool {
        self.load().is_ok_and(|rows| {
            rows.iter()
                .any(|r| self.mine(r, owner) && r.state == "active")
        })
    }
    /// Only the native Host can designate its own canonical personal Home.
    pub(super) fn verified_home(&self, row: &Row) -> bool {
        row.personal_home && self.personal_home.as_ref() == Some(&row.root_path)
    }

    /// The owner's active folders here, for its own status.
    pub fn list(&self, owner: &Owner) -> Vec<Row> {
        self.load()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| self.mine(r, owner) && r.state == "active")
            .collect()
    }
    pub fn resolve(&self, owner: &Owner, folder: &str) -> Option<Row> {
        self.load()
            .ok()?
            .into_iter()
            .find(|r| self.mine(r, owner) && r.folder_id == folder && r.state == "active")
    }
    /// Shares `root` as `name`; `confirm(folder_id, name, writable)` is the
    /// Cloud's `POST /hosts/devices/{device}/folders`. The ID is kept before
    /// asking, so a lost reply registers the same folder again.
    pub fn register(
        &self,
        owner: &Owner,
        root: &Path,
        name: &str,
        writable: bool,
        confirm: impl FnOnce(&str, &str, bool) -> Result<String, String>,
    ) -> Result<(String, PathBuf), String> {
        let _serial = self.serial.lock().unwrap();
        let name = name.trim();
        if name.is_empty() {
            return Err("Invalid host folder.".into());
        }
        let meta = std::fs::symlink_metadata(root).map_err(|e| e.to_string())?;
        if !meta.is_dir() || crate::platform::fs::is_redirect(&meta) {
            return Err("Select a real directory.".into());
        }
        let root = crate::platform::paths::canonical_user_path(root).map_err(|e| e.to_string())?;
        if root
            .components()
            .any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))
        {
            return Err("Git metadata cannot be shared as a folder.".into());
        }
        let mut rows = self.load()?;
        let index = match rows
            .iter()
            .position(|r| self.mine(r, owner) && r.root_path == root && r.state != "removed")
        {
            Some(index) => {
                if rows[index].name != name || rows[index].writable != writable {
                    return Err("This folder is already registered with different settings.".into());
                }
                index
            }
            None => {
                rows.push(Row {
                    deployment: self.deployment.clone(),
                    account_id: owner.account_id.clone(),
                    device_id: owner.device_id.clone(),
                    folder_id: uuid::Uuid::new_v4().to_string(),
                    root_path: root.clone(),
                    name: name.to_owned(),
                    writable,
                    state: "pending".into(),
                    execution: Execution::default(),
                    personal_home: false,
                });
                self.save(&rows)?;
                rows.len() - 1
            }
        };
        let folder = rows[index].folder_id.clone();
        if rows[index].state == "active" {
            return Ok((folder, root));
        }
        if confirm(&folder, name, writable)? != folder {
            return Err("Folder registration returned a different identity.".into());
        }
        rows[index].state = "active".into();
        self.save(&rows)?;
        Ok((folder, root))
    }
    /// Keeps a folder the Cloud already registered as `folder_id` (a cloud
    /// computer's workspace, shared when it enrolled), active, with what may
    /// run there.
    pub fn adopt(
        &self,
        owner: &Owner,
        root: &Path,
        folder_id: &str,
        name: &str,
        execution: Execution,
    ) -> Result<PathBuf, String> {
        let _serial = self.serial.lock().unwrap();
        let name = name.trim();
        if name.is_empty() || uuid::Uuid::parse_str(folder_id).is_err() {
            return Err("Invalid host folder.".into());
        }
        let meta = std::fs::symlink_metadata(root).map_err(|e| e.to_string())?;
        if !meta.is_dir() || crate::platform::fs::is_redirect(&meta) {
            return Err("Select a real directory.".into());
        }
        let root = crate::platform::paths::canonical_user_path(root).map_err(|e| e.to_string())?;
        let mut rows = self.load()?;
        rows.retain(|r| {
            !(self.mine(r, owner) && (r.folder_id == folder_id || r.root_path == root))
        });
        rows.push(Row {
            deployment: self.deployment.clone(),
            account_id: owner.account_id.clone(),
            device_id: owner.device_id.clone(),
            folder_id: folder_id.to_lowercase(),
            root_path: root.clone(),
            name: name.to_owned(),
            writable: true,
            state: "active".into(),
            execution,
            personal_home: false,
        });
        self.save(&rows)?;
        Ok(root)
    }
    /// Local enforcement follows the narrower access; view-only also ends
    /// every permission to run things.
    pub fn set_access(
        &self,
        owner: &Owner,
        folder: &str,
        name: &str,
        writable: bool,
    ) -> Result<bool, String> {
        let _serial = self.serial.lock().unwrap();
        let mut rows = self.load()?;
        let Some(row) = rows
            .iter_mut()
            .find(|r| self.mine(r, owner) && r.folder_id == folder && r.state == "active")
        else {
            return Ok(false);
        };
        if name.trim().is_empty() {
            return Err("Invalid folder update.".into());
        }
        row.name = name.trim().to_owned();
        row.writable = writable;
        if !writable {
            row.execution = Execution::default();
        }
        self.save(&rows)?;
        Ok(true)
    }
    /// Publish an owner upgrade atomically, after the Cloud accepted the
    /// same folder revision. Do not create a share or restore a removed one.
    pub(super) fn enable_owner_path(&self, owner: &Owner, folder: &str) -> Result<(), String> {
        let _serial = self.serial.lock().unwrap();
        let mut rows = self.load()?;
        let row = rows
            .iter_mut()
            .find(|row| self.mine(row, owner) && row.folder_id == folder && row.state == "active")
            .ok_or("folder_unavailable")?;
        if !eligible_owner_path(&row.root_path) {
            return Err("root_changed".into());
        }
        row.writable = true;
        row.execution.agent = true;
        self.save(&rows)
    }

    pub fn set_execution(
        &self,
        owner: &Owner,
        folder: &str,
        execution: Execution,
    ) -> Result<Option<Vec<Capability>>, String> {
        let _serial = self.serial.lock().unwrap();
        let mut rows = self.load()?;
        let Some(row) = rows
            .iter_mut()
            .find(|r| self.mine(r, owner) && r.folder_id == folder && r.state == "active")
        else {
            return Ok(None);
        };
        if (execution.terminal || execution.git || execution.agent) && !row.writable {
            return Err("Allow editing before running anything in this folder.".into());
        }
        row.execution = execution;
        let capabilities = row.capabilities();
        self.save(&rows)?;
        Ok(Some(capabilities))
    }
    /// A revoked device's folders are denied here; nothing is left to tell.
    pub fn forget_device(&self, owner: &Owner) -> Vec<PathBuf> {
        let _serial = self.serial.lock().unwrap();
        let Ok(mut rows) = self.load() else {
            return Vec::new();
        };
        let mut roots = Vec::new();
        for row in rows.iter_mut() {
            if self.mine(row, owner) && row.state != "removed" {
                row.state = "removed".into();
                roots.push(row.root_path.clone());
            }
        }
        if !roots.is_empty() {
            let _ = self.save(&rows);
        }
        roots
    }
    /// Stops sharing `folder`: denied here first, then `revoke` asks the
    /// Cloud (`DELETE`), which a lost reply may repeat.
    pub fn remove(
        &self,
        owner: &Owner,
        folder: &str,
        revoke: impl FnOnce() -> Result<(), String>,
    ) -> Result<Option<PathBuf>, String> {
        let root = {
            let _serial = self.serial.lock().unwrap();
            let mut rows = self.load()?;
            let Some(row) = rows
                .iter_mut()
                .find(|r| self.mine(r, owner) && r.folder_id == folder)
            else {
                return Ok(None);
            };
            let root = row.root_path.clone();
            if row.state != "removed" {
                row.state = "removed".into();
                self.save(&rows)?;
            }
            root
        };
        revoke()?;
        Ok(Some(root))
    }
}
/// The folders an active owner shares, as the file service and SSH server
/// admit them.
pub struct Shared {
    pub supported: super::access::FolderAccess,
    pub registry: std::sync::Arc<Registry>,
    pub owner: std::sync::Arc<Mutex<Option<Owner>>>,
}
impl Folders for Shared {
    fn is_personal_home(&self, folder: &str, root: &Path) -> bool {
        self.owner.lock().unwrap().as_ref().is_some_and(|owner| {
            self.registry
                .resolve(owner, folder)
                .is_some_and(|row| row.root_path == root && self.registry.verified_home(&row))
        })
    }
    fn resolve(&self, folder: &str) -> Option<Grant> {
        let owner = self.owner.lock().unwrap().clone()?;
        let row = self.registry.resolve(&owner, folder)?;
        if row.personal_home && self.registry.personal_home.as_ref() != Some(&row.root_path) {
            return None;
        }
        let mut capabilities = row.capabilities();
        capabilities.retain(|cap| self.supported.allows(*cap));
        if !capabilities.contains(&Capability::Read) {
            return None;
        }
        Some(Grant {
            capabilities,
            root: row.root_path,
            active: true,
        })
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/integration/po_workspace/hosts/registry.rs"]
mod integration_tests;
