//! A drop is admitted through the same document runtime as an ordinary open.
//! Captured pane lifetimes reject completions for removed/recreated targets.
use super::*;
use crate::file_bench::workbench::layout::{Direction, Placement};

pub(super) struct Target {
    pub pane: String,
    pub lifetime: u64,
    /// `None` shows the document in the pane itself.
    pub split: Option<(Direction, Placement)>,
}

/// Observe pane creation/removal at the end of each controller action. A resize
/// or focus change preserves lifetimes; reusing a removed pane ID does not.
pub struct StateMut<'a>(pub(super) &'a mut Host);
impl Deref for StateMut<'_> {
    type Target = Workbench;
    fn deref(&self) -> &Workbench {
        &self.0.state
    }
}
impl DerefMut for StateMut<'_> {
    fn deref_mut(&mut self) -> &mut Workbench {
        &mut self.0.state
    }
}
impl Drop for StateMut<'_> {
    fn drop(&mut self) {
        self.0.sync_panes();
    }
}
impl Host {
    pub(super) fn sync_panes(&mut self) {
        let panes = self.state.layout.root.panes();
        self.pane_lifetimes
            .retain(|id, _| panes.iter().any(|(pane, _)| *pane == id));
        for (id, _) in panes {
            if !self.pane_lifetimes.contains_key(id) {
                self.pane_serial += 1;
                self.pane_lifetimes.insert(id.into(), self.pane_serial);
            }
        }
    }
}
impl Runtime {
    /// Open `path` dropped on `pane`: beside it at `split`'s edge, or in it.
    pub fn open_dropped(
        &mut self,
        path: PathBuf,
        pane: &str,
        split: Option<(Direction, Placement)>,
        wake: &Wake,
    ) {
        if self.quitting || self.mutation_blocks(&path) {
            return;
        }
        let Some(owner) = self.active.clone() else {
            return;
        };
        let host = self.hosts.get_mut(&owner).unwrap();
        host.sync_panes();
        let Some(&lifetime) = host.pane_lifetimes.get(pane) else {
            return;
        };
        let Some(workspace) = &host.empty.workspace else {
            return;
        };
        let Ok(resource) = workspace.resource_id(&path) else {
            return;
        };
        if resource.path.is_root() {
            return;
        }
        let key = resource_key(&resource);
        let target = Target {
            pane: pane.into(),
            lifetime,
            split,
        };
        if host
            .slots
            .values()
            .any(|slot| slot.admitted && slot.key == key)
        {
            host.state.open_dropped(
                Input {
                    id: key,
                    label: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                },
                pane,
                split,
            );
            host.sync_panes();
            self.generation += 1;
            wake.notify();
            return;
        }
        self.begin(Intent::OpenFile(path), wake);
        if let Some(slot) = self
            .hosts
            .get_mut(&owner)
            .unwrap()
            .slots
            .values_mut()
            .find(|slot| slot.key == key)
        {
            slot.drop_target = Some(target);
        }
    }
}
