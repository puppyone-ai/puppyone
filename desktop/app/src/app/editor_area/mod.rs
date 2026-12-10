//! The editor area (`EditorWorkbench` as the window paints it): one editor
//! host per open document slot, the one in front, a split being resized, a
//! drop being previewed, each tab's focus, and the save notices.
//!
//! [`EditorArea`] is an entity over the window's [`DocumentSession`]: it
//! delivers the runtime's messages to the hosts and the hosts' answers back
//! ([`EditorArea::sync`]), and changes the workbench layout itself (tabs,
//! panes, splits, drops). What the window decides about it — a dialog over
//! it, the Homepage, the appearance — arrives as an [`EditorGate`]; pane
//! menu commands go back to the window ([`EditorEvent`]).
use super::{
    Command,
    editor_start::StartContext,
    editor_workbench::{EditorDrop, EditorResize, InsertTarget},
    explorer::ExplorerSession,
    session::DocumentSession,
};
use crate::documents::ClientMessage;
use crate::file_bench::host::DocumentEditor;
use crate::features::settings::PreferencesStore;
use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    rc::Rc,
};

mod backlinks;
mod notices;
mod sync;
#[cfg(test)]
#[path = "tests.rs"]
mod integration_tests;

/// Where each pane (or split) was painted, by its id.
pub(super) type Painted = Rc<RefCell<HashMap<String, Bounds<Pixels>>>>;

/// What the window holds over the editors.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct EditorGate {
    /// A dialog takes the window (or the Agent workbench has one open).
    pub modal: bool,
    /// The Homepage shows instead of the project.
    pub home: bool,
    pub dark: bool,
    /// The Sub Theme the editors' tokens follow (`tokens::theme_key`).
    pub theme: u64,
}

/// What the editor area asks of the window.
pub(super) enum EditorEvent {
    /// A pane menu command (open in the default app, close the file, …).
    Command(Command),
    /// The runtime was asked for something: the window pumps it now.
    Pump,
    /// Start view tile: open the create-entry naming dialog at project root.
    StartCreate(crate::features::create_new::Entry),
    /// Start view drop box: import dropped OS files into project root.
    DropExternal(Vec<std::path::PathBuf>),
    /// Start view local Agent chip: open right sidebar chat on `runtime_id`.
    LaunchLocalAgent(String),
    /// Cloud start view: a place an Agent can come in from, to open the
    /// Agents dialog on.
    AddAgent(super::cloud_agents_ui::AddTarget),
    /// Quiet no-open-file list: open a recently viewed project file.
    OpenFile(std::path::PathBuf),
}

/// Pending external Finder file drop outside the active local workspace (`WB-21`).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PendingExternalDrop {
    pub path: std::path::PathBuf,
    pub pane: String,
    /// The split card it was released on; `None` opens it in the pane.
    pub split: Option<(
        crate::file_bench::workbench::layout::Direction,
        crate::file_bench::workbench::layout::Placement,
    )>,
}

