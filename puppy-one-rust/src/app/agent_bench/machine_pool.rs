//! Multi-machine runtime pool (`MachinePool`) shared by IDE View and ADE View.
//!
//! Replaces the legacy single-slot `hosted: Option<Arc<Hub>>` bottleneck with
//! an explicit per-Cloud-Machine connection FSM (`Cold -> Connecting(gen) ->
//! Live | Failed`) and concurrent background history watchers so multiple Cloud
//! Machines stay hot simultaneously in one window:
//!
//! - Switching between warm Cloud Machines (`A -> B -> A`) or between `This Mac`
//!   and a warm Cloud Machine is 0ms (no teardown, no reconnect).
//! - Every warm Cloud Machine keeps its own `Hub::watch_history` subscription
//!   alive so background session updates and live status marks stay fresh across
//!   all connected Cloud Machines at once.
//! - IDE View's single-project right sidebar continues to focus one isolated
//!   project slot over the exact same warm Hubs without disconnecting the pool.
use crate::agent::contract::dto::SessionMetadata;
use crate::features::cloud::{HostedChats, Hub};
use crate::features::desktop_agent::HistoryBrowser;
use crate::wake::Wake;
use crate::workspace::cloud::agent::{AgentTarget, Session};
use gpui::{App, Entity, Window};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Explicit per-Cloud-Machine connection state machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum ConnectionState {
    #[default]
    Cold,
    Connecting {
        generation: u64,
    },
    Live,
    Failed(String),
}

struct CloudWatch {
    hub: Arc<Hub>,
    unwatch: Box<dyn FnOnce()>,
}

/// Multi-machine Cloud Hub runtime pool with explicit per-machine connection FSM
/// and concurrent background history watchers.
#[derive(Default)]
pub(crate) struct MachinePool {
    hosted: HostedChats,
    states: HashMap<String, ConnectionState>,
    watches: HashMap<String, CloudWatch>,
    next_generation: u64,
}

impl MachinePool {
    /// Transitions `project_id` into `Connecting { generation }` unless it is
    /// already `Live` in this pool (in which case it returns the current live
    /// generation with zero teardown). Never disturbs any other Cloud Machine.
    pub(crate) fn begin_connect(&mut self, project_id: &str) -> u64 {
        if self.is_live(project_id) {
            return self.next_generation;
        }
        self.next_generation = self.next_generation.wrapping_add(1).max(1);
        let generation = self.next_generation;
        self.states
            .insert(project_id.to_owned(), ConnectionState::Connecting { generation });
        generation
    }

    /// Registers (or reuses) a live Cloud Machine Hub in the hot pool and
    /// attaches a persistent history watcher for `target.project`.
    ///
    /// Returns `(hub, isolated_ide_root)`. Other Cloud Machines stay untouched.
    pub(crate) fn mark_live(
        &mut self,
        target: AgentTarget,
        wake: &Wake,
        published: Box<dyn Fn() + Send + Sync>,
    ) -> (Arc<Hub>, PathBuf) {
        let project_id = target.project.clone();
        let (hub, isolated_root) = self.hosted.register(target, published);
        self.ensure_watch(&project_id, &hub, wake);
        self.states.insert(project_id, ConnectionState::Live);
        (hub, isolated_root)
    }

    /// Registers a test `Hub` directly as `Live` in the pool and focuses it for
    /// isolated IDE-mode callers.
    #[cfg(test)]
    pub(crate) fn register_test_hub(&mut self, hub: Arc<Hub>, wake: &Wake) {
        let project_id = hub.project().to_owned();
        self.hosted.open_hub(hub.clone());
        self.ensure_watch(&project_id, &hub, wake);
        self.states.insert(project_id, ConnectionState::Live);
    }

    fn ensure_watch(&mut self, project_id: &str, hub: &Arc<Hub>, wake: &Wake) {
        let same_hub = self
            .watches
            .get(project_id)
            .is_some_and(|w| Arc::ptr_eq(&w.hub, hub));
        if same_hub {
            return;
        }
        if let Some(old) = self.watches.remove(project_id) {
            (old.unwatch)();
        }
        let id = hub.watch_history(wake.clone());
        let watch_hub = hub.clone();
        self.watches.insert(
            project_id.to_owned(),
            CloudWatch {
                hub: hub.clone(),
                unwatch: Box::new(move || watch_hub.unwatch(id)),
            },
        );
    }

    /// Marks `project_id` as failed if it is not already `Live` in the pool.
    pub(crate) fn mark_failed(&mut self, project_id: &str, reason: impl Into<String>) {
        if self.is_live(project_id) {
            return;
        }
        self.states
            .insert(project_id.to_owned(), ConnectionState::Failed(reason.into()));
    }

    /// Cancels an in-flight `Connecting` attempt for `project_id` (leaves an
    /// already-`Live` Cloud Machine hot in the pool).
    pub(crate) fn cancel_connect(&mut self, project_id: &str) {
        if matches!(
            self.states.get(project_id),
            Some(ConnectionState::Connecting { .. })
        ) {
            self.states.insert(project_id.to_owned(), ConnectionState::Cold);
        }
    }

    /// Cancels all in-flight `Connecting` attempts (e.g. when returning to
    /// `This Mac` before a Cloud handshake completes), preserving `Live` Hubs.
    pub(crate) fn cancel_all_connecting(&mut self) {
        for state in self.states.values_mut() {
            if matches!(state, ConnectionState::Connecting { .. }) {
                *state = ConnectionState::Cold;
            }
        }
    }

    /// Current FSM state of `project_id`.
    pub(crate) fn state(&self, project_id: &str) -> ConnectionState {
        if self.hosted.hub_for(project_id).is_some() {
            return ConnectionState::Live;
        }
        self.states
            .get(project_id)
            .cloned()
            .unwrap_or(ConnectionState::Cold)
    }

