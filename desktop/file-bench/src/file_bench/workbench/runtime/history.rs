//! Back / Forward for `workbench::runtime::Runtime`: each project's
//! [`History`](super::super::history::History) records what its active pane
//! shows ([`Runtime::track_history`]) and reopens an entry where it was left
//! ([`Runtime::go_history`]), its tab open, hibernated or closed.
use super::{Intent, Runtime, SlotId, persistence::recent_path_exists, resource_key};
use crate::file_bench::workbench::{history::Direction, view_state::SurfaceViewState};
use crate::wake::Wake;

impl Runtime {
    /// Record the document the active project's active pane shows, if it
    /// changed. The view states must be fresh (the editors sampled), so
    /// where the document shown until now was left is right.
    pub fn track_history(&mut self) {
        if self.file_window {
            return;
        }
        let navigation = self.navigation;
        let Some(host) = self.active.as_ref().and_then(|key| self.hosts.get_mut(key)) else {
            return;
        };
        let Some(key) = host.state.layout.active_editor() else {
            return;
        };
        // An open document's path follows a rename; a hibernated one's is
        // kept beside it.
        let path = host
            .slots
            .values()
            .find(|s| s.admitted && s.key == key)
            .map(|s| {
                s.files
                    .opened()
                    .map_or(s.path.clone(), |(_, p)| p.to_path_buf())
            })
            .or_else(|| host.hibernated.get(key).map(|h| h.path.clone()));
        let Some(path) = path else {
            return;
        };
        let pane = host.state.layout.active.clone();
        let workspace = host.empty.workspace.clone();
        let view_states = &host.view_states;
        host.history.observe(&path, &pane, navigation, |left| {
            let id = workspace.as_ref()?.resource_id(left).ok()?;
            view_states.get(&resource_key(&id)).cloned()
        });
    }

    /// Whether the active project has a document to go back or forward to.
    pub fn can_go_history(&self, direction: Direction) -> bool {
        !self.file_window
            && self
                .active
                .as_ref()
                .and_then(|key| self.hosts.get(key))
                .is_some_and(|host| host.history.can_go(direction))
    }

    /// Go back or forward: the entry's document opens in its pane, if that
    /// pane is still there, where it was left, whether its tab is open,
    /// hibernated or was closed. Deleted documents are skipped. Returns
    /// whether a document was asked for.
    pub fn go_history(&mut self, direction: Direction, wake: &Wake) -> bool {
        if self.quitting || self.file_window {
            return false;
        }
        let Some(host) = self.active.as_ref().and_then(|key| self.hosts.get_mut(key)) else {
            return false;
        };
        let Some(workspace) = host.empty.workspace.clone() else {
            return false;
        };
        let key_of = |path: &std::path::Path| {
            workspace
                .resource_id(path)
                .ok()
                .filter(|id| !id.path.is_root())
                .map(|id| resource_key(&id))
        };
        let left = host
            .history
            .current()
            .and_then(|entry| key_of(&entry.path))
            .and_then(|key| host.view_states.get(&key).cloned());
        let rows = &host.rows;
        let Some(entry) = host.history.go(direction, left, |path| {
            recent_path_exists(path, rows, Some(&workspace))
        }) else {
            return false;
        };
        let Some(key) = key_of(&entry.path) else {
            return false;
        };
        // A tab that is not live opens with its stored view state.
        if let Some(view) = &entry.view {
            host.view_states.insert(key.clone(), view.clone());
        }
        let pane_shown = host
            .state
            .layout
            .root
            .panes()
            .iter()
            .any(|(pane, _)| *pane == entry.pane);
        if pane_shown {
            self.focus(&entry.pane);
        }
        let live = self.slot_for_key(&key);
        // A link still being probed no longer opens.
        self.reference_serial += 1;
        self.begin(Intent::OpenFile(entry.path.clone()), wake);
        if let (Some(slot), Some(view)) = (live, entry.view) {
            self.live_view_restores.push((slot, view));
        }
        let navigation = self.navigation;
        if let Some(host) = self.active.as_ref().and_then(|key| self.hosts.get_mut(key)) {
            host.history.arrive(navigation);
        }
        self.generation += 1;
        true
    }

    /// Where Back / Forward left documents whose views are live: their
    /// editors restore it.
    pub fn take_live_view_restores(&mut self) -> Vec<(SlotId, SurfaceViewState)> {
        std::mem::take(&mut self.live_view_restores)
    }
}
