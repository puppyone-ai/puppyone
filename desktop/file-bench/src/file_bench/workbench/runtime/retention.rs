//! Live-slot hibernation (`WB-01`), view-state persistence (`WB-10`), and
//! background project `Host` unloading (`WB-02`) for `workbench::runtime::Runtime`.
use super::{Documents, Host, Intent, Runtime, Slot, SlotId};
use crate::wake::Wake;

impl Runtime {
    /// Configures the per-workspace live slot LRU cap (`WB-01`, `WB-30`).
    pub fn set_max_live_slots(&mut self, max_live_slots: usize) {
        self.max_live_slots = Some(max_live_slots.max(1));
    }

    pub fn effective_max_live_slots(&self) -> usize {
        self.max_live_slots
            .unwrap_or(crate::file_bench::workbench::retention::MAX_LIVE_SLOTS)
            .max(1)
    }

    /// Configures the per-window background project `Host` cap (`WB-02`).
    pub fn set_max_background_hosts(&mut self, max_background_hosts: usize) {
        self.max_background_hosts = Some(max_background_hosts);
    }

    pub fn effective_max_background_hosts(&self) -> usize {
        self.max_background_hosts
            .unwrap_or(crate::file_bench::workbench::retention::MAX_BACKGROUND_HOSTS)
    }

    /// Marks whether `slot` currently has active IME composition (`WB-01`).
    pub fn set_slot_composing(&mut self, slot: SlotId, composing: bool) {
        if composing {
            self.composing_slots.insert(slot);
        } else {
            self.composing_slots.remove(&slot);
        }
    }

    /// Marks whether `slot`'s undo history lives only in its page (`WB-01`).
    pub fn set_slot_page_history(&mut self, slot: SlotId, held: bool) {
        if held {
            self.page_history_slots.insert(slot);
        } else {
            self.page_history_slots.remove(&slot);
        }
    }

    /// Records `state` into the owning workspace's bounded `ViewStateStore` (`WB-10`).
    pub fn record_view_state(&mut self, slot: SlotId, state: crate::file_bench::workbench::view_state::SurfaceViewState) {
        if slot == 0 {
            return;
        }
        for host in self.hosts.values_mut() {
            if let Some(s) = host.slots.get(&slot) {
                host.view_states.insert(s.key.clone(), state);
                return;
            }
        }
        if let Some((ws_key, res_key)) = self.evicted_slot_keys.remove(&slot)
            && let Some(host) = self.hosts.get_mut(&ws_key)
        {
            host.view_states.insert(res_key, state);
        }
    }

    /// Records `state` directly by `resource_key` for the active workspace (`WB-10`).
    pub fn record_view_state_for_key(
        &mut self,
        resource_key: &str,
        state: crate::file_bench::workbench::view_state::SurfaceViewState,
    ) {
        if let Some(active_ws) = self.active.clone()
            && let Some(host) = self.hosts.get_mut(&active_ws)
        {
            host.view_states.insert(resource_key.to_owned(), state);
        }
    }

    /// Reads the stored `SurfaceViewState` for `resource_key` in the active workspace (`WB-10`).
    pub fn view_state_for_key(
        &self,
        resource_key: &str,
    ) -> Option<crate::file_bench::workbench::view_state::SurfaceViewState> {
        self.active
            .as_ref()
            .and_then(|ws| self.hosts.get(ws))
            .and_then(|h| h.view_states.get(resource_key).cloned())
    }

    /// Takes a queued `SurfaceViewState` to restore on `slot` after opening (`WB-10`).
    pub fn take_pending_view_restore(
        &mut self,
        slot: SlotId,
    ) -> Option<crate::file_bench::workbench::view_state::SurfaceViewState> {
        self.pending_view_restores.remove(&slot)
    }

    /// Number of live admitted non-closing slots in the active workspace (`WB-01`, `WB-30`).
    pub fn live_slot_count(&self) -> usize {
        self.active
            .as_ref()
            .and_then(|ws| self.hosts.get(ws))
            .map_or(0, |h| {
                h.slots
                    .values()
                    .filter(|s| s.admitted && !s.closing)
                    .count()
            })
    }

    /// Returns `true` if `resource_key` is currently hibernated in the active workspace (`WB-01`).
    pub fn is_hibernated(&self, resource_key: &str) -> bool {
        self.active
            .as_ref()
            .and_then(|ws| self.hosts.get(ws))
            .is_some_and(|h| h.hibernated.contains_key(resource_key))
    }

