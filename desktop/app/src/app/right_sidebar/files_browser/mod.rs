//! Finder-style 3-view file browser (`Icons` Grid, `List`, `Outline` Tree)
//! mounted inside the ADE View right-sidebar [`ContextDrawer`](super::context_drawer::ContextDrawer)
//! (`ade-drawer-cleanup/v3.1.html`, with low-frequency view switching tucked
//! into `···` and `Settings`).
//!
//! Architecture:
//! - Borrows the window's single first-class `Explorer` / `ExplorerSession`
//!   (zero duplicated directory listings, visibility filters, or watchers).
//! - Persists the chosen view (`AdeFilesView`: `Grid` | `List` | `Tree`) in
//!   `PreferencesStore` so reopening or relaunching restores the user's choice.
//! - Reuses `Entity<Explorer>` directly in `Outline` (`Tree`) mode with zero
//!   code duplication.
//! - Emits [`FilesBrowserEvent::OpenFile`] when a file is clicked in `Grid` or
//!   `List` mode so `ContextDrawer` drills cleanly into `Surface::Preview`.
mod breadcrumbs;
mod empty_state;
mod items;
mod reflow;
mod views;

pub(in crate::app) use items::{file_control, grid_row};

use self::reflow::GridReflow;
pub(super) use breadcrumbs::{PathAction, PathSurface};
use crate::theme::visuals;
use crate::workspace::files_browser::{self as state, BrowserNav, DirectoryCache, SearchCache};
use crate::{
    app::{
        explorer::{Explorer, ExplorerSession},
        fill,
        panes::PaneLayout,
        sessions::Sessions,
    },
    features::{
        cloud::CloudCatalog,
        settings::{AdeFilesView, PreferencesStore, observe_slice},
    },
    localization::t as tr,
    ui::{
        appearance::ActiveAppearance as _,
        components::TileMotionMap,
        form_input::{InputEvent, TextInput},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{base::v_flex, component::Sizable as _};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

/// The root crumb when its name is already shown above it
/// ([`FilesBrowser::root_repeats_header`]): a quiet house that still names
/// the root in its tooltip and to assistive technology.
pub(super) fn root_crumb_mark(
    group: &'static str,
    name: String,
    ink: Rgba,
    hover_ink: Rgba,
) -> AnyElement {
    let drawer_metrics = visuals::drawer();
    div()
        .id(SharedString::from(format!("{group}-mark")))
        .debug_selector(move || format!("{group}-mark"))
        .flex()
        .items_center()
        .justify_center()
        .h(px(drawer_metrics.controls.label))
        .aria_label(name.clone())
        .tooltip(crate::ui::components::tooltip(name))
        .child(
            crate::ui::components::Icon::product(crate::ui::components::ProductIcon::Home)
                .with_size(px(drawer_metrics.controls.small_icon))
                .stroke(drawer_metrics.lines.icon)
                .color(ink)
                .group_hover_color(group, hover_ink),
        )
        .into_any_element()
}

/// Preference slice rendered by [`FilesBrowser`]: writes to unrelated
/// preferences (window geometry, editor settings, etc.) never re-render it.
#[derive(PartialEq)]
struct FilesBrowserPreferences {
    ade_files_view: AdeFilesView,
    file_icon_theme: String,
}

impl FilesBrowserPreferences {
    fn of(store: &PreferencesStore) -> Self {
        Self {
            ade_files_view: store.state.ade_files_view,
            file_icon_theme: store.state.file_icon_theme.clone(),
        }
    }
}

/// User actions emitted upward to `ContextDrawer` -> `RightSidebar`.
pub(super) enum FilesBrowserEvent {
    OpenFile(PathBuf),
}

/// Retain navigation alongside the Explorer tree's lifetime. A loading
/// placeholder has no owner and never receives a history entry.
struct FolderPosition {
    nav: BrowserNav,
    grid: UniformListScrollHandle,
    list: UniformListScrollHandle,
    forward_file: Option<PathBuf>,
}

/// Finder-style 3-view browser entity over the window's shared `Explorer`.
pub(in crate::app) struct FilesBrowser {
    pub(super) skin: std::sync::Arc<crate::features::ui_templates::Skin>,
    explorer: Entity<Explorer>,
    session: Entity<ExplorerSession>,
    preferences: Entity<PreferencesStore>,
    panes: Entity<PaneLayout>,
    host: Entity<super::ActiveDrawerHost>,
    sessions: Option<WeakEntity<Sessions>>,
    cloud_catalog: Option<Entity<CloudCatalog>>,
    nav: BrowserNav,
    tree_id: u64,
    positions: std::collections::HashMap<u64, FolderPosition>,
    /// Recently backed-out file preview so clicking `>` Forward in `Files`
    /// jumps straight back into that opened document.
    forward_file: Option<PathBuf>,
    dir_cache: DirectoryCache,
    search_cache: SearchCache,
    grid_scroll: UniformListScrollHandle,
    list_scroll: UniformListScrollHandle,
    search_scroll: UniformListScrollHandle,
    grid_reflow: GridReflow,
    grid_width: Option<f32>,
    crumbs_menu_open: bool,
    search_open: bool,
    search_input: Option<Entity<TextInput>>,
    search_query: String,
    _search_sub: Option<Subscription>,
    tile_motions: TileMotionMap,
    hovered_tile: Option<PathBuf>,
    #[cfg(test)]
    pub(super) painted_grid_rows: usize,
    #[cfg(test)]
    pub(super) painted_list_rows: usize,
    #[cfg(test)]
    pub(super) painted_search_rows: usize,
}

impl EventEmitter<FilesBrowserEvent> for FilesBrowser {}

impl FilesBrowser {
    pub fn new(
        explorer: Entity<Explorer>,
        preferences: Entity<PreferencesStore>,
        panes: Entity<PaneLayout>,
        host: Entity<super::ActiveDrawerHost>,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = explorer.read(cx).session().clone();
        let tree_id = session.read(cx).tree().id;
        let mut nav = BrowserNav::default();
        nav.sync_tree(session.read(cx).tree());
        cx.observe(&host, |_, _, cx| cx.notify()).detach();
        cx.observe(&session, |s, session, cx| {
            let owner = session.read(cx);
            let tree = owner.tree();
            let switched = s.tree_id != tree.id;
            if switched {
                s.positions
                    .retain(|id, _| owner.retains_tree(*id) || *id == tree.id);
                let next = s.positions.remove(&tree.id);
                let previous = FolderPosition {
                    nav: std::mem::take(&mut s.nav),
                    grid: std::mem::replace(&mut s.grid_scroll, UniformListScrollHandle::new()),
                    list: std::mem::replace(&mut s.list_scroll, UniformListScrollHandle::new()),
                    forward_file: s.forward_file.take(),
                };
                if owner.retains_tree(s.tree_id) {
                    s.positions.insert(s.tree_id, previous);
                }
                s.tree_id = tree.id;
                if let Some(next) = next {
                    s.nav = next.nav;
                    s.grid_scroll = next.grid;
                    s.list_scroll = next.list;
                    s.forward_file = next.forward_file;
                }
                s.search_input = None;
                s._search_sub = None;
                s.dir_cache = DirectoryCache::default();
            }
            let moved = s.nav.sync_tree(tree);
            if moved {
                s.forward_file = None;
                s.reset_folder_scroll();
            }
            if moved || switched {
                s.crumbs_menu_open = false;
                s.search_open = false;
                s.search_query.clear();
                s.search_cache.clear();
                s.clear_tile_interactions();
            }
            cx.notify();
        })
        .detach();
        observe_slice(
            &preferences,
            FilesBrowserPreferences::of,
            |_: &mut Self, _, cx| cx.notify(),
            cx,
        )
        .detach();
        let machines = crate::features::cloud::global_machines(cx);
        cx.observe(&machines, |s, _, cx| {
            if s.session.read(cx).switching_target().is_some() {
                cx.notify();
            }
        })
        .detach();
        Self {
            skin: crate::features::ui_templates::official(),
            explorer,
            session,
            preferences,
            panes,
            host,
            sessions: None,
            cloud_catalog: None,
            nav,
            tree_id,
            positions: Default::default(),
            forward_file: None,
            dir_cache: DirectoryCache::default(),
            search_cache: SearchCache::default(),
            grid_scroll: UniformListScrollHandle::new(),
            list_scroll: UniformListScrollHandle::new(),
            search_scroll: UniformListScrollHandle::new(),
            grid_reflow: GridReflow::default(),
            grid_width: None,
            crumbs_menu_open: false,
            search_open: false,
            search_input: None,
            search_query: String::new(),
            _search_sub: None,
            tile_motions: TileMotionMap::default(),
            hovered_tile: None,
            #[cfg(test)]
            painted_grid_rows: 0,
            #[cfg(test)]
            painted_list_rows: 0,
            #[cfg(test)]
            painted_search_rows: 0,
        }
    }

    fn reset_folder_scroll(&self) {
        self.grid_scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(0.)));
        self.list_scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(0.)));
    }

    fn reset_search_scroll(&self) {
        self.search_scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(0.)));
    }

    /// Connects the ADE `Sessions` store and `CloudCatalog` so loading labels
    /// share the exact computer names used across the left sidebar and drawer.
    pub fn set_sessions(
        &mut self,
        sessions: Entity<Sessions>,
        cloud_catalog: Entity<CloudCatalog>,
        cx: &mut Context<Self>,
    ) {
        cx.observe(&sessions, |s, _, cx| {
            if s.session.read(cx).switching_target().is_some() {
                cx.notify();
            }
        })
        .detach();
        cx.observe(&cloud_catalog, |s, _, cx| {
            if s.session.read(cx).switching_target().is_some() {
                cx.notify();
            }
        })
        .detach();
        self.sessions = Some(sessions.downgrade());
        self.cloud_catalog = Some(cloud_catalog);
        if self.session.read(cx).switching_target().is_some() {
            cx.notify();
        }
    }

    /// Current persisted view mode (`Grid` | `List` | `Tree`).
    pub fn view_mode(&self, cx: &App) -> AdeFilesView {
        self.preferences.read(cx).state.ade_files_view
    }

    /// Persists the chosen Finder view mode so the next open remembers it.
    pub fn set_view_mode(&mut self, mode: AdeFilesView, cx: &mut Context<Self>) {
        if self.view_mode(cx) == mode {
            return;
        }
        if mode == AdeFilesView::Tree {
            self.crumbs_menu_open = false;
        }
        self.clear_tile_interactions();
        self.preferences.update(cx, |store, cx| {
            store.change(|p| p.ade_files_view = mode, cx);
        });
        cx.notify();
    }

    /// Display label for the workspace root segment in Row 2 breadcrumbs.
    pub(in crate::app) fn current_directory(&self) -> &std::path::Path {
        &self.nav.current
    }

    pub fn root_display_name(&self, cx: &App) -> String {
        self.root_name(cx)
    }

    /// Records (or clears) a backed-out preview file so `>` Forward in `Files`
    /// can return directly to it.
    pub fn set_forward_file(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.forward_file != path {
            self.forward_file = path;
            cx.notify();
        }
    }

    /// Jumps to a workspace-relative folder (used by ancestor breadcrumbs in
    /// `Surface::Preview` when exiting preview into a parent folder).
    pub fn navigate_to_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.forward_file = None;
        self.navigate_to(path, cx);
    }

    fn root_name(&self, cx: &App) -> String {
        self.named_root(cx)
            .unwrap_or_else(|| tr("puppytwo.inspector.files").to_owned())
    }

    /// The project or folder the root is, when it has a name of its own.
    fn named_root(&self, cx: &App) -> Option<String> {
        let session = self.session.read(cx);
        if let Some(name) = session
            .switching_target()
            .or_else(|| session.preview_target())
            .and_then(|t| t.display_name())
        {
            return Some(name);
        }
        session
            .workspace()
            .map(|ws| ws.name().to_owned())
            .filter(|n| !n.trim().is_empty())
    }

    /// Whether the root crumb would repeat a name the drawer already shows
    /// above it: a Cloud Computer is named after its project, and with no
    /// project open the root is only "Files", its tab's name. Such a root
    /// reads as a house instead (`root_crumb_mark`).
    pub fn root_repeats_header(&self, cx: &App) -> bool {
        self.named_root(cx)
            .is_none_or(|name| name == self.resolve_machine_label(cx))
    }

    pub(super) fn go_back(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.nav.go_back() else {
            return;
        };
        self.forward_file = None;
        self.after_nav(target, cx);
    }

    pub(super) fn go_forward(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.nav.go_forward() {
            self.forward_file = None;
            self.after_nav(target, cx);
            return;
        }
        if self.session.read(cx).workspace().is_some()
            && let Some(file) = self.forward_file.take()
        {
            cx.emit(FilesBrowserEvent::OpenFile(file));
            cx.notify();
        }
    }

    pub(super) fn navigate_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.forward_file = None;
        if !self.nav.go(path.clone()) {
            return;
        }
        self.after_nav(path, cx);
    }

    fn after_nav(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.crumbs_menu_open = false;
        self.search_open = false;
        self.search_query.clear();
        self.search_cache.clear();
        self.clear_tile_interactions();
        self.reset_folder_scroll();
        if let Some(input) = &self.search_input {
            input.update(cx, |i, cx| i.clear(cx));
        }
        self.session.update(cx, |s, cx| {
            s.ensure_loaded(&path, cx);
        });
        cx.notify();
    }

    fn clear_tile_interactions(&mut self) {
        self.hovered_tile = None;
        self.tile_motions.clear();
        self.grid_reflow.reset();
    }

    pub(super) fn apply_skin(
        &mut self,
        skin: std::sync::Arc<crate::features::ui_templates::Skin>,
        cx: &mut Context<Self>,
    ) {
        use po_ui_templates::surface::Region;
        if self.skin.layout(Region::FileCard) != skin.layout(Region::FileCard) {
            self.grid_reflow.reset();
        }
        if self.skin.layout(Region::Drawer) != skin.layout(Region::Drawer)
            || self.skin.layout(Region::Files) != skin.layout(Region::Files)
            || self.skin.regions != skin.regions
        {
            self.grid_width = None;
        }
        self.skin = skin;
        cx.notify();
    }

    /// Standard navigation occupies the full pane width. A side rail or
    /// additional padding in a custom layout changes the actual viewport.
    pub(super) fn current_grid_width(&self, cx: &App) -> f32 {
        if let Some(measured) = self.grid_width {
            return measured;
        }
        (self.panes.read(cx).right_content_width() - crate::theme::metric::DRAWER_CONTENT_INSET)
            .max(0.)
    }

    pub(super) fn on_tile_hover(
        &mut self,
        path: &Path,
        hovered: bool,
        spin_period: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        if hovered {
            self.hovered_tile = Some(path.to_path_buf());
        } else if self.hovered_tile.as_deref() == Some(path) {
            self.hovered_tile = None;
        }
        if !cx.reduce_motion() {
            self.tile_motions
                .set_hover(path, hovered, spin_period, Instant::now());
        }
        cx.notify();
    }

    pub(super) fn on_tile_press(&mut self, path: &Path, pressed: bool, cx: &mut Context<Self>) {
        if cx.reduce_motion() {
            return;
        }
        self.tile_motions.set_press(path, pressed, Instant::now());
        cx.notify();
    }

    pub(super) fn trigger_tile_open(
        &mut self,
        path: PathBuf,
        folder: bool,
        cx: &mut Context<Self>,
    ) {
        // Open immediately on click (0ms delay, no scale-up bounce).
        self.clear_tile_interactions();
        self.activate_entry(path, folder, cx);
    }

    pub(super) fn activate_entry(&mut self, path: PathBuf, folder: bool, cx: &mut Context<Self>) {
        if self.session.read(cx).workspace().is_none() {
            return;
        }
        self.forward_file = None;
        if folder {
            self.navigate_to(path, cx);
        } else {
            cx.emit(FilesBrowserEvent::OpenFile(path));
        }
    }

    pub(super) fn retry_current_folder(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.session.update(cx, |s, cx| {
            s.retry_folder_load(path, cx);
        });
    }

    pub(super) fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search_open {
            self.close_search(window, cx);
            return;
        }
        self.crumbs_menu_open = false;
        let input = match &self.search_input {
            Some(existing) => existing.clone(),
            None => {
                let placeholder = tr("ade.files.searchPlaceholder");
                let created = cx.new(|cx| {
                    let mut input = TextInput::new(placeholder, false, 160, window, cx);
                    input.appearance = false;
                    input
                });
                let sub = cx.subscribe(&created, |s, input, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Changed) {
                        s.search_query = input.read(cx).current_text(cx);
                        s.reset_search_scroll();
                        cx.notify();
                    }
                });
                self.search_input = Some(created.clone());
                self._search_sub = Some(sub);
                created
            }
        };
        self.search_open = true;
        input.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_search(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = false;
        self.search_query.clear();
        self.search_cache.clear();
        self.reset_search_scroll();
        if let Some(input) = &self.search_input {
            input.update(cx, |i, cx| i.clear(cx));
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(in crate::app) fn test_metrics(&self) -> (usize, usize, usize, usize) {
        (
            self.dir_cache.rebuilds,
            self.painted_grid_rows,
            self.painted_list_rows,
            self.painted_search_rows,
        )
    }

    #[cfg(test)]
    pub(in crate::app) fn test_scroll_grid_to(&self, row: usize) {
        self.grid_scroll
            .scroll_to_item_strict(row, ScrollStrategy::Top);
    }

    #[cfg(test)]
    pub(in crate::app) fn test_scroll_list_to(&self, row: usize) {
        self.list_scroll
            .scroll_to_item_strict(row, ScrollStrategy::Top);
    }
}

impl Render for FilesBrowser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let reduce_motion = cx.reduce_motion();
        if reduce_motion {
            if !self.tile_motions.is_empty() {
                self.tile_motions.clear();
            }
        } else {
            self.tile_motions.prune(now);
            self.grid_reflow.prune(now);
        }
        #[cfg(test)]
        {
            self.painted_grid_rows = 0;
            self.painted_list_rows = 0;
            self.painted_search_rows = 0;
        }
        let t = cx.palette();
        let view_mode = self.view_mode(cx);
        let tree_mode = view_mode == AdeFilesView::Tree;
        let root_name = self.root_name(cx);
        let active_search = self.search_open && !self.search_query.trim().is_empty();

        let (switching_target, switching_error) = {
            let session = self.session.read(cx);
            (
                session.switching_target().cloned(),
                session
                    .switching_error()
                    .map(|(t, msg)| (t.clone(), msg.to_owned())),
            )
        };

        let body: AnyElement = if let Some((_, err)) = switching_error {
            self.grid_reflow.reset();
            // The chat of the same computer already says it.
            let shared = self.host.read(cx).own.is_none()
                && self
                    .sessions
                    .as_ref()
                    .and_then(WeakEntity::upgrade)
                    .is_some_and(|s| {
                        s.read(cx).remote_access(cx)
                            == Some(crate::app::sessions::RemoteAccess::Failed)
                    });
            if shared {
                div().size_full().into_any_element()
            } else {
                self.render_switching_error(err, cx)
            }
        } else if switching_target.is_some() {
            self.grid_reflow.reset();
            self.render_switching_skeleton(view_mode, cx)
        } else if active_search {
            self.grid_reflow.reset();
            {
                let session = self.session.read(cx);
                self.search_cache
                    .sync(session.tree(), &root_name, &self.search_query);
            }
            if self.search_cache.hits.is_empty() {
                self.render_state_body(false, None, true, cx)
            } else {
                self.render_search_results(cx)
            }
        } else if tree_mode {
            self.grid_reflow.reset();
            let content = if self.explorer.read(cx).is_empty_root(cx) {
                self.render_empty_state(PathBuf::new(), cx)
            } else {
                self.explorer.clone().cached(fill()).into_any_element()
            };
            div()
                .id("ade-files-tree")
                .debug_selector(|| "ade-files-tree".into())
                .size_full()
                .child(content)
                .into_any_element()
        } else {
            {
                let session = self.session.read(cx);
                self.dir_cache.sync(session.tree(), &self.nav.current);
            }
            if !self.dir_cache.loaded {
                self.grid_reflow.reset();
                let error = self.dir_cache.error.clone();
                self.render_state_body(error.is_none(), error, false, cx)
            } else if self.dir_cache.entries.is_empty() {
                self.grid_reflow.reset();
                let error = self.dir_cache.error.clone();
                self.render_state_body(false, error, false, cx)
            } else if view_mode == AdeFilesView::Grid {
                self.render_grid(now, reduce_motion, cx)
            } else {
                self.grid_reflow.reset();
                self.render_list(cx)
            }
        };

        if !reduce_motion
            && (self.tile_motions.is_animating(now) || self.grid_reflow.is_animating(now))
        {
            window.request_animation_frame();
        }

        use po_ui_templates::surface::{Region, Slot};
        let root = self.skin.root(Region::Files);
        let frame = v_flex()
            .id("ade-files-browser")
            .debug_selector(|| "ade-files-browser".into())
            .size_full()
            .min_h_0()
            .when(!self.skin.has_background(Region::Drawer), |d| {
                d.bg(t.sidebar)
            })
            .when(
                !self.search_open
                    && root.slot == Slot::Row
                    && self.skin.regions.files_toolbar.is_none(),
                |d| d.flex_row(),
            )
            .gap(px(root.gap_px() as f32))
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" && s.search_open {
                    cx.stop_propagation();
                    s.close_search(window, cx);
                }
            }));
        let frame = frame
            .relative()
            .children(self.skin.page_background(Region::Files));
        root.paint
            .without_background()
            .apply(frame, false)
            .children(self.render_page(view_mode, root_name, body, cx))
            .into_any_element()
    }
}
