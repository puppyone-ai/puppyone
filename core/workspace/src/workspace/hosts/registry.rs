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
}
impl Registry {
    pub fn new(file: PathBuf, deployment: &str) -> Self {
        Self {
            file,
            deployment: deployment.to_owned(),
            serial: Mutex::new(()),
        }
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
    fn resolve(&self, folder: &str) -> Option<Grant> {
        let owner = self.owner.lock().unwrap().clone()?;
        let row = self.registry.resolve(&owner, folder)?;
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
mod integration_tests {
    use super::*;

    fn owner() -> Owner {
        Owner {
            account_id: "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f".into(),
            device_id: "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f".into(),
        }
    }

    #[test]
    fn restored_grants_are_limited_by_this_hosts_runtime_and_current_consent() {
        use super::super::access::FolderAccess;
        use std::sync::Arc;
        let temp = tempfile::tempdir().unwrap();
        let root = crate::platform::paths::canonical_user_path(temp.path())
            .unwrap()
            .join("code");
        std::fs::create_dir(&root).unwrap();
        let registry = Arc::new(Registry::new(temp.path().join("reg.json"), "deployment"));
        let owner = owner();
        let (folder, _) = registry
            .register(&owner, &root, "code", true, |id, _, _| Ok(id.to_owned()))
            .unwrap();
        registry
            .set_execution(
                &owner,
                &folder,
                Execution {
                    agent: true,
                    git: true,
                    terminal: true,
                },
            )
            .unwrap();
        let mut shared = Shared {
            owner: Arc::new(Mutex::new(Some(owner.clone()))),
            registry,
            supported: FolderAccess::personal(true, false),
        };
        assert_eq!(
            shared.resolve(&folder).unwrap().capabilities,
            [Capability::Read, Capability::Write]
        );
        shared.supported = FolderAccess::personal(true, true);
        assert_eq!(shared.resolve(&folder).unwrap().capabilities.len(), 5);
        shared
            .registry
            .set_access(&owner, &folder, "code", false)
            .unwrap();
        assert_eq!(
            shared.resolve(&folder).unwrap().capabilities,
            [Capability::Read]
        );
        shared.supported = FolderAccess::default();
        assert!(shared.resolve(&folder).is_none());
    }

    /// A folder is shared once under one ID, runs nothing until allowed,
    /// loses everything with editing, and is denied before the Cloud hears.
    #[test]
    fn a_shared_folder_keeps_its_id_and_its_consent_here() {
        let temp = tempfile::tempdir().unwrap();
        let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap().join("notes");
        std::fs::create_dir(&root).unwrap();
        let registry = Registry::new(
            temp.path().join("reg.json"),
            "https://api.puppyone.ai/api/v1",
        );
        let owner = owner();
        let mut asked = Vec::new();
        assert!(
            registry
                .register(&owner, &root, "notes", true, |id, _, _| {
                    asked.push(id.to_owned());
                    Err("lost".into())
                })
                .is_err()
        );
        let (folder, _) = registry
            .register(&owner, &root, "notes", true, |id, _, _| {
                asked.push(id.to_owned());
                Ok(id.to_owned())
            })
            .unwrap();
        assert_eq!(asked, [folder.clone(), folder.clone()]);
        assert!(registry.has_active(&owner));
        assert_eq!(
            registry.resolve(&owner, &folder).unwrap().capabilities(),
            [Capability::Read, Capability::Write]
        );
        let all = Execution {
            terminal: true,
            git: true,
            agent: true,
        };
        registry.set_execution(&owner, &folder, all).unwrap();
        assert_eq!(
            registry
                .resolve(&owner, &folder)
                .unwrap()
                .capabilities()
                .len(),
            5
        );
        registry
            .set_access(&owner, &folder, "notes", false)
            .unwrap();
        assert_eq!(
            registry.resolve(&owner, &folder).unwrap().capabilities(),
            [Capability::Read]
        );
        assert!(registry.set_execution(&owner, &folder, all).is_err());
        // Denied here even when the Cloud cannot be told.
        assert!(
            registry
                .remove(&owner, &folder, || Err("offline".into()))
                .is_err()
        );
        assert!(registry.resolve(&owner, &folder).is_none());
        assert!(
            !std::fs::read_to_string(temp.path().join("reg.json"))
                .unwrap()
                .is_empty()
        );
        let git = root.join(".git");
        std::fs::create_dir(&git).unwrap();
        assert!(
            registry
                .register(&owner, &git, "x", false, |id, _, _| Ok(id.into()))
                .is_err()
        );
    }

    /// The mapping is this owner's alone and names no local path to the
    /// Cloud. Widening a view-only folder back to editing gives editing
    /// only, its running permissions asked for again; a link is never a
    /// root, and a retry with other settings is refused. A lost removal
    /// reply is asked again, and a revoked device loses every folder here
    /// without a word to the Cloud.
    #[test]
    fn a_folder_is_this_owners_and_a_revoked_device_loses_it_here() {
        let temp = tempfile::tempdir().unwrap();
        let base = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
        let root = base.join("notes");
        std::fs::create_dir(&root).unwrap();
        let registry = Registry::new(base.join("reg.json"), "https://api.puppyone.ai/api/v1");
        let owner = owner();
        let other = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
        // A link is not a folder to share.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&root, base.join("link")).unwrap();
            assert!(
                registry
                    .register(&owner, &base.join("link"), "notes", false, |id, _, _| Ok(
                        id.into()
                    ))
                    .is_err()
            );
        }
        let mut told = Vec::new();
        assert!(
            registry
                .register(&owner, &root, "notes", false, |id, name, writable| {
                    told.push(format!("{id} {name} {writable}"));
                    Err("lost".into())
                })
                .is_err()
        );
        // Retried with other settings: refused.
        assert!(
            registry
                .register(&owner, &root, "notes", true, |id, _, _| Ok(id.into()))
                .is_err()
        );
        let (folder, _) = registry
            .register(&owner, &root, "notes", false, |id, _, _| Ok(id.into()))
            .unwrap();
        assert!(told.iter().all(|t| !t.contains(&*root.to_string_lossy())));
        for stranger in [
            Owner {
                account_id: other.into(),
                ..owner.clone()
            },
            Owner {
                device_id: other.into(),
                ..owner.clone()
            },
        ] {
            assert!(registry.resolve(&stranger, &folder).is_none());
        }
        let all = Execution {
            terminal: true,
            git: true,
            agent: false,
        };
        assert!(registry.set_execution(&owner, &folder, all).is_err());
        registry.set_access(&owner, &folder, "notes", true).unwrap();
        registry.set_execution(&owner, &folder, all).unwrap();
        assert_eq!(registry.list(&owner)[0].execution, all);
        registry
            .set_access(&owner, &folder, "notes", false)
            .unwrap();
        registry.set_access(&owner, &folder, "notes", true).unwrap();
        assert_eq!(
            registry.resolve(&owner, &folder).unwrap().capabilities(),
            [Capability::Read, Capability::Write]
        );
        // A lost removal reply: denied already, and asked again.
        let mut deletes = 0;
        assert!(
            registry
                .remove(&owner, &folder, || {
                    deletes += 1;
                    Err("lost".into())
                })
                .is_err()
        );
        assert!(registry.resolve(&owner, &folder).is_none());
        assert!(
            registry
                .remove(&owner, &folder, || {
                    deletes += 1;
                    Ok(())
                })
                .unwrap()
                .is_some()
        );
        assert_eq!(deletes, 2);
        // A revoked device loses every folder here, no request made.
        let again = base.join("again");
        std::fs::create_dir(&again).unwrap();
        let (kept, _) = registry
            .register(&owner, &again, "again", false, |id, _, _| Ok(id.into()))
            .unwrap();
        let elsewhere = Owner {
            device_id: other.into(),
            ..owner.clone()
        };
        assert!(registry.forget_device(&elsewhere).is_empty());
        assert_eq!(registry.forget_device(&owner), std::slice::from_ref(&again));
        assert!(registry.resolve(&owner, &kept).is_none());
        assert!(!registry.has_active(&owner));
    }
}