    pub fn is_hibernated_or_loading(&self, resource_key: &str) -> bool {
        self.active
            .as_ref()
            .and_then(|ws| self.hosts.get(ws))
            .is_some_and(|h| {
                h.hibernated.contains_key(resource_key)
                    || h.slots
                        .values()
                        .any(|s| !s.admitted && s.key == resource_key)
            })
    }

    /// Returns background workspace keys ordered MRU-first (`WB-02`).
    pub fn background_host_keys(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .host_mru
            .iter()
            .filter(|k| self.active.as_ref() != Some(*k) && self.hosts.contains_key(*k))
            .cloned()
            .collect();
        for key in self.hosts.keys() {
            if self.active.as_ref() != Some(key) && !out.contains(key) {
                out.push(key.clone());
            }
        }
        out
    }

    /// Hibernates clean idle hidden slots exceeding `effective_max_live_slots()` (`WB-01`).
    pub fn enforce_slot_retention(&mut self) {
        let max_live = self.effective_max_live_slots();
        let Some(ws_key) = self.active.clone() else {
            return;
        };
        let Some(host) = self.hosts.get(&ws_key) else {
            return;
        };
        let visible_keys: std::collections::HashSet<&str> = host
            .state
            .layout
            .root
            .panes()
            .into_iter()
            .filter_map(|(_, k)| k)
            .collect();

        let candidates: Vec<crate::file_bench::workbench::retention::SlotCandidate> = host
            .slots
            .iter()
            .map(|(id, slot)| crate::file_bench::workbench::retention::SlotCandidate {
                id: *id,
                key: slot.key.clone(),
                visible: visible_keys.contains(slot.key.as_str()),
                admitted: slot.admitted,
                closing: slot.closing,
                dirty: slot.files.dirty,
                saving_or_busy: slot.files.saving() || slot.files.busy(),
                cloud_conflict: slot.files.cloud_conflict(),
                unflushable_draft: slot.files.has_unflushable_draft(),
                owned_by_mutation: self.mutation_owns_slot(*id),
                composing: self.composing_slots.contains(id),
                page_history: self.page_history_slots.contains(id),
            })
            .collect();

        let to_hibernate = crate::file_bench::workbench::retention::select_slots_to_hibernate(
            &candidates,
            &host.state.catalog.mru,
            max_live,
        );
        if to_hibernate.is_empty() {
            return;
        }
        let host = self.hosts.get_mut(&ws_key).unwrap();
        for slot_id in to_hibernate {
            let Some(mut slot) = host.slots.remove(&slot_id) else {
                continue;
            };
            // A tab whose read failed keeps its file: it is read again when
            // it shows.
            let rel = slot
                .files
                .opened()
                .map_or_else(|| slot.path.clone(), |(_, path)| path.to_path_buf());
            slot.files.pause_watch();
            let models = slot.files.take_document_models();
            self.composing_slots.remove(&slot_id);
            self.page_history_slots.remove(&slot_id);
            self.pending_view_restores.remove(&slot_id);
            if self.evicted_slot_keys.len() >= 128
                && let Some(first) = self.evicted_slot_keys.keys().next().copied()
            {
                self.evicted_slot_keys.remove(&first);
            }
            self.evicted_slot_keys
                .insert(slot_id, (ws_key.clone(), slot.key.clone()));
            host.hibernated.insert(
                slot.key,
                crate::file_bench::workbench::retention::HibernatedSlot {
                    path: rel,
                    failed_at_navigation: None,
                    models,
                    restored: false,
                },
            );
            self.generation += 1;
        }
    }

