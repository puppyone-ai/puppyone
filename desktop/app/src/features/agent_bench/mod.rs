//! `AuxiliaryWorkbench`: the right sidebar's tabbed, splittable
//! workbench (`AuxiliaryWorkbenchPanel` over `ProjectWorkbenchStore`). It
//! owns the topology (groups, tabs, splits), the header chrome and the saved
//! state; each tab's content is a contribution's [`AgentBenchItem`]. The
//! launcher and the items it creates come from the shell's
//! [`AgentBenchHost`]; nothing here names a contribution.
mod admission;
mod close_dialog;
mod drag;
mod header;
mod header_layout;
mod host;
#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/integration/po_app/agent_bench/tests.rs"]
mod integration_tests;
mod item;
#[cfg(feature = "dev-capture")]
mod lab;
mod layout;
mod menus;
mod pane;
mod pane_content;
mod persistence;
mod store;
mod template;
mod view;
pub use host::{
    AgentBenchHost, AgentBenchView, CreationRetry, LauncherContext, PaneLocation, PendingCard,
};
pub use item::{
    AgentBenchItem, CardActivity, CloseCopy, CloseDecision, ItemKind, ItemSnapshot, ItemStatus,
};
#[cfg(feature = "dev-capture")]
pub use lab::LabTabs;
pub use layout::Id;
pub use pane::{CardDrag, MAX_PANES, PaneDrag, SHELL_MARK};
pub use persistence::RetainedItem;
pub use store::GlobalTab;

use crate::platform::ui_state_store::{self, ResultEvent};
use crate::theme;
use crate::theme::visuals;
use crate::ui::{
    appearance::ActiveAppearance,
    components::{Button, ButtonVariant, ResizeHandle},
};
use crate::{theme::Theme, wake::Wake};
use drag::DropIntent;
pub use drag::Edge;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
pub use layout::{Axis, PaneTree};
use layout::{Layout, Node};
use persistence::StoredProject;
use std::{collections::HashMap, path::PathBuf, rc::Rc, sync::mpsc};

enum Content {
    Launcher,
    Retained(RetainedItem),
    /// A contribution's item, and what keeps the AgentBench watching it.
    Item {
        item: Rc<dyn AgentBenchItem>,
        _watch: Subscription,
    },
}
impl Content {
    fn item(&self) -> Option<&dyn AgentBenchItem> {
        match self {
            Self::Item { item, .. } => Some(item.as_ref()),
            _ => None,
        }
    }
    fn busy(&self, cx: &App) -> bool {
        self.item().is_some_and(|item| item.snapshot(cx).running)
    }
    /// The contribution this tab counts against.
    fn kind(&self) -> Option<ItemKind> {
        match self {
            Self::Item { item, .. } => Some(item.kind()),
            Self::Retained(item) => item.kind(),
            Self::Launcher => None,
        }
    }
    /// `minimumSize` of the tab (a launcher's is a chat's).
    fn minimum_size(&self) -> (f32, f32) {
        self.kind().unwrap_or(ItemKind::Chat).minimum_size()
    }
    /// `AuxiliaryWorkbenchItemSnapshot.detail` for the overflow menu.
    fn detail(&self, cx: &App) -> Option<String> {
        self.item().and_then(|item| item.snapshot(cx).detail)
    }
    fn title(&self, cx: &App) -> String {
        match self {
            Self::Launcher => crate::localization::t("workspace.workbench.newTab").into(),
            Self::Retained(item) => item.title(),
            Self::Item { item, .. } => item.snapshot(cx).title,
        }
    }
}
#[derive(Default)]
struct Project {
    preparing: admission::Preparations,
    layout: Layout,
    content: HashMap<Id, Content>,
    /// Per-tab project root ownership used when the AgentBench runs as a global
    /// cross-project temporary tab bar (`global_tabs == true`).
    tab_roots: HashMap<Id, PathBuf>,
    loading: bool,
    /// Sidebar opened while saved state was still loading: create a fresh
    /// `New tab` once loading settles if the project has zero saved tabs.
    ensure_tab_on_load: bool,
    saved: Option<blake3::Hash>,
    storage_error: Option<String>,
}

/// Synthetic container key in `AgentBench::projects` for the window-level
/// temporary tab bar when `global_tabs` is enabled.
const GLOBAL_TAB_STORE_KEY: &str = "__puppytwo_global_tabs__";

