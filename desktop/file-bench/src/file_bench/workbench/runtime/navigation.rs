//! Intent dispatch, tab/pane focus & close lifecycle, client message routing,
//! and quit-barrier handling for `workbench::runtime::Runtime`.
use super::{ClientMessage, Documents, HostMessage, Intent, Runtime, Slot, SlotId, resource_key};
use crate::wake::Wake;
use std::{
    ops::DerefMut,
    path::{Path, PathBuf},
};

impl Runtime {
    pub fn begin(&mut self, mut intent: Intent, wake: &Wake) {
        if self.quitting {
            return;
        }
        if let Some(bound) = &self.bound_file {
            let allowed = match &intent {
                Intent::OpenFolder(root) => bound.parent() == Some(root.as_path()),
                Intent::OpenSingleFile(path) => path == bound,
                _ => true,
            };
            if !allowed {
                self.error = Some("This window is bound to a single file".into());
                wake.notify();
                return;
            }
            if matches!(intent, Intent::OpenFolder(_)) {
                intent = Intent::OpenSingleFile(bound.clone());
            }
        }
        if let Intent::OpenSingleFile(path) = &intent {
            self.bound_file = Some(path.clone());
            self.file_window = true;
        }
        match intent {
            Intent::OpenFolder(_) | Intent::OpenSingleFile(_) => {
                let path = match &intent {
                    Intent::OpenFolder(path) => path.clone(),
                    Intent::OpenSingleFile(path) => match path.parent() {
                        Some(root) => root.to_path_buf(),
                        None => return,
                    },
                    _ => unreachable!(),
                };
                self.navigation += 1;
                // Reuse only an already-admitted local root. No I/O on a hit.
                if matches!(intent, Intent::OpenFolder(_))
                    && let Some(key) = self
                        .hosts
                        .iter()
                        .find(|(_, h)| {
                            h.empty
                                .workspace
                                .as_ref()
                                .is_some_and(|ws| ws.local_root() == Some(path.as_path()))
                        })
                        .map(|(key, _)| key.clone())
                {
                    self.revoke_preparing();
                    self.activate_workspace(key);
                    wake.notify();
                    return;
                }
                self.revoke_preparing();
                let mut preparing = Documents::default();
                preparing.file_window = self.file_window;
                self.preparing_root = Some(path.clone());
                preparing.begin(intent, wake);
                self.preparing = Some(preparing);
            }
            Intent::OpenFile(path) => {
                if self.mutation_blocks(&path) {
                    self.error = Some("This resource has a pending file operation".into());
                    return;
                }
                let Some(ws) = self.workspace.clone() else {
                    self.scratch.begin(Intent::OpenFile(path), wake);
                    return;
                };
                if self.active.is_none() {
                    self.scratch.begin(Intent::OpenFile(path), wake);
                    return;
                }
                if self.lease_lost() || self.recovering.is_some() {
                    self.reopen_file = Some(path);
                    wake.notify();
                    return;
                }
                let key = match ws.resource_id(&path) {
                    Ok(id) if !id.path.is_root() => resource_key(&id),
                    _ => return,
                };
                self.navigation += 1;
                if let Some(id) = self.slot_for_key(&key) {
                    self.activate(&key);
                    // Opening a file whose read failed reads it again.
                    self.retry_read(id, wake);
                    wake.notify();
                    return;
                }
                let host = self.hosts.get_mut(self.active.as_ref().unwrap()).unwrap();
                let hibernated = host.hibernated.remove(&key);
                // A file still loading (a restored tab, a drop) is the one
                // asked for: it opens here, and its failure says why.
                if let Some(slot) = host.slots.values_mut().find(|s| s.key == key) {
                    slot.opening = self.navigation;
                    slot.restored = false;
                    slot.rehydrating = None;
                    slot.drop_target = None;
                    return;
                }
                self.serial += 1;
                let mut files =
                    Documents::in_workspace_with_journal(ws, self.draft_journal.clone());
                files.task_scope = self.scratch.task_scope.clone();
                files.file_window = self.file_window;
                if let Some(hibernated) = hibernated {
                    files.inherit_document_models(hibernated.models);
                }
                files.begin(Intent::OpenFile(path.clone()), wake);
                host.slots.insert(
                    self.serial,
                    Slot {
                        key,
                        path,
                        files,
                        admitted: false,
                        failed: false,
                        opening: self.navigation,
                        closing: false,
                        reported_error: None,
                        restored: false,
                        rehydrating: None,
                        drop_target: None,
                    },
                );
                self.generation += 1;
            }
            Intent::CloseFile => {
                let id = self.active_slot();
                if id == 0
                    && let Some(key) = self
                        .state()
                        .and_then(|s| s.layout.active_editor())
                        .map(str::to_owned)
                    && self.is_hibernated_or_loading(&key)
                {
                    self.close_editor_key(&key, wake);
                    return;
                }
                self.close_slot(id, wake);
            }
            Intent::Quit => {
                if !self.operations_idle() {
                    self.error = Some(
                        "Finish or reconcile the pending file operation before closing".into(),
                    );
                    return;
                }
                self.revoke_preparing();
                self.quitting = true;
                self.allow_quit = false;
                for id in self.retained_slots() {
                    if let Some(files) = self.slot_mut(id) {
                        files.begin(Intent::Quit, wake);
                    }
                }
            }
            other => self.deref_mut().begin(other, wake),
        }
        self.generation += 1;
        wake.notify();
    }
    pub fn activate(&mut self, key: &str) {
        if self.quitting {
            return;
        }
        self.navigation += 1;
        if let Some(mut state) = self.state_mut() {
            state.activate(key);
        }
        if let Some(host) = self.active.as_ref().and_then(|id| self.hosts.get_mut(id)) {
            let path = host
                .slots
                .values()
                .find(|s| s.key == key)
                .map(|s| s.path.clone())
                .or_else(|| host.hibernated.get(key).map(|h| h.path.clone()));
            if let Some(path) = path {
                host.record_recent(path);
            }
        }
        self.generation += 1;
    }
    pub fn activate_with_wake(&mut self, key: &str, wake: &Wake) {
        self.activate(key);
        self.rehydrate_visible_hibernated(wake);
        wake.notify();
    }
    pub fn focus(&mut self, pane: &str) {
        if self.quitting {
            return;
        }
        self.navigation += 1;
        if let Some(mut state) = self.state_mut() {
            state.focus(pane);
        }
        self.generation += 1;
    }
    /// Closing a pane is a navigation: a document still loading into it
    /// stays open as a tab but no longer takes a pane when its read lands.
    pub fn close_pane(&mut self, pane: &str) {
        if self.quitting {
            return;
        }
        self.navigation += 1;
        if let Some(mut state) = self.state_mut() {
            state.close_pane(pane);
        }
        self.generation += 1;
    }
    pub fn close_editor_key(&mut self, key: &str, wake: &Wake) {
        if self.quitting {
            return;
        }
        if let Some(id) = self.slot_for_key(key) {
            self.close_slot(id, wake);
            return;
        }
        if let Some(active_ws) = self.active.clone()
            && let Some(host) = self.hosts.get_mut(&active_ws)
        {
            if let Some((_, slot)) = host.slots.iter().find(|(_, s)| s.key == key)
                && slot.files.busy()
            {
                return;
            }
            host.slots.retain(|_, s| s.key != key);
            host.hibernated.remove(key);
            host.state.close(key);
            host.sync_panes();
            self.generation += 1;
        }
        self.rehydrate_visible_hibernated(wake);
        wake.notify();
    }
    pub fn close_slot(&mut self, id: SlotId, wake: &Wake) {
        if self.quitting {
            return;
        }
        if self.mutation_owns_slot(id) {
            self.error = Some(
                "Finish or reconcile the pending file operation before closing this document"
                    .into(),
            );
            return;
        }
        if id == 0 {
            self.scratch.begin(Intent::CloseFile, wake);
            return;
        }
        for host in self.hosts.values_mut() {
            if let Some(slot) = host.slots.get_mut(&id)
                && !slot.closing
                && !slot.files.busy()
            {
                slot.closing = true;
                slot.files.begin(Intent::CloseFile, wake);
            }
        }
        self.generation += 1;
    }
    pub(super) fn activate_workspace(&mut self, key: String) {
        self.pause_hidden_cloud();
        self.host_mru.retain(|k| k != &key);
        self.host_mru.insert(0, key.clone());
        let host = &self.hosts[&key];
        self.tree_update = Some(host.rows.clone());
        self.active = Some(key);
        self.resume_cloud = true;
        self.generation += 1;
    }
    pub fn client_for(&mut self, slot: SlotId, message: ClientMessage, wake: &Wake) {
        if let ClientMessage::RetryRead = message {
            return self.retry_read(slot, wake);
        }
        // Hidden slots may acknowledge snapshots and save, but cannot navigate;
        // a file window's lone file has no neighbours to open.
        let (paths, fragment) = match message {
            ClientMessage::OpenPaths { paths } => (paths, None),
            ClientMessage::OpenPathsAt { paths, fragment } => (paths, Some(fragment)),
            message => {
                if let Some(files) = self.slot_mut(slot) {
                    files.client(message, wake);
                }
                return;
            }
        };
        if slot != self.active_slot() || self.file_window {
            return;
        }
        self.reference_serial += 1;
        match crate::documents::reference_paths(&paths).as_slice() {
            [] => {}
            [path] => self.open_reference(path.clone(), fragment, wake),
            // `resolveWorkspaceCandidatesOnOpen`: a link the metadata could
            // not place offers several paths (`./Roadmap`: `Roadmap`,
            // `Roadmap.md`, …); the first that exists opens, probed off the
            // UI thread. None existing opens nothing.
            candidates => {
                let Some(workspace) = self.workspace.clone() else {
                    return;
                };
                let (serial, candidates) = (self.reference_serial, candidates.to_vec());
                let (found, wake) = (self.found_reference.clone(), wake.clone());
                crate::documents::io::submit_serialized(
                    None,
                    crate::documents::io::IoLane::InteractiveOpen,
                    move || {
                        let path = crate::documents::first_existing_file(&workspace, &candidates);
                        *found.lock().unwrap() = Some((serial, path, fragment));
                        wake.notify();
                    },
                );
            }
        }
    }
    fn open_reference(&mut self, path: PathBuf, fragment: Option<String>, wake: &Wake) {
        self.begin(Intent::OpenFile(path.clone()), wake);
        if let Some(fragment) = fragment.filter(|f| !f.is_empty()) {
            self.reveal(&path, fragment);
        }
    }
    /// The newest link's probe came back: its first existing candidate
    /// opens, unless another link was followed since.
    pub(super) fn open_found_reference(&mut self, wake: &Wake) {
        let found = self.found_reference.lock().unwrap().take();
        if let Some((serial, Some(path), fragment)) = found
            && serial == self.reference_serial
        {
            self.open_reference(path, fragment, wake);
        }
    }
    /// Open a backlink's source (`path`, workspace-relative) where it links:
    /// a Markdown link's source range, a CSV cell's row anchor.
    pub fn open_backlink(
        &mut self,
        path: PathBuf,
        location: &crate::file_bench::navigation::Location,
        wake: &Wake,
    ) {
        use crate::file_bench::navigation::Location;
        if self.file_window {
            return;
        }
        // A link followed earlier and still being probed no longer opens.
        self.reference_serial += 1;
        self.begin(Intent::OpenFile(path.clone()), wake);
        let name = path.to_string_lossy().into_owned();
        let message = match location {
            Location::Text { range, .. } => HostMessage::RevealText {
                name,
                range: range.clone(),
            },
            Location::Cell { .. } => HostMessage::Reveal {
                name,
                fragment: location.anchor().unwrap_or_default(),
            },
        };
        self.deliver_reveal(&path, message);
    }
    /// `requestDocumentAnchorReveal`: the slot showing `path` reveals
    /// `fragment` once its document is shown (at once when it already is).
    fn reveal(&mut self, path: &Path, fragment: String) {
        let message = HostMessage::Reveal {
            name: path.to_string_lossy().into_owned(),
            fragment,
        };
        self.deliver_reveal(path, message);
    }
    /// A reveal goes to the slot showing `path`, or waits for the one that
    /// will.
    fn deliver_reveal(&mut self, path: &Path, message: HostMessage) {
        let key = self
            .workspace
            .as_ref()
            .and_then(|ws| ws.resource_id(path).ok())
            .map(|id| resource_key(&id));
        let slot = key.and_then(|key| {
            let host = self.active.as_ref().and_then(|id| self.hosts.get_mut(id))?;
            host.slots.values_mut().find(|s| s.key == key)
        });
        match slot {
            Some(slot) => slot.files.outgoing.push(message),
            None => self.scratch.outgoing.push(message),
        }
    }
    pub fn take_outgoing(&mut self) -> Vec<(SlotId, HostMessage)> {
        let mut messages: Vec<_> = std::mem::take(&mut self.scratch.outgoing)
            .into_iter()
            .map(|m| (0, m))
            .collect();
        for host in self.hosts.values_mut() {
            for (id, slot) in &mut host.slots {
                messages.extend(
                    std::mem::take(&mut slot.files.outgoing)
                        .into_iter()
                        .map(|m| (*id, m)),
                );
            }
        }
        messages
    }
    pub fn load_children(&mut self, path: PathBuf, wake: &Wake) {
        if let Some(host) = self.active.as_ref().and_then(|id| self.hosts.get_mut(id)) {
            host.empty.load_children(path, wake);
        } else {
            self.scratch.load_children(path, wake);
        }
    }
    /// "Close Anyway" after a refused close: the window may close with the
    /// changes that could not be saved left unsaved (after persisting any
    /// unflushable drafts to the local recovery journal, `DP-10`).
    pub fn abandon_unsaved(&mut self) {
        self.scratch.abandon_unsaved();
        for host in self.hosts.values_mut() {
            host.empty.abandon_unsaved();
            for slot in host.slots.values_mut() {
                slot.files.abandon_unsaved();
            }
        }
        self.close_refused = false;
        self.abandoned = true;
        self.quitting = true;
        self.allow_quit = true;
    }
    pub fn cancel_quit(&mut self, wake: &Wake) {
        if self.abandoned {
            return;
        }
        self.quitting = false;
        self.allow_quit = false;
        for id in self.retained_slots() {
            if let Some(files) = self.slot_mut(id) {
                files.cancel_quit(wake);
            }
        }
    }
}
