//! Workspace entries being dragged (the Explorer's drag payload,
//! `EXPLORER_REFERENCE_DRAG_TYPE`). Its own type so that drop targets outside
//! the Explorer (editor panes, terminals, the Agent composer) can admit it
//! without depending on the shell.
use crate::{theme, ui::appearance::ActiveAppearance, workspace::Workspace};
use gpui::{prelude::*, *};
use std::{cell::Cell, path::PathBuf, rc::Rc, sync::Arc};

#[derive(Clone)]
pub struct ResourceDrag {
    pub single_file: bool,
    /// Workspace-relative paths.
    pub paths: Vec<PathBuf>,
    pub label: SharedString,
    pub workspace: Option<Arc<Workspace>>,
    /// The system draws the drag now (it left the window as files).
    pub native: Rc<Cell<bool>>,
}
impl ResourceDrag {
    pub fn belongs_to(&self, workspace: &Option<Arc<Workspace>>) -> bool {
        self.workspace
            .as_ref()
            .zip(workspace.as_ref())
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
    }
    /// The entries' local paths (`resolveResourceReferences`); `None` for a
    /// workspace without a local root (a Cloud project).
    pub fn local_paths(&self) -> Option<Vec<PathBuf>> {
        let root = self.workspace.as_ref()?.local_root()?;
        Some(self.paths.iter().map(|p| root.join(p)).collect())
    }
    /// The Cloud Machine `project_id` owning this drag, when dragged from a
    /// Cloud workspace; `None` for local folders.
    pub fn cloud_project_id(&self) -> Option<String> {
        let workspace = self.workspace.as_ref()?;
        workspace
            .agent_target()
            .map(|target| target.project)
            .or_else(|| {
                workspace
                    .sandbox_target()
                    .map(|target| target.project_id().to_owned())
            })
    }
    /// Workspace-relative POSIX paths for inline `@path` mentions (works for
    /// both local folders and Cloud workspaces).
    pub fn relative_paths(&self) -> Vec<String> {
        self.paths
            .iter()
            .filter_map(|path| {
                let normalized = path.to_string_lossy().replace('\\', "/");
                let trimmed = normalized.trim_start_matches('/');
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            })
            .collect()
    }
}
impl Render for ResourceDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.palette();
        if self.native.get() {
            return div();
        }
        div()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .bg(t.menu_bg)
            .border_1()
            .border_color(t.border)
            .text_color(t.text)
            .text_size(px(theme::ty().left.content))
            .child(self.label.clone())
    }
}