fn global_tab_store_key() -> PathBuf {
    PathBuf::from(GLOBAL_TAB_STORE_KEY)
}
#[derive(Clone)]
struct DragTab {
    root: PathBuf,
    tab: Id,
    title: String,
    /// Where the pointer held the tab; the preview sits 18px before and
    /// 12px below the pointer (`moveWorkbenchTabMovePreview`).
    grab: Point<Pixels>,
}
impl Render for DragTab {
    /// `.desktop-terminal-tab-move-preview`: a quiet pill under the pointer.
    /// Its fill is `color-mix(var(--po-surface) 94%)`, and `--po-surface` is
    /// not a theme token, so the product paints only border and text; the
    /// popover shadow is dropped because GPUI would draw it under the
    /// transparent body instead of only outside it.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.palette();
        let m = theme::ty();
        div()
            .ml(self.grab.x - px(18.))
            .mt(self.grab.y + px(12.))
            .max_w(px(220.))
            .px(px(visuals::spacing().content))
            .py(px(visuals::spacing().inline))
            .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
            .border_1()
            .border_color(theme::alpha(t.border, 0.8))
            .opacity(0.94)
            .text_size(px(m.header.content))
            .line_height(px(m.header.line_height))
            .text_color(t.text)
            .truncate()
            .child(self.title.clone())
    }
}
/// Inline window-top-bar chrome rendered inside a top-edge group header when
/// the AgentBench owns Row 1 (`y = 0..40`) on a headerless main canvas.
#[derive(Default)]
pub struct WindowTopChrome {
    /// Whether the AgentBench sits directly at the window's top edge (`y = 0`).
    pub window_top: bool,
    /// Optional leading chrome before the top-left group's tabs (traffic-light
    /// inset + expand-sidebar toggle while the left sidebar is collapsed).
    pub leading: Option<AnyElement>,
    /// Optional trailing chrome after the top-right group's tabs (Windows /
    /// Linux CSD window caption buttons while the right drawer is closed).
    pub trailing: Option<AnyElement>,
}

/// Supplies [`WindowTopChrome`] when the AgentBench is mounted on a headerless
/// main canvas.
pub type TopChromeProvider = Rc<dyn Fn(f32, &mut Window, &mut App) -> WindowTopChrome>;

