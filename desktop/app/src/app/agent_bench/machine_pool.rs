//! Multi-machine Dual-Plane Cloud runtime pool (`MachinePool`) shared by IDE
//! View and ADE View (`src/app/ARCHITECTURE.md` §1 & §3).
//!
//! Strictly separates two independent planes per Cloud Machine:
//! 1. **Chat Control Plane (`HostedChats`)**: instantiated synchronously at `0ms`
//!    from `(broker, binding, project_id)` with `workbench: None` via
//!    [`MachinePool::register_control_plane`]. Powers instant history reads,
//!    SWR transcript hydration, active-run SSE streaming, and sidebar session
//!    reconciliation with zero sandbox wake cost.
//! 2. **Compute / Sandbox Plane (`ConnectionState`)**: explicit per-machine
//!    sandbox FSM (`Cold/Sleeping -> Connecting(gen)/Waking -> Live | Failed`)
//!    driven only by explicit compute intents (`NewChat`, debounced `Typing`,
//!    open right-drawer compute surfaces, or `Submit`). When compute becomes
//!    `Live`, [`MachinePool::mark_live`] upgrades the existing Control-Plane
//!    `Hub` in place via `attach_workbench` with zero tab teardown.
use crate::agent::contract::dto::SessionMetadata;
use crate::agent::contract::session_port::AgentSessionPort;
use crate::features::chat_session::{
    HistoryBrowser, PortHistory, UnifiedChatConversation, UnifiedChatItem, UnifiedSessionController,
};
use crate::features::cloud::{HostedChats, Hub};
use crate::wake::Wake;
use crate::workspace::cloud::agent::{AgentTarget, CloudAttachment, Session};
use crate::features::session_ports::LazyRemoteAgentSessionPort;
use crate::workspace::hosts::remote::Hosts;
use gpui::{App, AppContext, Entity, Window};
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
    boot_stages: HashMap<String, crate::workspace::cloud::opening::BootStage>,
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
        self.states.insert(
            project_id.to_owned(),
            ConnectionState::Connecting { generation },
        );
        self.boot_stages.remove(project_id);
        generation
    }

    /// Registers (or reuses) a zero-latency Chat Control-Plane [`Hub`] for
    /// `target` without waking compute or changing `ComputeState` (`Cold` stays
    /// `Cold`, `Connecting` stays `Connecting`, `Live` stays `Live`).
    ///
    /// Returns `(hub, isolated_root, newly_created)`.
    pub(crate) fn register_control_plane(
        &mut self,
        target: AgentTarget,
        wake: &Wake,
        published: Box<dyn Fn() + Send + Sync>,
    ) -> (Arc<Hub>, PathBuf, bool) {
        let project_id = target.project.clone();
        let existed = self.hosted.hub_for(&project_id).is_some();
        let (hub, isolated_root) = self.hosted.register(target, published);
        self.ensure_watch(&project_id, &hub, wake);
        (hub, isolated_root, !existed)
    }

    /// Registers (or upgrades in place) a Cloud Machine `Hub` with its live
    /// Compute-Plane `workbench_id` and transitions Compute Plane to `Live`.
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
        self.boot_stages.remove(&project_id);
        self.states.insert(project_id, ConnectionState::Live);
        (hub, isolated_root)
    }

    /// Registers a test `Hub` directly as `Live` in the pool and focuses it for
    /// isolated IDE-mode callers (also dev captures' fixture cloud computer).
    #[cfg(any(test, feature = "dev-capture"))]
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

    /// Transitions `project_id`'s Compute Plane back to `Cold` (`Sleeping`) and
    /// detaches any stale `workbench_id` from its Control-Plane `Hub` when the
    /// sandbox sleeps or loses its lease, while keeping the Chat Control Plane
    /// (`Hub` + history watcher + open tabs) 100% alive. Never disturbs an
    /// active `Connecting` wake.
    pub(crate) fn mark_compute_sleeping(&mut self, project_id: &str) -> bool {
        if self.is_connecting(project_id) {
            return false;
        }
        let mut changed = false;
        if matches!(self.states.get(project_id), Some(ConnectionState::Live)) {
            self.states
                .insert(project_id.to_owned(), ConnectionState::Cold);
            changed = true;
        }
        if let Some(hub) = self.hosted.hub_for(project_id)
            && hub.has_workbench()
        {
            hub.detach_workbench();
            changed = true;
        }
        changed
    }

    /// Marks `project_id` as failed if it is not already `Live` in the pool.
    pub(crate) fn mark_failed(&mut self, project_id: &str, reason: impl Into<String>) {
        if self.is_live(project_id) {
            return;
        }
        self.boot_stages.remove(project_id);
        self.states.insert(
            project_id.to_owned(),
            ConnectionState::Failed(reason.into()),
        );
    }

    /// Cancels an in-flight `Connecting` attempt for `project_id` (leaves an
    /// already-`Live` Cloud Machine hot in the pool).
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub(crate) fn cancel_connect(&mut self, project_id: &str) {
        if matches!(
            self.states.get(project_id),
            Some(ConnectionState::Connecting { .. })
        ) {
            self.boot_stages.remove(project_id);
            self.states
                .insert(project_id.to_owned(), ConnectionState::Cold);
        }
    }

    /// Cancels all in-flight `Connecting` attempts (e.g. when returning to
    /// `This Mac` before a Cloud handshake completes), preserving `Live` Hubs.
    pub(crate) fn cancel_all_connecting(&mut self) {
        for (project_id, state) in self.states.iter_mut() {
            if matches!(state, ConnectionState::Connecting { .. }) {
                *state = ConnectionState::Cold;
                self.boot_stages.remove(project_id);
            }
        }
    }

    pub(crate) fn set_boot_stage(
        &mut self,
        project_id: &str,
        stage: crate::workspace::cloud::opening::BootStage,
    ) -> bool {
        if self.is_live(project_id) {
            return false;
        }
        if self.boot_stages.get(project_id) == Some(&stage) {
            return false;
        }
        self.boot_stages.insert(project_id.to_owned(), stage);
        true
    }

    pub(crate) fn boot_stage(
        &self,
        project_id: &str,
    ) -> Option<crate::workspace::cloud::opening::BootStage> {
        self.boot_stages.get(project_id).copied()
    }

    /// Current Compute-Plane FSM state of `project_id` (`Cold` = Sleeping,
    /// `Connecting` = Waking, `Live` = Sandbox Live, `Failed`). Independent of
    /// whether the Chat Control Plane Hub is already attached.
    pub(crate) fn state(&self, project_id: &str) -> ConnectionState {
        self.states
            .get(project_id)
            .cloned()
            .unwrap_or(ConnectionState::Cold)
    }

    /// Whether the Chat Control Plane (`Hub`) is ready for `project_id`
    /// (instant read history, SSE streaming, composer, and cold-submit).
    pub(crate) fn has_chat_plane(&self, project_id: &str) -> bool {
        self.hosted.hub_for(project_id).is_some()
    }

    /// Whether `project_id`'s Compute / Sandbox Plane is currently `Live`
    /// (i.e., has a live `workbench_id` / workspace).
    pub(crate) fn is_live(&self, project_id: &str) -> bool {
        matches!(self.states.get(project_id), Some(ConnectionState::Live))
    }

    pub(crate) fn is_connecting(&self, project_id: &str) -> bool {
        matches!(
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

    /// Attaches a live Cloud [`crate::workspace::Workspace`] handle so open and
    /// future conversations on `project_id` load images via Channel 2.
    pub(crate) fn attach_workspace(
        &mut self,
        project_id: &str,
        workspace: Arc<crate::workspace::Workspace>,
        cx: &mut App,
    ) {
        self.hosted.attach_workspace(project_id, workspace, cx);
    }

    /// Drops a single deleted Cloud Machine's watcher, connection FSM state,
    /// and warm Hub without disturbing any other warm Cloud Machine.
    pub(crate) fn forget(&mut self, project_id: &str) {
        if let Some(watch) = self.watches.remove(project_id) {
            (watch.unwatch)();
        }
        self.states.remove(project_id);
        self.hosted.remove_project(project_id);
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
    ) -> Result<crate::features::chat_session::UnifiedChatItem, String> {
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

    /// Creates a hosted chat tab for a specific warm Cloud Machine `project_id`
    /// forwarding optional initial prompt text and multimodal image attachments.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn chat_for_project_with_attachments(
        &self,
        project_id: &str,
        tab_root: &Path,
        key: &str,
        session: Option<Session>,
        initial_prompt: Option<String>,
        initial_attachments: Vec<CloudAttachment>,
        shared: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<crate::features::chat_session::UnifiedChatItem, String> {
        self.hosted.chat_for_project_with_attachments(
            project_id,
            tab_root,
            key,
            session,
            initial_prompt,
            initial_attachments,
            shared,
            window,
            cx,
        )
    }

    /// Opens a fresh or restored Personal BYO Agent chat tab for `project_id`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn personal_byo_chat_for_project(
        &self,
        project_id: &str,
        tab_root: &Path,
        restore_session_id: Option<&str>,
        fallback_cli: Option<crate::workspace::cloud::personal_agent::CliAgentId>,
        fallback_title: Option<&str>,
        model: Option<String>,
        reasoning_effort: Option<crate::workspace::cloud::personal_agent::ReasoningEffort>,
        initial_prompt: Option<String>,
        shared: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<crate::features::chat_session::UnifiedChatItem, String> {
        self.hosted.personal_byo_chat_for_project(
            project_id,
            tab_root,
            restore_session_id,
            fallback_cli,
            fallback_title,
            model,
            reasoning_effort,
            initial_prompt,
            shared,
            window,
            cx,
        )
    }

    /// Opens a fresh or restored Remote Host (Other Computer) chat tab over
    /// Channel 1 (`RemoteAgentSessionPort`) backed by [`UnifiedChatConversation`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn remote_host_chat(
        &self,
        hosts: Arc<Hosts>,
        folder_id: &str,
        device_name: &str,
        tab_root: &Path,
        session_id: Option<&str>,
        current_user: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        let port: Arc<dyn AgentSessionPort> = Arc::new(LazyRemoteAgentSessionPort::new(
            hosts,
            folder_id.to_owned(),
            device_name.to_owned(),
        ));
        let (wake, changes) = Wake::channel();
        let controller = UnifiedSessionController::new(
            port,
            session_id.map(str::to_owned),
            current_user,
            wake,
        );
        let conversation = cx.new(|cx| {
            UnifiedChatConversation::new(controller, changes, None, window, cx)
        });
        Ok(UnifiedChatItem::new(conversation, tab_root.to_path_buf()))
    }

    /// The History of another computer's folder: the conversations its
    /// PuppyOne lists over Channel 1, through the session port alone.
    pub(crate) fn remote_host_history(
        &self,
        hosts: Arc<Hosts>,
        folder_id: &str,
        device_name: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<HistoryBrowser> {
        let port: Arc<dyn AgentSessionPort> = Arc::new(LazyRemoteAgentSessionPort::new(
            hosts,
            folder_id.to_owned(),
            device_name.to_owned(),
        ));
        let history = PortHistory::new(port, device_name);
        cx.new(|cx| HistoryBrowser::new(std::rc::Rc::new(history), true, window, cx))
    }

    /// Removes a deleted Personal BYO session snapshot & catalog entry on disk.
    pub(crate) fn remove_byo_session(&self, project_id: &str, session_id: &str) {
        self.hosted.remove_byo_session(project_id, session_id);
    }

    /// Looks up a cached Cloud conversation `session_id` on `project_id`.
    pub(crate) fn session_for_project(
        &self,
        project_id: &str,
        session_id: &str,
    ) -> Option<Session> {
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

    /// Locally persisted Personal BYO sessions across every warm Cloud Machine.
    pub(crate) fn all_live_byo_sessions(
        &self,
    ) -> Vec<(String, Vec<crate::features::cloud::ByoSessionSummary>)> {
        self.hosted
            .warm_projects()
            .into_iter()
            .map(|project_id| {
                let sessions = self.hosted.byo_sessions_for_project(&project_id);
                (project_id, sessions)
            })
            .filter(|(_, sessions)| !sessions.is_empty())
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
mod unit_tests {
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

    #[test]
    fn control_plane_and_compute_plane_remain_decoupled_and_upgrade_hub_in_place() {
        let responder: crate::cloud::auth::Responder =
            Arc::new(|_| Ok(serde_json::json!({"data": []})));
        let (broker, _browser, _live) =
            crate::cloud::auth::responding_live_account_fixture(responder);
        let binding = broker.signed_in_binding().expect("fixture binding");
        let (wake, _rx) = Wake::channel();
        let mut pool = MachinePool::default();

        // 1. Control Plane mounts synchronously at 0ms while Compute stays Cold (Sleeping).
        let cp_target =
            AgentTarget::control_plane(broker.clone(), binding.clone(), "proj-a".into())
                .expect("control plane target");
        let storage = cp_target.storage.clone();
        let (cp_hub, _, created) = pool.register_control_plane(cp_target, &wake, Box::new(|| {}));
        assert!(created);
        assert!(pool.has_chat_plane("proj-a"));
        assert!(!pool.is_live("proj-a"));
        assert_eq!(pool.state("proj-a"), ConnectionState::Cold);
        assert!(!cp_hub.has_workbench());

        // 2. Starting compute wake transitions Compute Plane to Connecting without touching Hub.
        let generation = pool.begin_connect("proj-a");
        assert_eq!(
            pool.state("proj-a"),
            ConnectionState::Connecting { generation }
        );
        assert!(pool.has_chat_plane("proj-a"));

        // 3. When Compute Plane wakes, mark_live upgrades the EXACT SAME Hub in place!
        let live_target = AgentTarget {
            broker,
            binding,
            project: "proj-a".into(),
            workbench: Some("wb-live-99".into()),
            storage,
        };
        let (live_hub, _) = pool.mark_live(live_target, &wake, Box::new(|| {}));
        assert!(
            Arc::ptr_eq(&cp_hub, &live_hub),
            "must upgrade Hub in place without replacement"
        );
        assert!(live_hub.has_workbench());
        assert!(pool.is_live("proj-a"));
        assert_eq!(pool.state("proj-a"), ConnectionState::Live);

        // 4. Lease loss / idle sleep drops Compute Plane back to Cold & detaches stale
        //    workbench_id while keeping the exact same Control-Plane Hub alive!
        assert!(pool.mark_compute_sleeping("proj-a"));
        assert!(!pool.is_live("proj-a"));
        assert_eq!(pool.state("proj-a"), ConnectionState::Cold);
        assert!(pool.has_chat_plane("proj-a"));
        assert!(!live_hub.has_workbench());
        assert!(Arc::ptr_eq(&cp_hub, &pool.hub_for("proj-a").unwrap()));

        // Active Connecting attempt is never clobbered by stale lease eviction.
        pool.begin_connect("proj-a");
        assert!(!pool.mark_compute_sleeping("proj-a"));
        assert!(pool.is_connecting("proj-a"));
    }
}
