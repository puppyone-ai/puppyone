//! Event-loop polling for preparing/prewarming/recovering workspaces, retained
//! slots, mutations, metadata persistence, and autosave flushing.
use super::{Documents, Host, Input, Runtime, Workbench, in_cloud, resource_key};
use crate::{documents::Intent, model::Node, wake::Wake};
use std::collections::BTreeMap;

/// A prewarmed project: its authority, workspace, and first tree rows.
type PrewarmedTree = (
    crate::documents::AuthorityKey,
    std::sync::Arc<crate::workspace::Workspace>,
    Vec<Node>,
);

impl Runtime {
    pub fn poll(&mut self, wake: &Wake) {
        if self.abandoned {
            self.poll_metadata();
            self.persist_metadata(wake, true);
            return;
        }
        if std::mem::take(&mut self.resume_cloud) {
            self.resume_visible_cloud(wake);
        }
        self.poll_metadata();
        self.open_starting_file(wake);
        self.rehydrate_visible_hibernated(wake);
        let scratch_notices = self.scratch.notice_state_key();
        self.scratch.poll(wake);
        if self.scratch.notice_state_key() != scratch_notices {
            self.generation += 1;
        }
        if self.active.is_none() {
            self.tree_update = self.scratch.tree_update.take().or(self.tree_update.take());
            self.children_update = self.scratch.children_update.take();
        }
        if let Some(preparing) = &mut self.preparing {
            preparing.poll(wake);
            if let Some(error) = preparing.error.take() {
                let failure = preparing.cloud_failure.lock().unwrap().take();
                // A Header switch shows its own recovery; other openings
                // report through the error dialog.
                match (failure, self.preparing_root.take()) {
                    (Some(failure), _) => {
                        if let Some((project, authority)) = self.preparing_cloud.take() {
                            self.last_cloud_failure = Some(super::FailedCloudOpen {
                                attempt: preparing.cloud_attempt,
                                project,
                                authority,
                                action_generation: preparing.cloud_action_generation,
                                failure,
                            });
                        }
                    }
                    (None, Some(root)) => self.root_failure = Some((root, error)),
                    (None, None) => self.error = Some(error),
                }
                self.preparing = None;
                self.preparing_device = None;
                self.preparing_cloud = None;
            } else if let Some(rows) = preparing.tree_update.take() {
                let ws = preparing.workspace.clone().unwrap();
                let key = resource_key(&ws.resource_id(std::path::Path::new("")).unwrap());
                if !self.rebind_host(&key, &ws, &rows, wake) {
                    let mut empty =
                        Documents::in_workspace_with_journal(ws, self.draft_journal.clone());
                    empty.set_clock(self.clock.clone());
                    empty.task_scope = self.scratch.task_scope.clone();
                    self.hosts.insert(
                        key.clone(),
                        Host {
                            empty,
                            state: Workbench::default(),
                            slots: BTreeMap::new(),
                            hibernated: BTreeMap::new(),
                            view_states:
                                crate::file_bench::workbench::view_state::ViewStateStore::new(),
                            recent_files: Vec::new(),
                            rows,
                            // A peer opens for browsing. Restore saved tabs, but never
                            // pick a remote README or an arbitrary first file to read.
                            starting: !self.file_window && self.preparing_device.is_none(),
                            metadata_loaded: self.file_window
                                || self
                                    .storage
                                    .as_ref()
                                    .is_none_or(|store| !store.load(key.clone(), wake)),
                            metadata_value: None,
                            metadata_due: None,
                            pane_lifetimes: BTreeMap::new(),
                            pane_serial: 0,
                        },
                    );
                }
                if let Some((project, authority)) = self.preparing_cloud.take() {
                    self.cloud_pool.record(authority, project, key.clone());
                }
                self.preparing = None;
                self.preparing_root = None;
                self.preparing_device = None;
                self.activate_workspace(key);
            }
        }
        if !self.prewarming.is_empty() {
            let projects: Vec<String> = self.prewarming.keys().cloned().collect();
            for project in projects {
                // `Some(None)`: the prewarm failed; `Some(Some(..))`: its first tree.
                let mut finished: Option<Option<PrewarmedTree>> = None;
                if let Some((authority, docs)) = self.prewarming.get_mut(&project) {
                    docs.poll(wake);
                    if docs.error.take().is_some() {
                        use po_client::cloud_access::opening::{Failure, Recovery};
                        let failure =
                            docs.cloud_failure
                                .lock()
                                .unwrap()
                                .take()
                                .unwrap_or_else(|| {
                                    Failure::new("workspace-open-failed", Recovery::Retry)
                                });
                        self.failed_prewarms.push(super::FailedCloudOpen {
                            attempt: docs.cloud_attempt,
                            action_generation: docs.cloud_action_generation,
                            project: project.clone(),
                            authority: authority.clone(),
                            failure,
                        });
                        finished = Some(None);
                    } else if let Some(rows) = docs.tree_update.take()
                        && let Some(ws) = docs.workspace.clone()
                    {
                        finished = Some(Some((authority.clone(), ws, rows)));
                    }
                }
                if let Some(outcome) = finished {
                    self.prewarming.remove(&project);
                    if let Some((authority, ws, rows)) = outcome {
                        let key = resource_key(&ws.resource_id(std::path::Path::new("")).unwrap());
                        if !self.rebind_host(&key, &ws, &rows, wake) {
                            let mut empty = Documents::in_workspace_with_journal(
                                ws.clone(),
                                self.draft_journal.clone(),
                            );
                            empty.set_clock(self.clock.clone());
                            empty.task_scope = self.scratch.task_scope.clone();
                            self.hosts.insert(
                                key.clone(),
                                Host {
                                    empty,
                                    state: Workbench::default(),
                                    slots: BTreeMap::new(),
                                    hibernated: BTreeMap::new(),
                                    view_states: crate::file_bench::workbench::view_state::ViewStateStore::new(),
                                    recent_files: Vec::new(),
                                    rows: rows.clone(),
                                    starting: false,
                                    metadata_loaded: true,
                                    metadata_value: None,
                                    metadata_due: None,
                                    pane_lifetimes: BTreeMap::new(),
                                    pane_serial: 0,
                                },
                            );
                        }
                        self.cloud_pool.record(authority, project, key);
                        self.prewarmed.push((ws, rows));
                    }
                }
            }
        }
        if let Some(recovering) = &mut self.recovering {
            recovering.poll(wake);
            if let Some(message) = recovering.error.take() {
                let code = recovering
                    .cloud_failure
                    .lock()
                    .unwrap()
                    .take()
                    .map(|f| f.code);
                self.recovering = None;
                self.reopen_file = None;
                self.recovery = Some(Err(super::RecoveryError { message, code }));
            } else if let Some(rows) = recovering.tree_update.take() {
                let ws = recovering.workspace.clone().unwrap();
                self.recovering = None;
                let key = resource_key(&ws.resource_id(std::path::Path::new("")).unwrap());
                let file = self.reopen_file.take();
                if !self.rebind_host(&key, &ws, &rows, wake) {
                    // Nothing retains it any more: nothing to rebind.
                    ws.revoke();
                } else if self.active.as_deref() == Some(key.as_str()) {
                    self.activate_workspace(key);
                    if let Some(path) = file {
                        self.begin(Intent::OpenFile(path), wake);
                    }
                }
                self.recovery = Some(Ok(()));
            }
        }
        let mut quit_failed = false;
        for (key, host) in &mut self.hosts {
            host.empty.poll(wake);
            if self.active.as_ref() == Some(key) {
                self.children_update = host
                    .empty
                    .children_update
                    .take()
                    .or(self.children_update.take());
            }
            let mut remove = Vec::new();
            let mut admitted_recent = Vec::new();
            for (id, slot) in &mut host.slots {
                let before = (slot.files.status_key(), slot.files.notice_state_key());
                slot.files.poll(wake);
                if before != (slot.files.status_key(), slot.files.notice_state_key()) {
                    self.generation += 1;
                }
                if let Some(created) = slot.files.conflict_copy_created.take() {
                    self.conflict_copy_created = Some(created);
                    self.generation += 1;
                }
                // A file refused because the Project's lease ended opens
                // again once it is back, without a dialog.
                if let Some(path) = slot.files.lease_refused.take()
                    && slot.files.workspace.as_deref().is_some_and(in_cloud)
                {
                    slot.reported_error = slot.files.error.clone();
                    self.reopen_file.get_or_insert(path);
                }
                // A restored tab whose file is gone, or is not a file, was
                // the saved layout's word, not a request: it closes quietly
                // (`retainResolvedDocuments`).
                let gone = slot.restored
                    && !slot.admitted
                    && slot.files.error.is_some()
                    && slot.files.opened().is_none()
                    && !slot.files.busy()
                    && slot.files.read_error.is_some_and(|kind| {
                        matches!(
                            kind,
                            crate::workspace::ErrorKind::NotFound
                                | crate::workspace::ErrorKind::InvalidInput
                        )
                    });
                if gone {
                    host.state.close(&slot.key);
                    remove.push(*id);
                    self.generation += 1;
                    continue;
                }
                // A file a workbench pane could not read: the pane says
                // why, instead of a window dialog (`FilePreview` error).
                // Not a regular file (a folder, a link) never becomes a pane,
                // and a Cloud read refused by an ended lease opens again.
                let read_failed = slot.files.error.is_some()
                    && slot.files.read_error.is_some_and(|kind| {
                        !matches!(
                            kind,
                            crate::workspace::ErrorKind::InvalidInput
                                | crate::workspace::ErrorKind::StaleLease
                        )
                    })
                    && slot.files.opened().is_none()
                    && !slot.files.busy()
                    && !self.file_window
                    && slot.drop_target.is_none()
                    && (!slot.admitted || slot.failed);
                if read_failed {
                    if !slot.admitted {
                        // A hibernated or restored tab is in place already.
                        slot.restored = false;
                        if slot.rehydrating.take().is_none() {
                            let input = Input {
                                id: slot.key.clone(),
                                label: slot
                                    .path
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            };
                            if slot.opening == self.navigation && self.active.as_ref() == Some(key)
                            {
                                host.state.open(input);
                            } else if !host.state.catalog.editors.iter().any(|e| e.id == input.id) {
                                host.state.catalog.editors.push(input);
                            }
                        }
                        slot.admitted = true;
                    }
                    if !slot.failed {
                        slot.failed = true;
                        self.generation += 1;
                    }
                    slot.reported_error = slot.files.error.clone();
                } else if let Some(error) = &slot.files.error {
                    if !slot.restored && slot.reported_error.as_ref() != Some(error) {
                        self.error = Some(error.clone());
                        slot.reported_error = Some(error.clone());
                    }
                    if !slot.admitted {
                        if let Some(path) = slot.rehydrating.take() {
                            host.hibernated.insert(
                                slot.key.clone(),
                                crate::file_bench::workbench::retention::HibernatedSlot {
                                    path,
                                    failed_at_navigation: Some(self.navigation),
                                    models: slot.files.take_document_models(),
                                    restored: slot.restored,
                                },
                            );
                        }
                        remove.push(*id);
                    }
                    if !slot.files.busy() && slot.files.opened().is_some() {
                        slot.closing = false;
                        quit_failed |= self.quitting;
                    }
                }
                if !slot.admitted
                    && let Some((_, path)) = slot.files.opened()
                {
                    let input = Input {
                        id: slot.key.clone(),
                        label: path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                    };
                    if let Some(target) = slot.drop_target.take() {
                        if host.pane_lifetimes.get(&target.pane) == Some(&target.lifetime) {
                            host.state.open_at_edge(
                                input,
                                &target.pane,
                                target.direction,
                                target.placement,
                            );
                        } else {
                            remove.push(*id);
                        }
                    } else if slot.rehydrating.take().is_some() {
                        if let Some(existing) = host
                            .state
                            .catalog
                            .editors
                            .iter_mut()
                            .find(|e| e.id == input.id)
                        {
                            *existing = input;
                        } else {
                            host.state.open(input);
                        }
                        host.view_states.touch(&slot.key);
                    } else if slot.opening == self.navigation && self.active.as_ref() == Some(key) {
                        host.state.open(input);
                    } else if let Some(existing) = host
                        .state
                        .catalog
                        .editors
                        .iter_mut()
                        .find(|e| e.id == input.id)
                    {
                        *existing = input;
                    } else {
                        host.state.catalog.editors.push(input);
                    }
                    slot.admitted = true;
                    slot.restored = false;
                    let admitted_path = slot.path.clone();
                    if let Some(vs) = host.view_states.get(&slot.key).cloned() {
                        self.pending_view_restores.insert(*id, vs);
                    }
                    self.generation += 1;
                    // Record after the slot borrow ends.
                    admitted_recent.push(admitted_path);
                }
                if slot.closing && !slot.files.busy() && slot.files.opened().is_none() {
                    host.state.close(&slot.key);
                    remove.push(*id);
                    self.generation += 1;
                }
                if self.quitting
                    && !slot.files.allow_quit
                    && !slot.files.busy()
                    && slot.files.error.is_none()
                {
                    slot.files.begin(Intent::Quit, wake);
                }
            }
            for id in remove {
                host.slots.remove(&id);
            }
            for path in admitted_recent {
                host.record_recent(path);
            }
            host.sync_panes();
        }
        if let Some(error) = self.scratch.error.take() {
            self.error = Some(error);
            quit_failed |= self.quitting;
        }
        if quit_failed {
            self.cancel_quit(wake);
            self.close_refused = true;
        }
        self.poll_mutations(wake);
        self.poll_metadata();
        if !self.quitting {
            self.enforce_slot_retention();
            self.rehydrate_visible_hibernated(wake);
            self.enforce_background_host_limit(wake);
        }
        self.persist_metadata(wake, self.quitting);
        if self.quitting {
            self.allow_quit = self.metadata_inflight == 0
                && self.hosts.values().all(|h| h.metadata_due.is_none())
                && self
                    .retained_slots()
                    .into_iter()
                    .all(|id| self.slot(id).is_some_and(|f| f.allow_quit));
        }
    }

    /// `activeDocumentSessions`: flush every retained Working Copy, including
    /// background projects, exactly once when its window loses focus.
    pub fn flush_pending_auto_save(&mut self, wake: &Wake) {
        self.scratch.flush_pending_auto_save(wake);
        for host in self.hosts.values_mut() {
            for slot in host.slots.values_mut() {
                slot.files.flush_pending_auto_save(wake);
            }
        }
    }
}
