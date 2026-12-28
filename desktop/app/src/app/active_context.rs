//! Window-level authoritative navigation state (`ActiveContext`) shared across
//! ADE View (`WorkspaceView::Agent`) and IDE View (`WorkspaceView::Files`).
//!
//! Context switching invariants:
//! - Single Source of Truth for `(generation, machine, workspace, card, intent)`.
//! - Every user-initiated navigation synchronously advances `generation` on frame 0.
//! - Late async completions (Cloud handshake, history fetch, directory listing)
//!   check `is_current(gen)` / `matches_*`: stale completions populate warm
//!   pools/caches only and never hijack focus, left-sidebar selection, or the
//!   right drawer.
//! - Pure Rust with zero GPUI or I/O dependencies so state transitions are
//!   deterministically unit-tested.
use po_client::application::computers::ConnectionTarget;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

pub(in crate::app) use po_client::application::computers::WorkspaceTarget;

/// High-level user intent of the current active context.
///
/// Explicitly separates `NewDraft` (user clicked `+` New Chat) from
/// `ShowCard` (user opened an existing conversation card) so a cold/loading
/// historical conversation never falls back to a blank new-chat composer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum ContextIntent {
    #[default]
    BrowseFiles,
    NewDraft,
    ShowCard(String),
}

/// Single authoritative snapshot of what machine, workspace, and conversation
/// the window's three panes (Left Sidebar, Main Canvas, Right Drawer) must show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct ActiveContext {
    generation: u64,
    machine: ConnectionTarget,
    workspace: Option<WorkspaceTarget>,
    card: Option<String>,
    intent: ContextIntent,
}

impl Default for ActiveContext {
    fn default() -> Self {
        Self {
            generation: 0,
            machine: ConnectionTarget::Local,
            workspace: None,
            card: None,
            intent: ContextIntent::BrowseFiles,
        }
    }
}

impl ActiveContext {
    pub(super) fn upgrade_remote_address(&mut self, registration: &str, device: &str) -> bool {
        if !self
            .machine
            .remote_id()
            .is_some_and(|id| id.eq_ignore_ascii_case(registration))
        {
            return false;
        }
        self.machine = ConnectionTarget::remote(device);
        if let Some(WorkspaceTarget::Remote { device_id, .. }) = &mut self.workspace {
            *device_id = device.to_owned();
        }
        self.generation = self.generation.wrapping_add(1).max(1);
        true
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn machine(&self) -> &ConnectionTarget {
        &self.machine
    }

    pub fn workspace(&self) -> Option<&WorkspaceTarget> {
        self.workspace.as_ref()
    }

    pub fn card(&self) -> Option<&str> {
        self.card.as_deref()
    }

    pub fn intent(&self) -> &ContextIntent {
        &self.intent
    }

    pub fn hosted_project(&self) -> Option<&str> {
        self.workspace.as_ref().and_then(WorkspaceTarget::cloud_project)
    }

    /// Synchronously advances the window's active context to an existing card
    /// on `workspace`. Returns the new monotonic `generation`.
    pub fn activate_card(&mut self, card_id: String, workspace: WorkspaceTarget) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.machine = workspace.machine();
        self.workspace = Some(workspace);
        self.card = Some(card_id.clone());
        self.intent = ContextIntent::ShowCard(card_id);
        self.generation
    }

    /// Synchronously advances the window's active context to an explicit new
    /// blank draft on `workspace`. Returns the new monotonic `generation`.
    pub fn activate_new_draft(
        &mut self,
        card_id: Option<String>,
        workspace: WorkspaceTarget,
    ) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.machine = workspace.machine();
        self.workspace = Some(workspace);
        self.card = card_id;
        self.intent = ContextIntent::NewDraft;
        self.generation
    }

    /// A selected computer need not expose a workspace. No target here is
    /// deliberately different from the local home directory.
    pub fn browse_remote_machine(&mut self, device: &str) {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.machine = ConnectionTarget::remote(device);
        self.workspace = None;
        self.card = None;
        self.intent = ContextIntent::BrowseFiles;
    }

    /// Synchronously advances the window's active context to browse `workspace`
    /// directly (IDE View or explicit folder/Cloud project navigation).
    pub fn browse_workspace(&mut self, workspace: WorkspaceTarget) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.machine = workspace.machine();
        self.workspace = Some(workspace);
        self.card = None;
        self.intent = ContextIntent::BrowseFiles;
        self.generation
    }

    /// Whether an async completion minted at `generation` is still current.
    pub fn is_current(&self, generation: u64) -> bool {
        self.generation == generation
    }

    /// Whether the active context currently targets Cloud Machine `project_id`.
    pub fn matches_cloud(&self, project_id: &str) -> bool {
        self.hosted_project() == Some(project_id)
    }

    /// Whether the active context currently targets local folder `root`.
    pub fn matches_local(&self, root: &Path) -> bool {
        self.workspace
            .as_ref()
            .and_then(WorkspaceTarget::local_root)
            == Some(root)
    }

    /// Whether the active context currently targets Remote computer `(device_id, folder_id)`.
    pub fn matches_remote(&self, device_id: &str, folder_id: &str) -> bool {
        self.workspace
            .as_ref()
            .is_some_and(|target| target.matches_remote(device_id, folder_id))
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/workbench/unit/po_app/app/active_context.rs"]
mod unit_tests;