    /// Re-hydrates any visible pane whose editor key is currently hibernated (`WB-01`).
    pub(super) fn rehydrate_visible_hibernated(&mut self, wake: &Wake) {
        if self.quitting {
            return;
        }
        let Some(ws_key) = self.active.clone() else {
            return;
        };
        let Some(host) = self.hosts.get(&ws_key) else {
            return;
        };
        let visible_keys: Vec<String> = host
            .state
            .layout
            .root
            .panes()
            .into_iter()
            .filter_map(|(_, k)| k.map(str::to_owned))
            .collect();
        for vis_key in visible_keys {
            let blocked_or_missing = {
                let host = &self.hosts[&ws_key];
                if host.slots.values().any(|s| s.key == vis_key) {
                    true
                } else if let Some(entry) = host.hibernated.get(&vis_key) {
                    entry.failed_at_navigation == Some(self.navigation)
                        || self.mutation_blocks(&entry.path)
                } else {
                    true
                }
            };
            if blocked_or_missing {
                continue;
            }
            let host = self.hosts.get_mut(&ws_key).unwrap();
            let Some(ws) = host.empty.workspace.clone() else {
                continue;
            };
            let Some(entry) = host.hibernated.remove(&vis_key) else {
                continue;
            };
            self.serial += 1;
            let mut files = Documents::in_workspace_with_journal(ws, self.draft_journal.clone());
            files.set_clock(self.clock.clone());
            files.task_scope = self.scratch.task_scope.clone();
            files.file_window = self.file_window;
            files.inherit_document_models(entry.models);
            files.begin(Intent::OpenFile(entry.path.clone()), wake);
            host.slots.insert(
                self.serial,
                Slot {
                    key: vis_key,
                    path: entry.path.clone(),
                    files,
                    admitted: false,
                    failed: false,
                    opening: self.navigation,
                    closing: false,
                    reported_error: None,
                    restored: entry.restored,
                    rehydrating: Some(entry.path),
                    drop_target: None,
                },
            );
            self.generation += 1;
        }
    }

    fn host_has_unsaved_or_busy_slots(host: &Host) -> bool {
        host.slots.values().any(|slot| {
            !slot.admitted
                || slot.closing
                || slot.files.dirty
                || slot.files.saving()
                || slot.files.busy()
                || slot.files.cloud_conflict()
                || slot.files.has_unflushable_draft()
        })
    }

    fn host_has_pending_mutations(&self, workspace_key: &str) -> bool {
        self.mutations.iter().any(|m| m.owner == workspace_key)
            || self.queued.iter().any(|q| q.owner == workspace_key)
    }

    /// Explicitly unloads a clean background project `Host` without closing the window (`WB-02`).
    /// Returns `false` if `workspace_key` is active, unknown, or owns unsaved/busy/conflicted state.
    pub fn close_background_project(&mut self, workspace_key: &str, wake: &Wake) -> bool {
        if self.quitting || self.active.as_deref() == Some(workspace_key) {
            return false;
        }
        let can_unload = self.hosts.get(workspace_key).is_some_and(|host| {
            host.metadata_loaded
                && !Self::host_has_unsaved_or_busy_slots(host)
                && !self.host_has_pending_mutations(workspace_key)
        });
        if !can_unload {
            return false;
        }
        self.persist_metadata(wake, true);
        let Some(mut host) = self.hosts.remove(workspace_key) else {
            return false;
        };
        for slot in host.slots.values_mut() {
            slot.files.pause_watch();
        }
        if let Some(ws) = host.empty.workspace.take() {
            ws.revoke();
        }
        self.host_mru.retain(|k| k != workspace_key);
        self.cloud_pool.evict_host(workspace_key);
        self.evicted_slot_keys
            .retain(|_, (ws_k, _)| ws_k != workspace_key);
        self.generation += 1;
        true
    }

    /// Unloads the oldest clean background project `Host`, if any (`WB-02`).
    pub fn close_oldest_background_project(&mut self, wake: &Wake) -> Option<String> {
        let candidates = self.background_host_candidates();
        let target = crate::file_bench::workbench::retention::select_background_hosts_to_unload(
            &candidates,
            &self.host_mru,
            candidates
                .iter()
                .filter(|c| !c.active)
                .count()
                .saturating_sub(1),
        )
        .into_iter()
        .next()?;
        self.close_background_project(&target, wake)
            .then_some(target)
    }

    fn background_host_candidates(&self) -> Vec<crate::file_bench::workbench::retention::BackgroundHostCandidate> {
        self.hosts
            .iter()
            .map(|(key, host)| crate::file_bench::workbench::retention::BackgroundHostCandidate {
                key: key.clone(),
                active: self.active.as_ref() == Some(key),
                loading_metadata: !host.metadata_loaded,
                has_unsaved_or_busy_slots: Self::host_has_unsaved_or_busy_slots(host),
                has_pending_mutations: self.host_has_pending_mutations(key),
            })
            .collect()
    }

    pub(super) fn enforce_background_host_limit(&mut self, wake: &Wake) {
        let max_bg = self.effective_max_background_hosts();
        let candidates = self.background_host_candidates();
        let to_unload = crate::file_bench::workbench::retention::select_background_hosts_to_unload(
            &candidates,
            &self.host_mru,
            max_bg,
        );
        for key in to_unload {
            let _ = self.close_background_project(&key, wake);
        }
    }
}
