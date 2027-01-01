//! Cloud workspace pool, speculative pre-warming, lease recovery, and remote
//! device workspace preparation for `workbench::runtime::Runtime`.
use super::{Documents, Runtime, in_cloud};
use crate::{model::Node, wake::Wake};

impl Runtime {
    fn new_cloud_attempt(&mut self) -> u64 {
        self.next_cloud_attempt = self.next_cloud_attempt.wrapping_add(1).max(1);
        self.next_cloud_attempt
    }

    /// Only accepted tasks, never navigation intent. A cache hit has no task.
    /// The runtime owns cancellation, eviction and foreground promotion.
    pub fn cloud_attempts(&self) -> impl Iterator<Item = (&str, u64)> {
        self.preparing_cloud
            .as_ref()
            .zip(self.preparing.as_ref())
            .map(|((project, _), docs)| (project.as_str(), docs.cloud_attempt))
            .into_iter()
            .chain(
                self.prewarming
                    .iter()
                    .map(|(id, (_, docs))| (id.as_str(), docs.cloud_attempt)),
            )
    }

    /// Explicit Cloud opening in this window (`useCloudWorkspaceSwitch`):
    /// - Warm `WorkspacePool` hit (`0ms`): reuses the already-authorized live
    ///   `Host` in `self.hosts` without rerunning `opening::prepare`.
    /// - In-flight pre-warm hit: promotes the running background preparation so
    ///   no network work is duplicated.
    /// - Cold miss: prepares beside the visible host, which stays retained and
    ///   keeps its drafts; only a read root replaces what the window shows.
    pub fn open_cloud(
        &mut self,
        broker: std::sync::Arc<po_client::cloud_access::account::Broker>,
        binding: po_client::cloud_access::account::model::Binding,
        project: String,
        wake: &Wake,
    ) {
        if self.quitting {
            return;
        }
        let authority = crate::documents::AuthorityKey::from_binding(&binding);
        // 1. Warm WorkspacePool hit: 0ms switch when host is live and healthy.
        if let Some(host_key) = self.cloud_pool.lookup(&authority, &project) {
            let healthy = self
                .hosts
                .get(&host_key)
                .and_then(|h| h.empty.workspace.as_deref())
                .is_some_and(|ws| !ws.lost());
            if healthy {
                self.navigation += 1;
                self.revoke_preparing();
                self.activate_workspace(host_key);
                wake.notify();
                return;
            }
            self.cloud_pool.evict_project(&project);
        }
        self.navigation += 1;
        self.revoke_preparing();
        // 2. Promote an already-running speculative pre-warm if matching authority.
        if let Some((pre_auth, pre_docs)) = self.prewarming.remove(&project) {
            if pre_auth == authority {
                self.preparing = Some(pre_docs);
                self.preparing_cloud = Some((project, authority));
                self.generation += 1;
                wake.notify();
                return;
            }
            let mut stale = pre_docs;
            stale.cancel_cloud();
        }
        // 3. Cold Cloud preparation.
        let mut preparing = Documents::default();
        preparing.set_clock(self.clock.clone());
        preparing.cloud_attempt = self.new_cloud_attempt();
        preparing.open_cloud(broker, binding, project.clone(), wake);
        self.preparing = Some(preparing);
        self.preparing_cloud = Some((project, authority));
        self.generation += 1;
        wake.notify();
    }

    /// Whether `project` already has a live, authorized `Arc<Workspace>` in
    /// the warm `WorkspacePool` (zero-latency hit without waking compute).
    pub fn has_warm_cloud(
        &self,
        binding: &po_client::cloud_access::account::model::Binding,
        project: &str,
    ) -> bool {
        let authority = crate::documents::AuthorityKey::from_binding(binding);
        self.cloud_pool
            .peek(&authority, project)
            .and_then(|host_key| self.hosts.get(host_key))
            .and_then(|h| h.empty.workspace.as_deref())
            .is_some_and(|ws| !ws.lost())
    }

