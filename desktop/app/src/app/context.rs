//! First-class Context core auxiliaries owned by the window (`Shell`) alongside
//! `WindowSession`, `ExplorerPane`, and `EditorArea`.
//!
//! Outer layout shells (`FilesRightShell`, `ContextDrawer`, `WindowChrome`,
//! `HeaderCoachmarks`) borrow [`ContextHandles`] without owning any Context
//! kernel entity.
use super::{editor_area::EditorArea, explorer::Explorer, session::DocumentSession};
use crate::features::{
    screen::MachineScreen,
    computers::ComputerTools,
    settings::GitSidebarLayout,
    source_control::{CloudHistory, SourceControl},
};
use gpui::*;
use std::path::PathBuf;

/// Window-owned Context auxiliary kernels: Git source control, hosted Cloud
/// version history, and remote computer tools.
pub(super) struct ContextTools {
    pub source_control: Entity<SourceControl>,
    pub cloud_history: Entity<CloudHistory>,
    pub computer_tools: Entity<ComputerTools>,
}

impl ContextTools {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let source_control = cx.new(|cx| SourceControl::new(window, cx));
        let cloud_history = cx.new(CloudHistory::new);
        let computer_tools = cx.new(|cx| ComputerTools::new(window, cx));
        Self {
            source_control,
            cloud_history,
            computer_tools,
        }
    }

    /// Applies Git presentation and icon-theme preferences across Context tools.
    pub fn apply_preferences(&self, layout: GitSidebarLayout, icons: String, cx: &mut App) {
        let history_icons = icons.clone();
        self.cloud_history
            .update(cx, |h, cx| h.set_icon_theme(history_icons, cx));
        self.source_control
            .update(cx, |s, cx| s.set_presentation(layout, icons, cx));
    }

    /// Binds local Git source control to `root`.
    pub fn set_local_root(&self, root: PathBuf, cx: &mut App) {
        self.source_control
            .update(cx, |s, cx| s.set_workspace(root, cx));
    }

    /// Borrows all first-class Context kernel handles for an outer layout shell.
    pub fn handles(
        &self,
        explorer: Entity<Explorer>,
        editor: Entity<EditorArea>,
        docs: Entity<DocumentSession>,
        machine_screen: Entity<MachineScreen>,
    ) -> ContextHandles {
        ContextHandles {
            explorer,
            editor,
            docs,
            machine_screen,
            source_control: self.source_control.clone(),
            cloud_history: self.cloud_history.clone(),
            computer_tools: self.computer_tools.clone(),
        }
    }
}

/// Borrowed handles to the window's first-class Context core, passed into
/// outer layout shells (`FilesRightShell`, `ContextDrawer`) that place Context
/// surfaces without owning their lifecycle.
#[derive(Clone)]
pub(super) struct ContextHandles {
    pub explorer: Entity<Explorer>,
    pub editor: Entity<EditorArea>,
    pub docs: Entity<DocumentSession>,
    pub machine_screen: Entity<MachineScreen>,
    pub source_control: Entity<SourceControl>,
    pub cloud_history: Entity<CloudHistory>,
    pub computer_tools: Entity<ComputerTools>,
}
