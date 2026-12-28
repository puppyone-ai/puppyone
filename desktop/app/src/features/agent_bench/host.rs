//! What the shell hands the workbench (`AuxiliaryWorkbenchPanel`'s
//! `renderLauncher`, and the contributions' `prepare` for a saved tab). The
//! workbench owns the topology and hosts items; it never names the Agent
//! chat, the terminal or the hosted Agent. The shell's launcher creates
//! their items and places them with [`super::AgentBench::place`].
use super::{AgentBenchItem, Id, RetainedItem};
use gpui::{AnyElement, App, Rgba, Window};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

/// Where a launcher is shown (`WorkbenchLauncherContext`) and what the
/// project still admits (`ProjectWorkbenchStore.canCreate`).
#[derive(Clone, Debug)]
pub struct LauncherContext {
    pub skin: std::sync::Arc<crate::features::ui_templates::Skin>,
    pub group: Id,
    /// The launcher tab; `None` when the empty workbench shows the launcher
    /// without a tab.
    pub tab: Option<Id>,
    /// The project root bound to this launcher tab (in global-tabs mode, tabs
    /// from different local projects can coexist side-by-side).
    pub root: Option<PathBuf>,
    pub width: f32,
    pub can_chat: bool,
    pub can_terminal: bool,
    /// The tab belongs to the window's global tabs (Puppy Two's sidebar
    /// rows), whose new chats pick their own folder.
    pub global: bool,
    /// Whether the workbench is running in ADE View (`WorkspaceView::Agent`),
    /// including while showing an isolated hosted Cloud project container.
    pub ade_view: bool,
}

/// What the workbench shows after a change. The host hears it once the
/// change's update has finished, never from inside a call it made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentBenchView {
    pub root: Option<PathBuf>,
    /// The window's open projects (the Agent engine authorizes their roots).
    pub roots: Vec<PathBuf>,
    /// The resources the shown project's chats have open.
    pub open_chats: Vec<String>,
}

/// A contribution's `retryCreation`.
pub type CreationRetry = Rc<dyn Fn(&mut Window, &mut App)>;

/// Contribution-neutral descriptor of a clicked historical conversation card
/// whose underlying target (e.g. a cold Cloud Machine) is still connecting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingCard {
    pub root: PathBuf,
    pub title: String,
}

/// The shell's part of the workbench.
pub trait AgentBenchHost {
    /// Read the location from this pane's bound session, never the file browser.
    fn pane_location(&self, _tab: Id, _cx: &App) -> Option<PaneLocation> {
        None
    }

    fn composing(&self, _window: &mut Window, _cx: &mut App) -> bool {
        false
    }

    /// A launcher tab's content (`renderLauncher(context)`).
    fn launcher(&self, context: LauncherContext, window: &mut Window, cx: &mut App) -> AnyElement;
    /// Optional pending-conversation view shown while a clicked card's target
    /// is connecting, so a historical thread never falls back to a blank launcher.
    fn pending_view(
        &self,
        _pending: &PendingCard,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        None
    }
    /// Move keyboard focus into the launcher of `(group, tab)` (e.g. its hero prompt input).
    fn focus_launcher(&self, _group: Id, _tab: Option<Id>, _window: &mut Window, _cx: &mut App) {}
    /// A launcher tab's own title while it shows something other than the
    /// launcher (History), and its mark in `color`.
    fn launcher_title(&self, tab: Id, cx: &App) -> Option<String>;
    /// The session library's display name, if this chat is already bound.
    fn chat_title(&self, _tab: Id, _cx: &App) -> Option<String> {
        None
    }
    fn launcher_mark(&self, tab: Id, color: Rgba, cx: &App) -> Option<AnyElement>;
    /// Optional trailing action in an unstarted launcher pane's top bar
    /// (e.g. `Switch to terminal` in ADE View).
    fn launcher_bar_action(
        &self,
        _group: Id,
        _tab: Id,
        _can_terminal: bool,
        _cx: &App,
    ) -> Option<AnyElement> {
        None
    }
    /// The product mark of the Agent a new chat's prompt starts on.
    fn draft_icon_key(&self, _tab: Id, _cx: &App) -> Option<String> {
        None
    }
    /// The item a saved tab of `root` reopens as (`restore*`).
    fn reopen(
        &self,
        root: &Path,
        tab: Id,
        item: &RetainedItem,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Rc<dyn AgentBenchItem>, String>;
    /// After every workbench change.
    fn changed(&self, view: AgentBenchView, cx: &mut App);
    /// `tab` left its project.
    fn tab_removed(&self, tab: Id, cx: &mut App);
    /// The window's projects closed.
    fn shutdown(&self, cx: &mut App);
}

/// Display segments belong to the target OS. The unabridged value, when
/// supplied by that computer, is reserved for Copy path.
#[derive(Clone, PartialEq)]
pub struct PaneLocation {
    pub identity: crate::ui::components::ComputerIdentity,
    pub machine: String,
    pub segments: Vec<String>,
    pub path: Option<String>,
    /// Pressing it shows this computer on the right.
    pub opens: bool,
}
