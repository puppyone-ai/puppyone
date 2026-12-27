//! Plan a folder change once. An increase needs Cloud approval followed by
//! a fresh local authority check. Withdrawing a grant must work offline.
use super::parse_catalog;
use crate::{
    cloud_access::{
        account::{Broker, model::Binding},
        gateway::{AccessGateway, CloudGateway},
    },
    server_access::{
        access::Execution,
        local::{FolderUpdate, LocalCommand, LocalServerStatus, SharedFolder},
    },
};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Debug)]
pub struct FolderChange {
    update: FolderUpdate,
    root: PathBuf,
    personal: bool,
    approval: Option<Binding>,
}

fn increases(folder: &SharedFolder, writable: bool, execution: Execution) -> bool {
    (writable && !folder.writable)
        || (execution.terminal && !folder.execution.terminal)
        || (execution.git && !folder.execution.git)
        || (execution.agent && !folder.execution.agent)
}

impl FolderChange {
    /// A caller supplies the active session only if the deployment and
    /// account are allowed to grant new access. Restriction needs neither.
    pub fn prepare(
        status: &LocalServerStatus,
        folder: &SharedFolder,
        writable: bool,
        execution: Execution,
        authorized: Option<&Binding>,
    ) -> Option<Self> {
        let owner = status.active.clone()?;
        // A window may still show yesterday's grants. Classify against
        // the Server's current row and reject a reused folder identity.
        let folder = status.folders.iter().find(|current| {
            current.folder_id == folder.folder_id && current.root_path == folder.root_path
        })?;
        let execution = if writable {
            execution
        } else {
            Execution::default()
        };
        let widening = increases(folder, writable, execution);
        let personal = status.owner_paths()
            && writable
            && execution.agent
            && (!folder.writable || !folder.execution.agent);
        let change = Self {
            update: FolderUpdate {
                owner,
                folder_id: folder.folder_id.clone(),
                name: folder.name.clone(),
                writable,
                execution,
            },
            root: folder.root_path.clone(),
            personal,
            approval: if widening {
                Some(authorized?.clone())
            } else {
                None
            },
        };
        change.applies_to(status, authorized).then_some(change)
    }

    /// A stale Cloud acknowledgement never grants access to a replacement
    /// session, computer profile, moved folder or paused Server.
    pub fn applies_to(&self, status: &LocalServerStatus, authorized: Option<&Binding>) -> bool {
        let change = &self.update;
        if status.active.as_ref() != Some(&change.owner) {
            return false;
        }
        let Some(folder) = status
            .folders
            .iter()
            .find(|item| item.folder_id == change.folder_id && item.root_path == self.root)
        else {
            return false;
        };
        let Some(binding) = self.approval.as_ref() else {
            // Another restriction can arrive while the view is waiting for
            // the first reply. Do not restore a capability it just lost.
            return !increases(folder, change.writable, change.execution);
        };
        let api = binding.environment.api();
        let access = status.access();
        authorized == Some(binding)
            && change.owner.account_id == binding.user
            && !status.paused
            && status
                .deployment
                .as_deref()
                .is_none_or(|scope| scope == api.trim_end_matches('/'))
            && (!self.personal || status.owner_matches(api, &binding.user))
            && (!change.writable || access.write)
            && access.permits_execution(change.execution)
    }

    pub fn cloud_first(&self) -> bool {
        self.approval.is_some()
    }

    pub fn commands(&self) -> (LocalCommand, Option<LocalCommand>) {
        if self.personal {
            (LocalCommand::EnableOwnerPath(self.update.clone()), None)
        } else {
            (
                LocalCommand::SetAccess(self.update.clone()),
                Some(LocalCommand::SetExecution(self.update.clone())),
            )
        }
    }

    /// Always use a fresh folder revision. A stale write cannot override a
    /// simultaneous change from another computer.
    pub fn publish(&self, account: Option<(Arc<Broker>, Binding)>) -> Result<(), String> {
        let (broker, binding) =
            account.ok_or("Sign in before changing what this computer shares.")?;
        let change = &self.update;
        if binding.user != change.owner.account_id
            || self
                .approval
                .as_ref()
                .is_some_and(|expected| *expected != binding)
        {
            return Err("The sign-in changed.".into());
        }
        if self.personal && !po_transport::profile::eligible_owner_path(&self.root) {
            return Err("folder_unavailable".into());
        }
        let gateway = CloudGateway {
            broker,
            binding,
            cancel: Default::default(),
        };
        let catalog = gateway.catalog().map_err(|error| error.code)?;
        let revision = parse_catalog(&catalog)
            .map_err(|error| error.code)?
            .into_iter()
            .find(|d| {
                d.registration() == change.owner.device_id
                    && (!self.cloud_first()
                        || (d.state == "active" && d.inbound_paused != Some(true)))
            })
            .and_then(|d| {
                d.folders.into_iter().find(|folder| {
                    folder.id == change.folder_id
                        && (!self.cloud_first()
                            || (folder.state == "active" && folder.access().read))
                })
            })
            .map(|folder| folder.revision)
            .ok_or("This folder is no longer available from that computer.")?;
        gateway.patch_shared_folder(
            &change.owner.device_id,
            &change.folder_id,
            &change.name,
            change.writable,
            change.execution,
            revision,
        )
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/integration/po_client/application/computers/sharing.rs"]
mod integration_tests;
