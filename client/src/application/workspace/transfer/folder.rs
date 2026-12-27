//! Directory transfers build a bounded manifest before writing anything.
//! Stage next to the destination and publish with the provider's no-clobber
//! rename. Only a successfully published tree permits guarded source cleanup.
use super::{Contents, Endpoint, File, MAX_BYTES, PendingRemoval};
use crate::application::workspace::{
    Error, ErrorKind, ResourceId, Result, Workspace, contracts::RelativePath, local,
};
use po_transport::protocol;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct Manifest {
    // Relative to the selected folder. Parents sort before their children.
    // A file always has a receipt after successful publication.
    items: BTreeMap<PathBuf, Item>,
}

enum Item {
    Directory(bool),
    File(Option<String>),
}

impl Workspace {
    pub fn can_move_folder_out(&self) -> bool {
        self.can_move_out() && self.provider.supports_empty_remove()
    }

    fn transfer_listing(
        &self,
        path: &Path,
    ) -> Result<Vec<crate::application::workspace::contracts::Entry>> {
        self.admit(self.capabilities().read)?;
        let rows = self.finish(self.provider.list_for_transfer(&RelativePath::new(path)?))?;
        for row in &rows {
            if !crate::platform::fs::accepts_shared_component(&row.name)
                || row.path.as_path() != path.join(&row.name)
            {
                return Err(Error::new(
                    ErrorKind::InvalidData,
                    "Invalid transfer directory entry",
                ));
            }
        }
        Ok(rows)
    }
}

impl Manifest {
    fn plan(ws: &Workspace, root: &Path) -> Result<Self> {
        let mut plan = Self::default();
        let mut pending = vec![PathBuf::new()];
        while let Some(dir) = pending.pop() {
            for entry in ws.transfer_listing(&root.join(&dir))? {
                if plan.items.len() >= protocol::MAX_DIRECTORY_ENTRIES {
                    return Err(Error::new(ErrorKind::InvalidInput, "too_many_entries"));
                }
                let path = dir.join(&entry.name);
                let item = if entry.folder {
                    pending.push(path.clone());
                    Item::Directory(false)
                } else {
                    if entry.size.is_some_and(|size| size > MAX_BYTES) {
                        return Err(Error::new(ErrorKind::InvalidInput, "too_large"));
                    }
                    Item::File(None)
                };
                if plan.items.insert(path, item).is_some() {
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        "Duplicate transfer entry",
                    ));
                }
            }
        }
        Ok(plan)
    }

    pub(super) fn remove(self, ws: &Workspace, root: &Path) -> Result<()> {
        ws.admit(ws.can_move_folder_out())?;
        // A final rescan catches new, missing or retyped children before the
        // first mutation. Each subsequent mutation has its own precondition.
        let actual = Self::plan(ws, root)?;
        if actual.items.len() != self.items.len()
            || self.items.iter().any(|(path, item)| {
                actual
                    .items
                    .get(path)
                    .is_none_or(|now| std::mem::discriminant(now) != std::mem::discriminant(item))
            })
        {
            return Err(Error::from("Source tree changed"));
        }
        self.remove_confirmed(ws, root)
    }

    fn remove_confirmed(&self, ws: &Workspace, root: &Path) -> Result<()> {
        for (path, item) in self.items.iter().rev() {
            let path = Workspace::entry_path(&root.join(path))?;
            ws.admit(ws.can_move_folder_out())?;
            match item {
                Item::File(Some(revision)) => {
                    ws.mutated(ws.provider.remove_if_revision(&path, revision))?
                }
                Item::Directory(true) => ws.mutated(ws.provider.remove_empty_dir(&path))?,
                Item::Directory(false) | Item::File(None) => continue,
            }
        }
        ws.admit(ws.can_move_folder_out())?;
        ws.mutated(ws.provider.remove_empty_dir(&Workspace::entry_path(root)?))
    }
}

impl File {
    // Native pickers grant just the selected tree or destination child. Keep
    // the adapter private: no project activation, watches or metadata probes.
    fn folder_endpoint(self) -> Result<(Arc<Workspace>, ResourceId)> {
        match self.0 {
            Endpoint::Workspace(ws, id) => {
                ws.check_identity(&id)?;
                Ok((ws, id))
            }
            Endpoint::Picked(path) => {
                if !path.is_absolute() {
                    return Err(Error::unsupported());
                }
                let parent = path.parent().ok_or_else(Error::unsupported)?;
                let name = path.file_name().ok_or_else(Error::unsupported)?;
                let ws = Workspace::from_provider(local::open_transfer_parent(parent)?)?;
                let id = ws.resource_id(Path::new(name))?;
                Ok((ws, id))
            }
        }
    }

    pub fn transfer_folder(
        self,
        destination: File,
        moving: bool,
    ) -> Result<Option<PendingRemoval>> {
        if moving && matches!(self.0, Endpoint::Picked(_)) {
            return Err(Error::unsupported());
        }
        let (source, id) = self.folder_endpoint()?;
        let (dest, target) = destination.folder_endpoint()?;
        let root = id.path.as_path();
        let path = target.path.as_path();
        let parent = path.parent().ok_or_else(Error::unsupported)?;
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or_else(Error::unsupported)?;
        Workspace::entry_name(name)?;
        let caps = dest.capabilities();
        dest.admit(caps.create && caps.write && caps.rename)?;
        if moving {
            source.admit(source.can_move_folder_out())?;
        }
        if (id.storage == target.storage && (moving || path.starts_with(root)))
            || source
                .local_root()
                .zip(dest.local_root())
                .is_some_and(|(a, b)| b.join(path).starts_with(a.join(root)))
        {
            return Err(crate::localization::t("native.workspace.moveIntoSelf").into());
        }
        if dest.list(parent)?.iter().any(|child| child.path == path) {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                "Folder already exists",
            ));
        }
        let mut manifest = Manifest::plan(&source, root)?;
        let staging = format!("PuppyOne-partial-{}", uuid::Uuid::new_v4());
        let stage = dest.create_entry(parent, &staging, true, "")?;
        let transferred = (|| {
            for (relative, item) in &mut manifest.items {
                let next = stage.join(relative);
                match item {
                    Item::Directory(created) => {
                        dest.create_entry(
                            next.parent().unwrap(),
                            next.file_name()
                                .unwrap()
                                .to_str()
                                .ok_or_else(Error::unsupported)?,
                            true,
                            "",
                        )?;
                        *created = true;
                    }
                    Item::File(receipt) => {
                        // At most one file in memory, independent of total tree size.
                        let bytes = source.transfer_file(&root.join(relative))?.read()?;
                        dest.create_transfer_bytes(&Workspace::entry_path(&next)?, &bytes)?;
                        *receipt = Some(protocol::revision(&bytes));
                    }
                }
            }
            source.check_identity(&id)?;
            dest.rename_entry(&stage, name)?;
            Ok(())
        })();
        if let Err(error) = transferred {
            // Best-effort cleanup only of entries we created. Never recurse
            // through someone else's new files or retry an unconfirmed write.
            if dest.can_move_folder_out() {
                let _ = manifest.remove_confirmed(&dest, &stage);
            }
            return Err(error);
        }
        Ok(moving.then_some(PendingRemoval {
            source,
            id,
            contents: Contents::Folder(manifest),
        }))
    }
}