pub(super) struct EditorArea {
    pub(super) docs: Entity<DocumentSession>,
    pub(super) explorer: Entity<ExplorerSession>,
    pub(super) preferences: Entity<PreferencesStore>,
    /// The window's own focus: it keeps the keyboard while no document does.
    window_focus: FocusHandle,
    /// This window's presence owner (`ownerId`).
    pub(super) owner: String,
    pub(super) weak: WeakEntity<Self>,
    /// A file window: one document, no workspace around it.
    pub(super) file_mode: bool,
    /// Mounted inside a pane that already has its own top header bar
    /// (`inspector-drawer-header`), so headerless mode needs no extra top inset.
    embedded_under_header: bool,
    pub(super) gate: EditorGate,
    /// Context for the empty-project start view (`editor_start.rs`).
    pub(super) start: StartContext,
    /// The front document's host (the active slot's, once it has one).
    pub front: Entity<DocumentEditor>,
    /// Every slot's host, by slot id.
    pub hosts: BTreeMap<u64, Entity<DocumentEditor>>,
    /// A split being resized.
    pub resize: Option<EditorResize>,
    /// A drop being previewed over a pane.
    pub drop: Option<EditorDrop>,
    /// The document showing where a dragged image would be inserted, and
    /// its pane (`insertTargetPaneId`).
    pub(super) insert_target: Option<InsertTarget>,
    /// A drop that failed, until dismissed (`dropFailure`): its message key.
    pub(super) drop_failure: Option<&'static str>,
    /// The slot whose pane is being moved by its handle (`data-move-source`).
    pub(super) moving: Option<u64>,
    /// Each tab's own focus handle, by slot id.
    pub tab_focus: BTreeMap<u64, FocusHandle>,
    /// Each split's handle is a tab stop, by split id.
    pub(super) split_focus: BTreeMap<String, FocusHandle>,
    /// The save failure whose notice the person dismissed
    /// (`useDismissibleNotice`).
    pub dismissed_save_error: Option<String>,
    /// Whether the read-only Cloud conflict comparison dialog is open (`DP-05`).
    pub comparing_conflict: bool,
    /// Pending prompt for a Finder file dropped from outside this workspace (`WB-21`).
    pub pending_external_drop: Option<PendingExternalDrop>,
    /// The slot whose backlinks menu is open (`backlinks.rs`).
    pub(super) backlinks_open: Option<u64>,
    /// Each slot's completed saves as last handed to the backlinks.
    pub(super) saves_seen: HashMap<u64, u64>,
    /// Re-renders once a transient "Saved" status lapses.
    pub saved_refresh: Option<(std::time::Instant, Task<()>)>,
    /// Where each pane and split was painted, in window coordinates: what
    /// a drop or a split resize is measured against.
    pub(super) pane_bounds: Painted,
    pub(super) split_bounds: Painted,
}
impl EventEmitter<EditorEvent> for EditorArea {}

