//! Multi-machine Dual-Plane Cloud runtime pool (`MachinePool`) shared by IDE
//! View and ADE View (`src/app/ARCHITECTURE.md` §1 & §3).
//!
//! Strictly separates two independent planes per Cloud Machine:
//! 1. **Chat Plane (`CloudComputerChats`)**: registered synchronously at `0ms`
//!    from `(broker, binding, project_id)` with `workbench: None` via
//!    [`MachinePool::register_control_plane`]. Every Cloud Computer chat
//!    (built-in PuppyOne Agent and pinned CLIs) runs through the computer's
//!    PuppyOne Host (`CloudComputerSessionPort`).
//! 2. **Compute / Sandbox Plane (`ConnectionState`)**: explicit per-machine
//!    sandbox FSM (`Cold/Sleeping -> Connecting(gen)/Waking -> Live | Failed`)
//!    driven only by explicit compute intents (`NewChat`, debounced `Typing`,
//!    open right-drawer compute surfaces, or `Submit`). When compute becomes
//!    `Live`, [`MachinePool::mark_live`] records the live `workbench_id` in
//!    place with zero tab teardown.
use crate::agent::contract::dto::SessionMetadata;
use crate::agent::contract::session_port::AgentSessionPort;
use crate::features::chat_session::{
    HistoryBrowser, PortHistory, UnifiedChatConversation, UnifiedChatItem, UnifiedSessionController,
};
use crate::features::cloud::CloudComputerChats;
use crate::features::cloud::agent_compute::built_in_agent;
use crate::features::session_ports::LazyRemoteAgentSessionPort;
use crate::wake::Wake;
use crate::workspace::cloud::agent::{AgentTarget, CloudAttachment};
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

/// Multi-machine Cloud Computer runtime pool with explicit per-machine
/// connection FSM.
#[derive(Default)]
pub(crate) struct MachinePool {
    chats: CloudComputerChats,
    states: HashMap<String, ConnectionState>,
    boot_stages: HashMap<String, crate::workspace::cloud::opening::BootStage>,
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

    /// Registers (or reuses) a zero-latency Chat Plane entry for `target`
    /// without waking compute or changing `ComputeState` (`Cold` stays `Cold`,
    /// `Connecting` stays `Connecting`, `Live` stays `Live`).
    ///
    /// Returns `(isolated_root, newly_created)`.
    pub(crate) fn register_control_plane(&mut self, target: &AgentTarget) -> (PathBuf, bool) {
        self.chats.register(target)
    }

    /// Registers (or upgrades in place) a Cloud Machine with its live
    /// Compute-Plane `workbench_id` and transitions Compute Plane to `Live`.
    ///
    /// Returns `isolated_ide_root`. Other Cloud Machines stay untouched.
    pub(crate) fn mark_live(&mut self, target: &AgentTarget) -> PathBuf {
        let project_id = target.project.clone();
        let (isolated_root, _) = self.chats.register(target);
        self.boot_stages.remove(&project_id);
        self.states.insert(project_id, ConnectionState::Live);
        isolated_root
    }

    /// Registers a test/dev-capture Cloud Project directly as `Live` and
    /// focuses it for isolated IDE-mode callers.
    #[cfg(any(test, feature = "dev-capture"))]
    pub(crate) fn register_test_project(&mut self, project_id: &str) -> PathBuf {
        let root = self.chats.register_test_project(project_id);
        self.states
            .insert(project_id.to_owned(), ConnectionState::Live);
        root
    }

    /// Transitions `project_id`'s Compute Plane back to `Cold` (`Sleeping`) and
    /// detaches any stale `workbench_id` when the sandbox sleeps or loses its
    /// lease, while keeping the Chat Plane and open tabs alive. Never disturbs
    /// an active `Connecting` wake.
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
        changed |= self.chats.detach_workbench(project_id);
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
    #[allow(dead_code)]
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
    /// `This Mac` before a Cloud handshake completes), preserving `Live` ones.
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

