//! File and folder transfers. The client owns both endpoints. Providers never
//! see the other endpoint's path, credentials or workspace handle.
use super::{Error, ResourceId, Result, Workspace, hosts, local};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

mod folder;

pub const MAX_BYTES: u64 = hosts::protocol::MAX_FILE_BYTES;

impl Workspace {
    pub fn can_move_out(&self) -> bool {
        let caps = self.capabilities();
        caps.read && caps.remove && caps.write && self.provider.supports_conditional_remove()
    }

    fn create_transfer_bytes(
        &self,
        path: &super::contracts::RelativePath,
        bytes: &[u8],
    ) -> Result<()> {
        self.admit(self.capabilities().create && self.capabilities().write)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(crate::localization::t("native.workspace.fileTooLarge").into());
        }
        self.mutated(self.provider.create_bytes(path, bytes))
    }

    pub fn transfer_file(self: &Arc<Self>, path: &Path) -> Result<File> {
        Self::entry_path(path)?;
        Ok(File(Endpoint::Workspace(
            self.clone(),
            self.resource_id(path)?,
        )))
    }
}

enum Endpoint {
    Workspace(Arc<Workspace>, ResourceId),
    Picked(PathBuf),
}

pub struct File(Endpoint);

/// A verified copy. Only a requested move can produce this single-use
/// continuation. Dropping it (e.g. the window closed) retains the source.
pub struct PendingRemoval {
    source: Arc<Workspace>,
    id: ResourceId,
    contents: Contents,
}

enum Contents {
    File(String),
    Folder(folder::Manifest),
}

impl PendingRemoval {
    pub fn finish(self) -> Result<()> {
        self.source.check_identity(&self.id)?;
        self.source.admit(self.source.can_move_out())?;
        match self.contents {
            Contents::File(revision) => self.source.mutated(
                self.source
                    .provider
                    .remove_if_revision(&self.id.path, &revision),
            ),
            Contents::Folder(manifest) => manifest.remove(&self.source, self.id.path.as_path()),
        }
    }
}

impl File {
    /// An explicit native open/save dialog selection, never a provider path.
    pub fn picked(path: PathBuf) -> Self {
        Self(Endpoint::Picked(path))
    }

    pub fn read(&self) -> Result<Arc<[u8]>> {
        match &self.0 {
            Endpoint::Workspace(ws, id) => {
                ws.check_identity(id)?;
                ws.admit(ws.capabilities().read)?;
                ws.finish(ws.provider.read_bytes_for_transfer(&id.path))
            }
            Endpoint::Picked(path) => {
                let (dir, leaf) = local::transfer::picked(path)?;
                local::transfer::read(&dir, leaf).map(Into::into)
            }
        }
    }

    pub fn copy_to(self, destination: Self) -> Result<()> {
        self.deliver(destination, false).map(|_| ())
    }

    /// Same-workspace moves belong to the native resource operation instead.
    pub fn begin_move(self, destination: Self) -> Result<PendingRemoval> {
        self.deliver(destination, true)?
            .ok_or_else(Error::unsupported)
    }

    fn deliver(self, destination: Self, moving: bool) -> Result<Option<PendingRemoval>> {
        if moving && !matches!(&self.0, Endpoint::Workspace(ws, _) if ws.can_move_out()) {
            return Err(Error::unsupported());
        }
        if let Endpoint::Workspace(ws, id) = &destination.0 {
            ws.check_identity(id)?;
            let caps = ws.capabilities();
            ws.admit(caps.create && caps.write)?;
            if let Endpoint::Workspace(_, src) = &self.0 {
                if src == id || (moving && src.storage == id.storage) {
                    return Err(Error::from("Use a different destination"));
                }
            }
        }
        let bytes = self.read()?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(crate::localization::t("native.workspace.fileTooLarge").into());
        }
        match destination.0 {
            Endpoint::Workspace(ws, id) => {
                ws.check_identity(&id)?;
                ws.create_transfer_bytes(&id.path, &bytes)?;
            }
            Endpoint::Picked(path) => {
                let (dir, leaf) = local::transfer::picked(&path)?;
                local::transfer::create(&dir, leaf, &bytes)?;
            }
        }
        if moving && let Endpoint::Workspace(source, id) = self.0 {
            return Ok(Some(PendingRemoval {
                source,
                id,
                contents: Contents::File(hosts::files::revision(&bytes)),
            }));
        }
        Ok(None)
    }
}
