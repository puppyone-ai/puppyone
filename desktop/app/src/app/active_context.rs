//! Window-level authoritative navigation state (`ActiveContext`) shared across
//! ADE View (`WorkspaceView::Agent`) and IDE View (`WorkspaceView::Files`).
//!
//! Architecture (`src/app/ARCHITECTURE.md`):
//! - Single Source of Truth for `(generation, machine, workspace, card, intent)`.
//! - Every user-initiated navigation synchronously advances `generation` on frame 0.
//! - Late async completions (Cloud handshake, history fetch, directory listing)
//!   check `is_current(gen)` / `matches_*`: stale completions populate warm
//!   pools/caches only and never hijack focus, left-sidebar selection, or the
//!   right drawer.
//! - Pure Rust with zero GPUI or I/O dependencies so state transitions are
//!   deterministically unit-tested.
use crate::workspace::machine::MachineId;
use std::path::{Path, PathBuf};

/// The target workspace backing the right Context Drawer / Explorer / Editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) enum WorkspaceTarget {
    Local(PathBuf),
    Cloud(String),
    Remote {
        device_id: String,
        folder_id: String,
    },
}

impl WorkspaceTarget {
    pub fn cloud_project(&self) -> Option<&str> {
        match self {
            Self::Cloud(id) => Some(id.as_str()),
            Self::Local(_) | Self::Remote { .. } => None,
        }
    }

    pub fn local_root(&self) -> Option<&Path> {
        match self {
            Self::Local(path) => Some(path.as_path()),
            Self::Cloud(_) | Self::Remote { .. } => None,
        }
    }

    pub fn remote_target(&self) -> Option<(&str, &str)> {
        match self {
            Self::Remote {
                device_id,
                folder_id,
            } => Some((device_id.as_str(), folder_id.as_str())),
            Self::Local(_) | Self::Cloud(_) => None,
        }
    }

    pub fn machine(&self) -> MachineId {
        match self {
            Self::Local(_) => MachineId::Local,
            Self::Cloud(id) => MachineId::cloud(id.clone()),
            Self::Remote { device_id, .. } => MachineId::remote(device_id.clone()),
        }
    }
}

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
    machine: MachineId,
    workspace: Option<WorkspaceTarget>,
    card: Option<String>,
    intent: ContextIntent,
}

impl Default for ActiveContext {
    fn default() -> Self {
        Self {
            generation: 0,
            machine: MachineId::Local,
            workspace: None,
            card: None,
            intent: ContextIntent::BrowseFiles,
        }
    }
}

impl ActiveContext {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub fn machine(&self) -> &MachineId {
        &self.machine
    }

    pub fn workspace(&self) -> Option<&WorkspaceTarget> {
        self.workspace.as_ref()
    }

    #[allow(dead_code)] // Not wired up yet (or only used by tests).
    pub fn card(&self) -> Option<&str> {
        self.card.as_deref()
    }

    #[allow(dead_code)] // Not wired up yet (or only used by tests).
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

    /// Synchronously advances the window's active context to browse `workspace`
    /// directly (IDE View or explicit folder/Cloud project navigation).
    pub fn browse_workspace(&mut self, workspace: WorkspaceTarget) -> u64 {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.machine = workspace.machine();
        self.workspace = Some(workspace);
        self.intent = ContextIntent::BrowseFiles;
        self.generation
    }

    /// Whether an async completion minted at `generation` is still current.
    #[allow(dead_code)] // Not wired up yet (or only used by tests).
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

    /// Whether the active context currently targets Remote Host `(device_id, folder_id)`.
    pub fn matches_remote(&self, device_id: &str, folder_id: &str) -> bool {
        self.workspace
            .as_ref()
            .and_then(WorkspaceTarget::remote_target)
            == Some((device_id, folder_id))
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/workbench/unit/po_app/app/active_context.rs"]
mod unit_tests;