    /// Current Compute-Plane FSM state of `project_id`.
    pub(crate) fn state(&self, project_id: &str) -> ConnectionState {
        self.states
            .get(project_id)
            .cloned()
            .unwrap_or(ConnectionState::Cold)
    }

    /// Whether the Chat Plane is mounted for `project_id`.
    pub(crate) fn has_chat_plane(&self, project_id: &str) -> bool {
        self.chats.has_project(project_id)
    }

    /// Whether `project_id` currently has an attached live `workbench_id`.
    #[cfg(test)]
    pub(crate) fn has_workbench(&self, project_id: &str) -> bool {
        self.chats.has_workbench(project_id)
    }

    /// Whether `project_id`'s Compute / Sandbox Plane is currently `Live`.
    pub(crate) fn is_live(&self, project_id: &str) -> bool {
        matches!(self.states.get(project_id), Some(ConnectionState::Live))
    }

    pub(crate) fn is_connecting(&self, project_id: &str) -> bool {
        matches!(
            self.states.get(project_id),
            Some(ConnectionState::Connecting { .. })
        )
    }

    pub(crate) fn set_team_machine(&mut self, project_id: &str, team: bool) {
        self.chats.set_team_machine(project_id, team);
    }

    pub(crate) fn is_team_machine(&self, project_id: &str) -> bool {
        self.chats.is_team_machine(project_id)
    }

    pub(crate) fn current_user(&self, project_id: &str) -> Option<&str> {
        self.chats.current_user(project_id)
    }

    /// Isolated IDE workbench root for a warm Cloud Machine.
    pub(crate) fn isolated_root_for(&self, project_id: &str) -> Option<PathBuf> {
        self.chats.root_for(project_id)
    }

    /// Focuses `project_id` in the isolated IDE right-sidebar slot.
    pub(crate) fn focus_isolated(&mut self, project_id: &str) -> bool {
        self.chats.focus_project(project_id)
    }

    /// Leaves the isolated IDE right-sidebar slot while keeping warm Cloud
    /// Projects registered in the pool for instant switching.
    pub(crate) fn close_isolated(&mut self) {
        self.chats.close();
    }

    /// Whether the isolated IDE right-sidebar slot currently points at a Cloud project.
    pub(crate) fn is_isolated_hosted(&self) -> bool {
        self.chats.is_open()
    }

    /// Project id focused in the isolated IDE right-sidebar slot, if any.
    pub(crate) fn isolated_project(&self) -> Option<String> {
        self.chats.project()
    }

    /// Attaches a live Cloud [`crate::workspace::Workspace`] handle so open and
    /// future conversations on `project_id` load images via Channel 2.
    pub(crate) fn attach_workspace(
        &mut self,
        project_id: &str,
        workspace: Arc<crate::workspace::Workspace>,
        cx: &mut App,
    ) {
        self.chats.attach_workspace(project_id, workspace, cx);
    }

    /// Drops a single deleted Cloud Machine's connection FSM state and chat
    /// registry entry without disturbing any other warm Cloud Machine.
    pub(crate) fn forget(&mut self, project_id: &str) {
        self.states.remove(project_id);
        self.boot_stages.remove(project_id);
        self.chats.remove_project(project_id);
    }

    /// Drops every warm Cloud Machine (used on sign-out / account change).
    pub(crate) fn clear_all(&mut self) {
        self.states.clear();
        self.boot_stages.clear();
        self.chats.clear_all();
    }