impl EditorArea {
    /// The editor whose pane menu is open, if any.
    pub fn open_pane_menu(&self, cx: &App) -> Option<Entity<DocumentEditor>> {
        self.hosts
            .values()
            .find(|editor| editor.read(cx).pane_menu_open())
            .cloned()
    }
    pub fn new(
        docs: Entity<DocumentSession>,
        explorer: Entity<ExplorerSession>,
        preferences: Entity<PreferencesStore>,
        window_focus: FocusHandle,
        owner: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let front = cx.new(DocumentEditor::new);
        // The front host before the workbench has panes: pane menu commands
        // are the window's, everything else the runtime's.
        cx.subscribe_in(&front, window, |s, _, event: &ClientMessage, window, cx| {
            if let ClientMessage::Action { action } = event {
                if s.docs.read(cx).state().is_none()
                    && let Some(command) = Command::from_protocol(action)
                {
                    cx.emit(EditorEvent::Command(command));
                }
                return;
            }
            let normalized = matches!(event, ClientMessage::NormalizeLineEndings { .. });
            let event = event.clone();
            s.docs.update(cx, |d, _| d.client_for(0, event));
            if normalized {
                s.sync(window, cx);
                cx.emit(EditorEvent::Pump);
            }
            cx.notify();
        })
        .detach();
        // Escape rolls a drag or a split resize back wherever focus is (TS
        // listens on `window` in the capture phase): before any binding.
        let area = cx.weak_entity();
        let own = window.window_handle();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != own || event.keystroke.key != "escape" {
                return;
            }
            let _ = area.update(cx, |s, cx| {
                s.clear_insert(cx);
                s.moving = None;
                if s.drop.take().is_some() {
                    cx.stop_active_drag(window);
                    cx.stop_propagation();
                    cx.notify();
                }
                if s.resize.is_some() {
                    s.end_resize(false, cx);
                    cx.stop_propagation();
                }
            });
        })
        .detach();
        // The presence marks over the panes.
        if let Some(presence) = crate::features::agent_presence::store(cx) {
            cx.observe(&presence, |_, _, cx| cx.notify()).detach();
        }
        cx.observe(&explorer, |_, _, cx| cx.notify()).detach();
        cx.observe(&preferences, |s, _, cx| {
            s.sync_chrome_inset(cx);
            cx.notify();
        })
        .detach();
        let mut hosts = BTreeMap::new();
        hosts.insert(0, front.clone());
        Self {
            docs,
            explorer,
            preferences,
            window_focus,
            owner,
            weak: cx.weak_entity(),
            file_mode: false,
            embedded_under_header: false,
            gate: EditorGate::default(),
            start: StartContext::default(),
            front,
            hosts,
            resize: None,
            drop: None,
            insert_target: None,
            drop_failure: None,
            moving: None,
            tab_focus: Default::default(),
            split_focus: Default::default(),
            dismissed_save_error: None,
            comparing_conflict: false,
            pending_external_drop: None,
            backlinks_open: None,
            saves_seen: HashMap::new(),
            saved_refresh: None,
            pane_bounds: Default::default(),
            split_bounds: Default::default(),
        }
    }
    /// A file window's editors have no workspace around them.
    pub fn set_file_mode(&mut self, file_mode: bool) {
        self.file_mode = file_mode;
    }
    pub fn set_embedded_under_header(&mut self, embedded: bool, cx: &mut Context<Self>) {
        if self.embedded_under_header != embedded {
            self.embedded_under_header = embedded;
            self.sync_chrome_inset(cx);
            cx.notify();
        }
    }
    pub fn set_start_context(&mut self, start: StartContext, cx: &mut Context<Self>) {
        if self.start != start {
            self.start = start;
            cx.notify();
        }
    }
    /// Floating header height over top-row documents when the project window
    /// runs without a Header.
    pub(super) fn chrome_inset(&self, cx: &App) -> f32 {
        if !self.file_mode
            && !self.embedded_under_header
            && self.preferences.read(cx).state.experimental.hidden_header
        {
            crate::theme::HEADER
        } else {
            0.
        }
    }
    /// What the window holds over the editors changed.
    pub fn set_gate(&mut self, gate: EditorGate, window: &mut Window, cx: &mut Context<Self>) {
        if self.gate != gate {
            self.gate = gate;
            self.apply_gate(window, cx);
        }
    }
    /// The window left: a drag or a split resize in flight ends.
    pub fn cancel_gestures(&mut self, cx: &mut Context<Self>) {
        self.clear_insert(cx);
        self.moving = None;
        if self.drop.take().is_some() {
            cx.notify();
        }
        self.end_resize(false, cx);
    }
    /// Standalone files decoded from a legacy encoding remain read-only;
    /// project documents use their separate lossless round-trip policy.
    pub fn read_only(&self, cx: &App) -> bool {
        self.file_mode
            && self
                .docs
                .read(cx)
                .document
                .as_ref()
                .is_some_and(|d| d.encoding != crate::workspace::TextEncoding::Utf8)
    }
    pub fn open_conflict_comparison(&mut self, cx: &mut Context<Self>) {
        if self.docs.read(cx).cloud_conflict() && !self.comparing_conflict {
            self.comparing_conflict = true;
            cx.notify();
        }
    }
    pub fn close_conflict_comparison(&mut self, cx: &mut Context<Self>) {
        if self.comparing_conflict {
            self.comparing_conflict = false;
            cx.notify();
        }
    }
    pub fn dismiss_external_drop(&mut self, cx: &mut Context<Self>) {
        if self.pending_external_drop.take().is_some() {
            cx.notify();
        }
    }
    /// `WB-21` choice 1: copy the dropped external file into the workspace root and open it.
    pub fn confirm_external_drop_copy_to_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drop) = self.pending_external_drop.take() else {
            return;
        };
        let Some(ws) = self.docs.read(cx).workspace.clone() else {
            cx.notify();
            return;
        };
        match ws.import_external(&drop.path, std::path::Path::new("")) {
            Ok(imported) => {
                let listing = ws.list(std::path::Path::new("")).ok();
                self.explorer.update(cx, |e, cx| {
                    e.entry_created(std::path::Path::new(""), listing, &imported, cx);
                });
                self.docs.update(cx, |d, _| {
                    d.open_dropped(imported, &drop.pane, drop.split);
                });
                self.sync(window, cx);
                cx.emit(EditorEvent::Pump);
            }
            // `workspace.drag.exportFailed`: the drop could not be completed.
            Err(_) => self.drop_failure = Some("workspace.drag.exportFailed"),
        }
        cx.notify();
    }
    /// `WB-21` choice 2: open the dropped external file in a standalone File Window.
    pub fn confirm_external_drop_open_file_window(&mut self, cx: &mut Context<Self>) {
        let Some(drop) = self.pending_external_drop.take() else {
            return;
        };
        let docs = self.docs.downgrade();
        let area = self.weak.clone();
        cx.defer(move |cx| {
            if let Err(err) = super::windows::open_file(drop.path, cx) {
                let _ = docs.update(cx, |d, _| d.error = Some(err.to_string()));
                let _ = area.update(cx, |_, cx| cx.emit(EditorEvent::Pump));
            }
        });
        cx.notify();
    }
    /// `slot`'s host, once its document has one.
    pub fn host(&self, slot: u64) -> Option<&Entity<DocumentEditor>> {
        self.hosts.get(&slot)
    }
    /// Back / Forward: the project's previous or next document opens where
    /// it was left. Where the document shown now is left is sampled first,
    /// so going the other way returns to it. Whether one was asked for.
    pub fn navigate_history(
        &mut self,
        direction: crate::file_bench::workbench::history::Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.file_mode || self.gate.modal || self.gate.home {
            return false;
        }
        self.sample_view_states(cx);
        let before = self.history_available(cx);
        let asked = self.docs.update(cx, |d, _| {
            let wake = d.wake().clone();
            d.go_history(direction, &wake)
        });
        if asked {
            self.sync(window, cx);
        } else if self.history_available(cx) != before {
            cx.notify();
        }
        asked
    }
    /// Whether the active project has a document to go back / forward to.
    pub fn history_available(&self, cx: &App) -> (bool, bool) {
        use crate::file_bench::workbench::history::Direction;
        let docs = self.docs.read(cx);
        (
            !self.file_mode && docs.can_go_history(Direction::Back),
            !self.file_mode && docs.can_go_history(Direction::Forward),
        )
    }
}