    /// Speculatively warms a Cloud Machine workspace on the low-priority
    /// background lane without disturbing the active workspace or `preparing`.
    pub fn prewarm_cloud(
        &mut self,
        broker: std::sync::Arc<po_client::cloud_access::account::Broker>,
        binding: po_client::cloud_access::account::model::Binding,
        project: String,
        wake: &Wake,
    ) {
        const MAX_CONCURRENT_PREWARMS: usize = 2;
        if self.quitting || self.file_window {
            return;
        }
        let authority = crate::documents::AuthorityKey::from_binding(&binding);
        if let Some(host_key) = self.cloud_pool.lookup(&authority, &project)
            && self
                .hosts
                .get(&host_key)
                .and_then(|h| h.empty.workspace.as_deref())
                .is_some_and(|ws| !ws.lost())
        {
            return;
        }
        if self
            .preparing_cloud
            .as_ref()
            .is_some_and(|(p, a)| *p == project && *a == authority)
        {
            return;
        }
        if self
            .prewarming
            .get(&project)
            .is_some_and(|(a, _)| *a == authority)
        {
            return;
        }
        if self.prewarming.len() >= MAX_CONCURRENT_PREWARMS
            && let Some(oldest_key) = self
                .prewarming
                .iter()
                .min_by_key(|(_, (_, docs))| docs.cloud_attempt)
                .map(|(project, _)| project.clone())
            && let Some((_, mut oldest)) = self.prewarming.remove(&oldest_key)
        {
            oldest.cancel_cloud();
        }
        let mut docs = Documents::default();
        docs.set_clock(self.clock.clone());
        docs.cloud_attempt = self.new_cloud_attempt();
        docs.prewarm_cloud(broker, binding, project.clone(), wake);
        self.prewarming.insert(project, (authority, docs));
    }

    /// An explicit action may join a speculative open. Store its generation on
    /// that exact preparation; cancellation or a new attempt cannot inherit it.
    pub fn mark_cloud_action(&mut self, project: &str, generation: u64) {
        let opening = if self
            .preparing_cloud
            .as_ref()
            .is_some_and(|(id, _)| id == project)
        {
            self.preparing.as_mut()
        } else {
            self.prewarming.get_mut(project).map(|(_, d)| d)
        };
        if let Some(docs) = opening {
            docs.cloud_action_generation = Some(generation);
        }
    }

    /// Evicts a single deleted Cloud Computer from the warm workspace pool and
    /// cancels any in-flight speculative pre-warm or open targeting it.
    pub fn evict_cloud_project(&mut self, project_id: &str) {
        self.cloud_pool.evict_project(project_id);
        if self
            .preparing_cloud
            .as_ref()
            .is_some_and(|(id, _)| id == project_id)
        {
            self.preparing_cloud = None;
            self.revoke_preparing();
        }
        if let Some((_, mut docs)) = self.prewarming.remove(project_id) {
            docs.cancel_cloud();
        }
        self.failed_prewarms.retain(|f| f.project != project_id);
        self.prewarmed.retain(|(ws, _)| {
            ws.agent_target().as_ref().map(|t| t.project.as_str()) != Some(project_id)
        });
    }