    /// Opens a fresh or restored chat of the built-in PuppyOne Agent on
    /// `project_id`'s cloud computer, through its Host.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn built_in_chat_for_project(
        &self,
        project_id: &str,
        tab_root: &Path,
        restore_session_id: Option<&str>,
        initial_prompt: Option<String>,
        initial_attachments: Vec<CloudAttachment>,
        shared: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        let agent = built_in_agent();
        self.chats.computer_chat_for_project(
            project_id,
            tab_root,
            restore_session_id,
            &agent,
            None,
            initial_prompt,
            initial_attachments,
            shared,
            window,
            cx,
        )
    }

    /// Opens a fresh or restored chat of `agent` (built-in PuppyOne Agent or
    /// one of the cloud computer's pinned CLIs) on `project_id`'s computer,
    /// through its Host.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn computer_chat_for_project(
        &self,
        project_id: &str,
        tab_root: &Path,
        restore_session_id: Option<&str>,
        agent: &str,
        model: Option<String>,
        initial_prompt: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<UnifiedChatItem, String> {
        self.chats.computer_chat_for_project(
            project_id,
            tab_root,
            restore_session_id,
            agent,
            model,
            initial_prompt,
            Vec::new(),
            false,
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
        let conversation =
            cx.new(|cx| UnifiedChatConversation::new(controller, changes, None, window, cx));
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

    /// All warm Cloud Machine project IDs currently registered in this pool.
    pub(crate) fn warm_projects(&self) -> Vec<String> {
        self.chats.warm_projects()
    }

    /// Cached recent sessions for a specific warm Cloud Machine.
    pub(crate) fn cached_recent_sessions_for_project(
        &self,
        project_id: &str,
        excluded: &[String],
        limit: usize,
        cx: &App,
    ) -> Vec<SessionMetadata> {
        self.chats
            .cached_recent_sessions_for_project(project_id, excluded, limit, cx)
    }

    /// History browser for a specific warm Cloud Machine.
    pub(crate) fn history_browser_for_project(
        &self,
        project_id: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<HistoryBrowser>> {
        self.chats.history_browser_for_project(project_id, window, cx)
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
    fn control_plane_and_compute_plane_remain_decoupled_and_upgrade_in_place() {
        let responder: crate::cloud::auth::Responder =
            Arc::new(|_| Ok(serde_json::json!({"data": []})));
        let (broker, _browser, _live) =
            crate::cloud::auth::responding_live_account_fixture(responder);
        let binding = broker.signed_in_binding().expect("fixture binding");
        let mut pool = MachinePool::default();

        // 1. Chat Plane mounts synchronously at 0ms while Compute stays Cold (Sleeping).
        let cp_target =
            AgentTarget::control_plane(broker.clone(), binding.clone(), "proj-a".into())
                .expect("control plane target");
        let storage = cp_target.storage.clone();
        let (root_a, created) = pool.register_control_plane(&cp_target);
        assert!(created);
        assert!(pool.has_chat_plane("proj-a"));
        assert!(!pool.is_live("proj-a"));
        assert_eq!(pool.state("proj-a"), ConnectionState::Cold);
        assert!(!pool.has_workbench("proj-a"));

        // 2. Starting compute wake transitions Compute Plane to Connecting without touching Chat Plane.
        let generation = pool.begin_connect("proj-a");
        assert_eq!(
            pool.state("proj-a"),
            ConnectionState::Connecting { generation }
        );
        assert!(pool.has_chat_plane("proj-a"));

        // 3. When Compute Plane wakes, mark_live upgrades the slot in place!
        let live_target = AgentTarget {
            broker,
            binding,
            project: "proj-a".into(),
            workbench: Some("wb-live-99".into()),
            storage,
        };
        let root_b = pool.mark_live(&live_target);
        assert_eq!(root_a, root_b);
        assert!(pool.has_workbench("proj-a"));
        assert!(pool.is_live("proj-a"));
        assert_eq!(pool.state("proj-a"), ConnectionState::Live);

        // 4. Lease loss / idle sleep drops Compute Plane back to Cold & detaches stale
        //    workbench_id while keeping the Chat Plane registered!
        assert!(pool.mark_compute_sleeping("proj-a"));
        assert!(!pool.is_live("proj-a"));
        assert_eq!(pool.state("proj-a"), ConnectionState::Cold);
        assert!(pool.has_chat_plane("proj-a"));
        assert!(!pool.has_workbench("proj-a"));

        // Active Connecting attempt is never clobbered by stale lease eviction.
        pool.begin_connect("proj-a");
        assert!(!pool.mark_compute_sleeping("proj-a"));
        assert!(pool.is_connecting("proj-a"));
    }
}