/// Requests the workbench's items make of the window (routed by the shell):
/// each opens something the workbench does not own.
#[derive(Clone, Debug)]
#[allow(clippy::enum_variant_names)]
pub enum AgentBenchEvent {
    /// The specific, still-present local terminal requested a sibling.
    NewTerminalBeside(Id),
    OpenModelConnections,
    /// A chat asked for the account (`onOpenAccount`).
    OpenAccount,
    /// The computer named beside the shown chat's title was pressed.
    ShowComputer,
    /// A chat opened `path` of the project at `root` (`onOpenFile`).
    OpenAgentFile {
        root: PathBuf,
        path: String,
    },
    /// A chat opened a web URL (`onOpenUrl`), e.g. in the Right Sidebar Browser.
    OpenAgentUrl(String),
    /// The user closed the last remaining tab in the active project, leaving
    /// the workbench empty so the right sidebar can collapse cleanly.
    ClosedLastTab,
    /// In global-tabs mode, switching to a temporary tab belonging to another
    /// local project asks the shell to quietly sync its active workspace root.
    ActiveProjectChanged(PathBuf),
    /// Pane `tab`, dragged by its grip, dropped on pane `target`'s `edge`.
    PaneDropped {
        tab: Id,
        target: Id,
        edge: Edge,
    },
    /// Sidebar card `card` dropped on pane `target`'s `edge`: its panes
    /// join there.
    CardDropped {
        card: String,
        target: Id,
        edge: Edge,
    },
    /// A new chat on pane `tab`'s `edge`: its right (side by side) or its
    /// bottom (one above the other).
    Split {
        tab: Id,
        edge: Edge,
    },
    /// Pane `tab` closes.
    Close(Id),
    /// The source pane submitted a user message, possibly before focus moved.
    ChatSubmitted(Id),
    /// Tab `tab` of the global container is gone.
    GlobalTabClosed(Id),
    /// The global container's panes were resized (a divider let go).
    GlobalPanesResized,
    /// Send a linked conversation's draft as a new personal conversation.
    PrivateCloudChat {
        source: WeakEntity<crate::features::chat_session::UnifiedChatConversation>,
    },
    /// Start a fresh task on the Cloud Computer at `root`, seeded from an
    /// existing teammate task.
    ForkCloudTask {
        root: PathBuf,
        title: String,
        owner_name: Option<String>,
    },
    /// A Cloud conversation signaled an explicit compute intent (debounced
    /// typing or prompt submission) so the shell can silently wake the Cloud
    /// sandbox/workspace without blocking the chat canvas.
    CloudComputeIntent {
        root: PathBuf,
        submit: bool,
    },
}
impl EventEmitter<AgentBenchEvent> for AgentBench {}
pub struct AgentBench {
    skin: std::sync::Arc<crate::features::ui_templates::Skin>,
    skin_retry: bool,
    pending_skin: Option<std::sync::Arc<crate::features::ui_templates::Skin>>,
    projects: HashMap<PathBuf, Project>,
    root: Option<PathBuf>,
    /// Window-level temporary tab bar mode (decoupled from left-sidebar
    /// project selection so tabs from multiple projects coexist side-by-side).
    global_tabs: bool,
    /// Fallback local project root for new blank tabs in `global_tabs` mode.
    default_root: Option<PathBuf>,
    /// Last active project root emitted via `ActiveProjectChanged`.
    last_active_project: Option<PathBuf>,
    /// The shell's launcher and the contributions behind it.
    host: Option<Rc<dyn AgentBenchHost>>,
    confirm: Option<Id>,
    /// Close dialog keyboard state: focused action (0 Cancel, 1 confirm),
    /// whether it was reached by keyboard, and a pending initial focus.
    close_focus: FocusHandle,
    close_choice: usize,
    close_keyboard: bool,
    close_focus_pending: bool,
    bounds: HashMap<Id, Bounds<Pixels>>,
    drag_split: Option<(Id, Axis, Bounds<Pixels>)>,
    overflow: Option<Id>,
    /// The open tab or launcher context menu.
    context_menu: Option<menus::ContextMenu>,
    copied_chat: Option<(String, Task<()>)>,
    wake: Wake,
    store_tx: mpsc::SyncSender<ResultEvent>,
    store_rx: mpsc::Receiver<ResultEvent>,
    header_focus: HashMap<(PathBuf, Id), FocusHandle>,
    /// Rendered tab window per group (`preferredVisibleSessionIds`).
    header_windows: HashMap<(PathBuf, Id), Vec<Id>>,
    /// Each group header's layout motion, and whether a frame is scheduled.
    header_motion: HashMap<(PathBuf, Id), header_layout::Motion>,
    motion_frame: bool,
    /// Hidden items of each group's header (its overflow menu).
    overflow_hidden: HashMap<Id, Vec<Id>>,
    /// The tab being dragged and where releasing it would put it.
    dragging: Option<Id>,
    /// The pane a dragged pane or card is over, the edge it would split
    /// off, and whether both halves would keep their minimum size.
    pane_drop: Option<(Id, Edge, bool)>,
    drop_intent: Option<DropIntent>,
    /// `creationFailure`: an item a launcher tab could not become.
    creation_failure: Option<CreationFailure>,
    /// The close dialog refuses (an unconfirmed Cloud submission).
    close_reason: CloseDecision,
    /// Tabs whose item is being released.
    closing: std::collections::HashSet<(PathBuf, Id)>,
    /// What the host last heard (it hears only changes).
    shown: AgentBenchView,
    /// `active`: the sidebar shows the workbench (open, on its surface).
    /// Hidden items keep their content but are neither presented nor a
    /// command target.
    content_visible: bool,
    /// Optional window-top-bar chrome provider when mounted at `y = 0` on a
    /// headerless main canvas.
    top_chrome: Option<TopChromeProvider>,
    /// Clicked historical card awaiting its target runtime (rendered via
    /// `AgentBenchHost::pending_view` instead of an empty void or blank launcher).
    pending_card: Option<PendingCard>,
    /// Suppresses `ClosedLastTab` while `Sessions` quietly retires an untouched
    /// draft during an atomic card transition.
    suppress_closed_last: bool,
}
/// `AuxiliaryWorkbenchCreationFailure`: the tab, the item it was to be
/// (`label`) and the contribution's retry (`retryCreation`).
struct CreationFailure {
    /// The project it happened in: it shows and retries only there.
    root: PathBuf,
    tab: Id,
    message: String,
    retry: Option<CreationRetry>,
}
impl AgentBench {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (wake, rx) = Wake::channel();
        let (store_tx, store_rx) = mpsc::sync_channel(64);
        cx.spawn_in(window, async move |this, cx| {
            while rx.recv().await.is_ok() {
                if this
                    .update_in(cx, |s, _, cx| s.restore_results(cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        // Saving and the items' presentation follow every change, after
        // the update that made it.
        cx.defer_in(window, |_, window, cx| {
            let this = cx.entity();
            cx.observe_in(&this, window, |s, _, window, cx| s.changed(window, cx))
                .detach();
        });
        Self {
            skin: crate::features::ui_templates::official(),
            skin_retry: false,
            pending_skin: None,
            wake,
            store_tx,
            store_rx,
            projects: HashMap::new(),
            root: None,
            global_tabs: false,
            default_root: None,
            last_active_project: None,
            host: None,
            confirm: None,
            close_focus: cx.focus_handle(),
            close_choice: 0,
            close_keyboard: false,
            close_focus_pending: false,
            bounds: HashMap::new(),
            drag_split: None,
            overflow: None,
            context_menu: None,
            copied_chat: None,
            header_focus: HashMap::new(),
            header_windows: HashMap::new(),
            header_motion: HashMap::new(),
            motion_frame: false,
            overflow_hidden: HashMap::new(),
            dragging: None,
            pane_drop: None,
            drop_intent: None,
            creation_failure: None,
            close_reason: CloseDecision::Close,
            closing: Default::default(),
            shown: AgentBenchView::default(),
            content_visible: true,
            top_chrome: None,
            pending_card: None,
            suppress_closed_last: false,
        }
    }
    /// Enables or disables global cross-project temporary tabs (unbound from
    /// per-project sidebar selection).
    pub fn set_global_tabs(&mut self, enabled: bool) {
        self.global_tabs = enabled;
    }
    /// Whether this workbench runs as a global cross-project temporary tab bar.
    pub fn is_global_tabs(&self) -> bool {
        self.global_tabs
    }
    pub(crate) fn is_showing_global(&self) -> bool {
        self.global_tabs && self.root.as_deref() == Some(std::path::Path::new(GLOBAL_TAB_STORE_KEY))
    }
    /// Sets (or clears, e.g. in File Mode) the window-top-bar chrome provider
    /// for Row-1 header integration on a headerless main canvas.
    pub fn set_top_chrome(&mut self, provider: Option<TopChromeProvider>, cx: &mut Context<Self>) {
        self.top_chrome = provider;
        cx.notify();
    }
    /// Whether the active project currently renders its own Row-1 header bar
    /// (global ADE pane bar — including while showing a pending Cloud card — or
    /// any group holding tabs). Must stay aligned with `view.rs`'s `show_header`
    /// so `seam::agent_main_pane` never stacks a duplicate top bar above it.
    pub fn has_top_header(&self) -> bool {
        self.project().is_some_and(|p| {
            !p.loading
                && (self.is_showing_global()
                    || p.layout.groups.values().any(|g| !g.tabs.is_empty()))
        })
    }
    #[cfg(test)]
    pub fn content_visible(&self) -> bool {
        self.content_visible
    }
    /// The sidebar showed or hid the workbench.
    pub fn set_content_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if !visible {
            self.context_menu = None;
            self.overflow = None;
            self.confirm = None;
            for project in self.projects.values_mut() {
                project.ensure_tab_on_load = false;
            }
        }
        if self.content_visible != visible {
            self.content_visible = visible;
            cx.notify();
        }
    }
    /// The shell's launcher and contributions.
    pub fn set_host(&mut self, host: Rc<dyn AgentBenchHost>) {
        self.host = Some(host);
    }
    /// Move keyboard focus into the active tab's composer (or active launcher's
    /// hero composer) so opening the sidebar or adding a tab is ready to type.
    pub fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.project() else {
            return;
        };
        let group = p.layout.active_group;
        let active_tab = p.layout.groups.get(&group).and_then(|g| g.active);
        let active = active_tab.and_then(|tab| p.content.get(&tab));
        match active {
            Some(Content::Item { item, .. }) => {
                let item = item.clone();
                item.focus(window, cx);
            }
            Some(Content::Launcher) => {
                if let Some(host) = self.host.clone() {
                    host.focus_launcher(group, active_tab, window, cx);
                }
            }
            Some(Content::Retained(_)) | None => {}
        }
    }
    /// A tab's title: a launcher showing something else (History) takes
    /// the host's.
    fn tab_title(&self, tab: Id, content: &Content, cx: &App) -> String {
        if matches!(content, Content::Launcher)
            && let Some(title) = self.host.as_ref().and_then(|h| h.launcher_title(tab, cx))
        {
            return title;
        }
        self.chat_title(tab, content, cx)
            .unwrap_or_else(|| content.title(cx))
    }

    fn chat_title(&self, tab: Id, content: &Content, cx: &App) -> Option<String> {
        if content.kind() != Some(ItemKind::Chat) {
            return None;
        }
        self.host.as_ref()?.chat_title(tab, cx)
    }
    /// After every change: the saved state, then which items are shown.
    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.persist(cx);
        self.apply_pending_skin(window, cx);
        self.sync_presentation(window, cx);
        let active_project = self.root().cloned();
        let roots = self.open_roots();
        let view = AgentBenchView {
            root: active_project.clone(),
            roots,
            open_chats: self.open_resources(ItemKind::Chat, cx),
        };
        if view != self.shown {
            self.shown = view.clone();
            if let Some(host) = self.host.clone() {
                host.changed(view, cx);
            }
        }
        if self.is_showing_global() && active_project != self.last_active_project {
            self.last_active_project = active_project.clone();
            if let Some(next_root) = active_project {
                cx.emit(AgentBenchEvent::ActiveProjectChanged(next_root));
            }
        }
        // A confirmation is for the current decision, not a standing request
        // to remove this tab once a run ends or a missing receipt arrives.
        if let Some(tab) = self.confirm
            && !self.close_prompt_current(tab, cx)
        {
            self.dismiss_close(cx);
        }
        if std::mem::take(&mut self.close_focus_pending) && self.confirm.is_some() {
            self.close_focus.focus(window, cx);
        } else if self.confirm.is_none()
            && self.content_visible
            && self.close_focus.contains_focused(window, cx)
        {
            self.focus_active(window, cx);
        }
    }
    /// `presented` (the shown tab of its group) and `commandTarget` (that
    /// tab in the active group) for every item; other projects' items, and
    /// every item while the sidebar hides the workbench, are hidden.
    fn sync_presentation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.root.clone().filter(|_| self.content_visible);
        let mut updates = Vec::new();
        for (root, project) in &self.projects {
            for (tab, content) in &project.content {
                let Content::Item { item, .. } = content else {
                    continue;
                };
                let group = project
                    .layout
                    .groups
                    .iter()
                    .find(|(_, g)| g.tabs.contains(tab));
                let presented = current.as_ref() == Some(root)
                    && group.is_some_and(|(_, g)| g.active == Some(*tab));
                let command_target =
                    presented && group.is_some_and(|(id, _)| *id == project.layout.active_group);
                updates.push((item.clone(), presented, command_target));
            }
        }
        // Expose only aggregates from visible chats on the same card. No payloads or paths.
        let mut counts = CardActivity::default();
        if updates
            .iter()
            .any(|(item, shown, _)| *shown && item.kind() == ItemKind::Panel)
        {
            for (item, shown, _) in &updates {
                if *shown && item.kind() == ItemKind::Chat {
                    let snapshot = item.snapshot(cx);
                    counts.observe(snapshot.running, snapshot.waiting);
                }
            }
        }
        for (item, presented, command_target) in updates {
            if presented && item.kind() == ItemKind::Panel {
                item.set_card_activity(counts, cx);
            }
            if presented {
                item.set_skin(self.active_skin(), cx);
            }
            item.set_presentation(presented, command_target, window, cx);
        }
    }
    /// The tab's content over `item`, watched.
    fn content(&mut self, item: Rc<dyn AgentBenchItem>, cx: &mut Context<Self>) -> Content {
        let subscription = item.watch(cx);
        Content::Item {
            item,
            _watch: subscription,
        }
    }
    fn project(&self) -> Option<&Project> {
        self.root.as_ref().and_then(|r| self.projects.get(r))
    }
    fn project_mut(&mut self) -> Option<&mut Project> {
        self.root.as_ref().and_then(|r| self.projects.get_mut(r))
    }
}

impl AgentBench {
    pub(crate) fn request_terminal_beside(&mut self, view: EntityId, cx: &mut Context<Self>) {
        if !self.is_showing_global() {
            return;
        }
        let Some(project) = self.project() else {
            return;
        };
        for group in project.layout.groups.values() {
            let Some(tab) = group.active else { continue };
            if let Some(Content::Item { item, .. }) = project.content.get(&tab)
                && item.kind() == ItemKind::Terminal
                && item.view().entity_id() == view
            {
                cx.emit(AgentBenchEvent::NewTerminalBeside(tab));
                break;
            }
        }
    }
}