    /// Clears every pooled Cloud workspace and cancels in-flight speculative
    /// pre-warms (called when Cloud authority changes or is revoked).
    pub fn clear_cloud_pool(&mut self) {
        self.cloud_pool.clear();
        if self.preparing_cloud.is_some() {
            self.revoke_preparing();
        }
        self.last_cloud_failure = None;
        for (_, (_, mut docs)) in std::mem::take(&mut self.prewarming) {
            docs.cancel_cloud();
        }
        self.prewarmed.clear();
        self.failed_prewarms.clear();
    }
    /// Another computer's folder opens here; what shows stays until it is in.
    pub fn open_device(
        &mut self,
        hosts: std::sync::Arc<po_client::server_access::connections::ServerConnections>,
        opened: po_client::server_access::files::Opened,
        wake: &Wake,
    ) {
        if self.quitting {
            return;
        }
        self.navigation += 1;
        self.revoke_preparing();
        self.preparing_device = Some(opened.folder.clone());
        let mut preparing = Documents::default();
        preparing.set_clock(self.clock.clone());
        preparing.open_device(hosts, opened, wake);
        self.preparing = Some(preparing);
        self.generation += 1;
        wake.notify();
    }
    /// The other computer's folder being opened.
    pub fn preparing_device(&self) -> Option<&str> {
        self.preparing_device.as_deref()
    }
    /// A newer selection replaces the one being prepared: a Cloud opening in
    /// flight is cancelled, never left to finish unobserved.
    /// A local folder is being opened.
    pub fn opening_root(&self) -> bool {
        self.preparing_root.is_some()
    }
    /// The local folder being opened.
    pub fn preparing_root(&self) -> Option<&std::path::Path> {
        self.preparing_root.as_deref()
    }
    pub(super) fn revoke_preparing(&mut self) {
        self.preparing_root = None;
        self.preparing_device = None;
        self.preparing_cloud = None;
        if let Some(mut previous) = self.preparing.take() {
            previous.cancel_cloud();
        }
        if let Some(mut recovering) = self.recovering.take() {
            recovering.cancel_cloud();
        }
    }
    /// The service ended the lease of the hosted Project shown (it was
    /// replaced or retired while open): nothing it holds reads or saves
    /// until it is reopened.
    pub fn lease_lost(&self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.hosts.get(key))
            .and_then(|host| host.empty.workspace.as_deref())
            .is_some_and(|ws| in_cloud(ws) && ws.lost())
    }
    /// Evicts any background pooled Cloud workspaces whose lease was lost (idle
    /// sleep / replacement) and returns their `project_id`s (edge-triggered,
    /// once per eviction) so `MachinePool` can reset Compute Plane to `Cold`
    /// and detach the stale `workbench_id` on its Control-Plane `Hub`.
    ///
    /// The currently active Cloud workspace's lease recovery is owned by
    /// `ProjectLifecycle::reopen_lost` / `reopened`.
    pub fn prune_lost_cloud_projects(&mut self) -> Vec<String> {
        let active = self.active.as_deref();
        let hosts = &self.hosts;
        self.cloud_pool.retain_projects(|_, host_key| {
            active == Some(host_key)
                || hosts
                    .get(host_key)
                    .and_then(|h| h.empty.workspace.as_deref())
                    .is_some_and(|ws| !ws.lost())
        })
    }
    /// A quiet reopen is on its way.
    pub fn recovering(&self) -> bool {
        self.recovering.is_some()
    }
    /// How the last quiet reopen ended, once.
    pub fn take_recovery(&mut self) -> Option<Result<(), super::RecoveryError>> {
        self.recovery.take()
    }
    /// Reopens the hosted Project shown under a new lease without an opening
    /// on screen: its retained documents are rebound and keep their drafts
    /// (`DP-01`). An opening the person started is never replaced; one they
    /// start replaces this.
    pub fn recover_cloud(
        &mut self,
        broker: std::sync::Arc<po_client::cloud_access::account::Broker>,
        binding: po_client::cloud_access::account::model::Binding,
        project: String,
        wake: &Wake,
    ) {
        if self.quitting || self.preparing.is_some() || self.recovering.is_some() {
            return;
        }
        let mut recovering = Documents::default();
        recovering.set_clock(self.clock.clone());
        recovering.open_cloud(broker, binding, project, wake);
        self.recovering = Some(recovering);
    }
    /// The same storage opened again under a new lease (the same account's
    /// Project root): its retained Working Copies are rebound, never
    /// replaced, and keep their drafts. `false` when no host retains it.
    pub(super) fn rebind_host(
        &mut self,
        key: &str,
        ws: &std::sync::Arc<crate::workspace::Workspace>,
        rows: &[Node],
        wake: &Wake,
    ) -> bool {
        let Some(host) = self.hosts.get_mut(key) else {
            return false;
        };
        if host
            .empty
            .workspace
            .as_ref()
            .is_none_or(|current| !std::sync::Arc::ptr_eq(current, ws))
        {
            if let Some(previous) = host.empty.workspace.take() {
                previous.revoke();
            }
            let mut empty =
                Documents::in_workspace_with_journal(ws.clone(), self.draft_journal.clone());
            empty.set_clock(self.clock.clone());
            empty.task_scope = self.scratch.task_scope.clone();
            host.empty = empty;
            host.rows = rows.to_vec();
            for slot in host.slots.values_mut() {
                slot.files.rebind_workspace(ws.clone(), wake);
            }
        }
        true
    }
    /// The visible phase of a Cloud opening in progress.
    pub fn cloud_opening(&self) -> Option<po_client::cloud_access::opening::Phase> {
        self.preparing
            .as_ref()
            .and_then(|p| *p.cloud_phase.lock().unwrap())
            .or(*self.scratch.cloud_phase.lock().unwrap())
    }
    /// The fine-grained server boot stage of the active Cloud opening, paired
    /// with its `project_id`.
    pub fn cloud_boot_stage(
        &self,
    ) -> Option<(String, po_client::cloud_access::opening::BootStage)> {
        let (project, _) = self.preparing_cloud.as_ref()?;
        let stage = self
            .preparing
            .as_ref()
            .and_then(|p| *p.cloud_boot_stage.lock().unwrap())?;
        Some((project.clone(), stage))
    }
    /// Why the last Cloud opening failed, taken once.
    pub fn take_cloud_failure(&mut self) -> Option<super::FailedCloudOpen> {
        self.last_cloud_failure.take()
    }
    /// Drop only the pending selection. Late directory reads cannot publish
    /// into the active workspace after the user switches back.
    pub fn cancel_workspace_opening(&mut self) {
        if self.preparing.is_some() {
            self.revoke_preparing();
            self.generation += 1;
        }
    }
    /// Cancel a Cloud opening: the current host stays as it was.
    pub fn cancel_cloud(&mut self) {
        if let Some(preparing) = &mut self.preparing
            && preparing.cloud_phase.lock().unwrap().is_some()
        {
            preparing.cancel_cloud();
            self.preparing = None;
            self.preparing_cloud = None;
        }
        self.scratch.cancel_cloud();
        self.generation += 1;
    }
    /// Show no host (the Homepage covers the workspace chrome): a revoked
    /// Cloud selection. Retained hosts keep their drafts; nothing is closed
    /// or saved here.
    pub fn deactivate(&mut self) {
        self.navigation += 1;
        self.revoke_preparing();
        self.pause_hidden_cloud();
        self.active = None;
        self.generation += 1;
    }
    /// The visible host leaves the screen: a hosted one releases its
    /// document subscriptions (Agent runs are not this host's to stop).
    pub(super) fn pause_hidden_cloud(&mut self) {
        if let Some(host) = self.active.as_ref().and_then(|key| self.hosts.get_mut(key))
            && host
                .empty
                .workspace
                .as_ref()
                .is_some_and(|ws| ws.local_root().is_none())
        {
            for slot in host.slots.values_mut() {
                slot.files.pause_watch();
            }
        }
    }
    /// A hosted host shows again: subscribe and revalidate its documents.
    pub(super) fn resume_visible_cloud(&mut self, wake: &Wake) {
        if let Some(host) = self.active.as_ref().and_then(|key| self.hosts.get_mut(key))
            && host
                .empty
                .workspace
                .as_ref()
                .is_some_and(|ws| ws.local_root().is_none())
        {
            for slot in host.slots.values_mut() {
                slot.files.resume_watch(wake);
            }
        }
    }
}