impl Render for EditorArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A drop preview outlives no drag.
        let gesture = self.drop.is_some() || self.insert_target.is_some() || self.moving.is_some();
        if gesture && !cx.has_active_drag() {
            cx.defer_in(window, |s, _, cx| {
                if !cx.has_active_drag() {
                    s.clear_insert(cx);
                    if s.moving.take().is_some() {
                        cx.notify();
                    }
                    if s.drop.take().is_some() {
                        cx.notify();
                    }
                }
            });
        }
        let t = cx.palette();
        // A project with no open document shows the quiet editor canvas.
        let mut canvas = div().relative().size_full().bg(t.canvas);
        let root = self
            .docs
            .read(cx)
            .state()
            .map(|state| state.layout.root.clone());
        if let Some(root) = root {
            let splits = root.splits();
            self.split_focus
                .retain(|id, _| splits.contains(&id.as_str()));
            for split in splits {
                if !self.split_focus.contains_key(split) {
                    let focus = cx.focus_handle().tab_stop(true);
                    self.split_focus.insert(split.to_owned(), focus);
                }
            }
            let whole = crate::geometry::Rect::new(0., 0., 1., 1.);
            canvas = canvas.child(self.editor_node(&root, whole, window, cx));
        } else if self.docs.read(cx).opened().is_some() {
            canvas = canvas.child(div().absolute().size_full().child(self.front.clone()));
        } else if self.docs.read(cx).loading_active_pane().is_some() {
            canvas = canvas.child(
                div()
                    .id("editor-area-loading")
                    .debug_selector(|| "editor-area-loading".into())
                    .role(Role::Status)
                    .aria_label(crate::localization::t("editor.loadingFile"))
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        crate::ui::loading::LoadingMark::new("editor-area-loading-mark")
                            .area()
                            .size(crate::ui::loading::LoaderSize::Md)
                            .tone(crate::ui::loading::Tone::Neutral),
                    ),
            );
        }
        // A split resize follows the pointer wherever it goes.
        if self.resize.is_some() {
            let area = self.weak.clone();
            canvas = canvas.child(
                gpui::canvas(
                    |_, _, _| {},
                    move |_, _, window, _| {
                        let moved = area.clone();
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture {
                                let _ = moved.update(cx, |s, cx| s.move_resize(e.position, cx));
                            }
                        });
                        let released = area.clone();
                        window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                                let _ = released.update(cx, |s, cx| {
                                    s.move_resize(e.position, cx);
                                    s.end_resize(true, cx);
                                });
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            );
        }
        if let Some(dialog) = self.conflict_comparison_dialog(cx) {
            canvas = canvas.child(dialog);
        }
        if let Some(dialog) = self.external_drop_dialog(cx) {
            canvas = canvas.child(dialog);
        }
        canvas
    }
}
use crate::ui::appearance::ActiveAppearance as _;