    pub(crate) fn is_live(&self, project_id: &str) -> bool {
        self.hosted.hub_for(project_id).is_some()
    }

    pub(crate) fn is_connecting(&self, project_id: &str) -> bool {
        !self.is_live(project_id)
            && matches!(
                self.states.get(project_id),
                Some(ConnectionState::Connecting { .. })
            )
    }

    /// Looks up a warm `Hub` by `project_id`.
    pub(crate) fn hub_for(&self, project_id: &str) -> Option<Arc<Hub>> {
        self.hosted.hub_for(project_id)
    }

    /// Isolated IDE workbench root for a warm Cloud Machine.
    pub(crate) fn isolated_root_for(&self, project_id: &str) -> Option<PathBuf> {
        self.hosted.root_for(project_id)
    }

    /// Focuses `project_id` in the isolated IDE right-sidebar slot.
    pub(crate) fn focus_isolated(&mut self, project_id: &str) -> bool {
        self.hosted.focus_project(project_id)
    }

    /// Leaves the isolated IDE right-sidebar slot while keeping warm Hubs hot
    /// in the pool for instant switching.
    pub(crate) fn close_isolated(&mut self) {
        self.hosted.close();
    }

    /// Whether the isolated IDE right-sidebar slot currently points at a Cloud project.
    pub(crate) fn is_isolated_hosted(&self) -> bool {
        self.hosted.is_open()
    }

    /// Project id focused in the isolated IDE right-sidebar slot, if any.
    pub(crate) fn isolated_project(&self) -> Option<String> {
        self.hosted.project()
    }

    /// Drops every warm Hub and watcher (used on sign-out / account change).
    pub(crate) fn clear_all(&mut self) {
        for (_, watch) in self.watches.drain() {
            (watch.unwatch)();
        }
        self.states.clear();
        self.hosted.clear_all();
    }

    /// Creates a hosted chat tab for a specific warm Cloud Machine `project_id`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn chat_for_project(
        &self,
        project_id: &str,
        tab_root: &Path,
        key: &str,
        session: Option<Session>,
        initial_prompt: Option<String>,
        shared: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<crate::features::cloud::CloudAgentItem, String> {
        self.hosted.chat_for_project(
            project_id,
            tab_root,
            key,
            session,
            initial_prompt,
            shared,
            window,
            cx,
        )
    }

    /// Looks up a cached Cloud conversation `session_id` on `project_id`.
    pub(crate) fn session_for_project(&self, project_id: &str, session_id: &str) -> Option<Session> {
        self.hosted.session_for_project(project_id, session_id)
    }

    /// Cached Cloud sessions across EVERY live Cloud Machine in this window's pool.
    pub(crate) fn all_live_sessions(&self) -> Vec<(String, Vec<Session>)> {
        self.hosted
            .warm_projects()
            .into_iter()
            .map(|project_id| {
                let sessions = self.hosted.sessions_for_project(&project_id);
                (project_id, sessions)
            })
            .collect()
    }

    /// All warm Cloud Machine project IDs currently live in this pool.
    pub(crate) fn warm_projects(&self) -> Vec<String> {
        self.hosted.warm_projects()
    }

    /// Cached recent sessions for a specific warm Cloud Machine.
    pub(crate) fn cached_recent_sessions_for_project(
        &self,
        project_id: &str,
        excluded: &[String],
        limit: usize,
    ) -> Vec<SessionMetadata> {
        self.hosted
            .cached_recent_sessions_for_project(project_id, excluded, limit)
    }

    /// History browser for a specific warm Cloud Machine.
    pub(crate) fn history_browser_for_project(
        &self,
        project_id: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<HistoryBrowser>> {
        self.hosted
            .history_browser_for_project(project_id, window, cx)
    }
}

impl Drop for MachinePool {
    fn drop(&mut self) {
        for (_, watch) in self.watches.drain() {
            (watch.unwatch)();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_fsm_tracks_multiple_cloud_machines_independently() {
        let mut pool = MachinePool::default();
        assert_eq!(pool.state("proj-a"), ConnectionState::Cold);
        assert_eq!(pool.state("proj-b"), ConnectionState::Cold);

        let gen_a = pool.begin_connect("proj-a");
        assert!(pool.is_connecting("proj-a"));
        assert_eq!(
            pool.state("proj-a"),
            ConnectionState::Connecting { generation: gen_a }
        );
        assert_eq!(pool.state("proj-b"), ConnectionState::Cold);

        let gen_b = pool.begin_connect("proj-b");
        assert!(gen_b > gen_a);
        assert!(pool.is_connecting("proj-a"));
        assert!(pool.is_connecting("proj-b"));

        // Failing proj-b leaves proj-a completely untouched.
        pool.mark_failed("proj-b", "network timeout");
        assert_eq!(
            pool.state("proj-b"),
            ConnectionState::Failed("network timeout".into())
        );
        assert!(pool.is_connecting("proj-a"));

        // Cancelling proj-a returns only proj-a to Cold.
        pool.cancel_connect("proj-a");
        assert_eq!(pool.state("proj-a"), ConnectionState::Cold);
        assert_eq!(
            pool.state("proj-b"),
            ConnectionState::Failed("network timeout".into())
        );
    }

    #[test]
    fn clear_all_drops_every_machine_state_on_sign_out() {
        let mut pool = MachinePool::default();
        pool.begin_connect("proj-a");
        pool.mark_failed("proj-b", "denied");
        pool.clear_all();
        assert_eq!(pool.state("proj-a"), ConnectionState::Cold);
        assert_eq!(pool.state("proj-b"), ConnectionState::Cold);
        assert!(pool.warm_projects().is_empty());
    }
}
