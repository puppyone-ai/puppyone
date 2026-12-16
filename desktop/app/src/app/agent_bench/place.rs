//! Where a new chat works, directly above the ADE homepage's prompt composer:
//! `This Mac` and `Cloud computer`, each heading its own folder tree with
//! connector guides (`v2.1`: only computers and folders). Clicking a computer
//! works on the whole computer; clicking a folder works at that exact folder
//! level; folders containing subfolders reveal a trailing `›` caret on hover
//! (or while expanded) to expand inline.
//!
//! When closed, the trigger above the composer reads as a path breadcrumb
//! (`This Mac`, `This Mac / puppyone-qubits / puppy-one-rust`, or
//! `Cloud computer • / puppyone`), where clicking any ancestor folder segment
//! widens directly to that folder.
use super::*;
use crate::app::cloud_members_ui::{
    member_faces_bare, member_faces_bare_exiting, member_presence_popover,
};
use crate::app::user_account::{self, UserAccountState};
use crate::features::cloud::CatalogState;
use crate::localization::t as tr;
use crate::theme;
use crate::theme::visuals;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{
    ComputerBanner, ComputerIdentity, ComputerMark, ProductIcon, Spinner, SurfaceFrame,
};
use crate::workspace::cloud::catalog::CloudEntry;
use crate::workspace::cloud::livery::{
    LiverySpec, LiveryStarMember, livery_is_dark, resolve_machine_livery,
};
use crate::workspace::cloud::machines::CloudMachine;
use gpui_kit::base::{POPUP_PRIORITY, Positioner, h_flex, v_flex};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Parts returned by [`AgentBenchLauncher::place_trigger_and_menu`] for the
/// ADE View composer top bar / tucked banner tray.
pub(super) struct PlaceBarParts {
    pub trigger: AnyElement,
    pub menu: Option<AnyElement>,
    pub members_pill: Option<AnyElement>,
    pub members_popover: Option<AnyElement>,
    /// Effective per-computer banner appearance (`Neutral`, `Color`, or `Livery`).
    pub banner: ComputerBanner,
    /// Collaborator constellation stars for `LiveryFamily::Stars`.
    pub star_members: Vec<LiveryStarMember>,
    /// Activity waveform samples for `LiveryFamily::Signal`.
    pub activity_buckets: Vec<f32>,
}

/// Recent top-level local folders the menu offers under `This Mac`.
const RECENT_FOLDERS: usize = 8;
/// Cap per-folder immediate subdirectories so huge directories stay snappy.
const MAX_SUBDIRS_PER_FOLDER: usize = 64;
/// Menu geometry (`v2.1.html`).
const PLACE_MENU_WIDTH: f32 = 304.;
const PLACE_MENU_MAX_HEIGHT: f32 = 460.;
const ROW_HEIGHT: f32 = 30.;
const MACHINE_ROW_HEIGHT: f32 = 32.;
const GUIDE_WIDTH: f32 = 18.;

/// One immediate child folder cached off the UI thread for the place tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SubfolderEntry {
    pub path: PathBuf,
    pub name: String,
    pub has_children: bool,
}

/// Tree connector cell drawn in an 18px column to the left of each folder row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Guide {
    Blank,
    Pipe,
    Tee,
    Elbow,
}

/// One visible slot in the collapsed breadcrumb trigger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BreadcrumbSlot {
    Segment(usize),
    Ellipsis,
}

/// The machine's name as the user's computer calls itself.
pub(crate) fn this_machine_label() -> &'static str {
    let os = crate::platform::conventions::Conventions::current().os;
    tr(if os == crate::platform::os::Os::Macos {
        "puppytwo.machine.thisMac"
    } else {
        "puppytwo.machine.thisComputer"
    })
}

fn cloud_computer_label() -> &'static str {
    tr("puppytwo.machine.cloudComputer")
}

fn is_skipped_dir_name(name: &str, show_hidden: bool) -> bool {
    if name.is_empty() || name == "." || name == ".." {
        return true;
    }
    if !show_hidden && (name.starts_with('.') || name == "node_modules") {
        return true;
    }
    false
}

/// Shallow peek: whether `dir` contains at least one visible immediate child
/// directory (uses `DirEntry::file_type` so symlinks never recurse into loops).
fn dir_has_visible_subdir(dir: &Path, show_hidden: bool) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if is_skipped_dir_name(&name, show_hidden) {
            continue;
        }
        if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            return true;
        }
    }
    false
}

/// Immediate visible subdirectories of `dir`, sorted case-insensitively.
pub(super) fn list_immediate_subdirs(dir: &Path, show_hidden: bool) -> Vec<SubfolderEntry> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<(PathBuf, String)> = Vec::new();
    for entry in entries.flatten() {
        let raw_name = entry.file_name();
        let name = raw_name.to_string_lossy().into_owned();
        if is_skipped_dir_name(&name, show_hidden) {
            continue;
        }
        if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            dirs.push((entry.path(), name));
        }
    }
    dirs.sort_by(|a, b| {
        a.1.to_lowercase()
            .cmp(&b.1.to_lowercase())
            .then_with(|| a.1.cmp(&b.1))
    });
    dirs.truncate(MAX_SUBDIRS_PER_FOLDER);
    dirs.into_iter()
        .map(|(path, name)| {
            let has_children = dir_has_visible_subdir(&path, show_hidden);
            SubfolderEntry {
                path,
                name,
                has_children,
            }
        })
        .collect()
}

/// Deduplicates top-level local roots so a subfolder of another recent root
/// stays nested inside that root rather than appearing twice at depth 1, and
/// ensures `current` (if non-home) is always represented by some root.
fn dedup_local_roots(
    recent: Vec<(PathBuf, String)>,
    current: Option<&Path>,
    home: &Path,
) -> Vec<(PathBuf, String)> {
    let mut unique: Vec<(PathBuf, String)> = Vec::new();
    for (path, name) in recent {
        if path == home || unique.iter().any(|(existing, _)| existing == &path) {
            continue;
        }
        unique.push((path, name));
    }
    let snapshot: Vec<PathBuf> = unique.iter().map(|(p, _)| p.clone()).collect();
    let mut roots: Vec<(PathBuf, String)> = unique
        .into_iter()
        .filter(|(path, _)| {
            !snapshot
                .iter()
                .any(|other| other != path && path.starts_with(other))
        })
        .collect();
    if let Some(cur) = current.filter(|p| *p != home) {
        let covered = roots
            .iter()
            .any(|(root, _)| cur == root.as_path() || cur.starts_with(root));
        if !covered {
            roots.insert(0, (cur.to_path_buf(), folder_name(cur)));
        }
    }
    roots
}

/// Finds the top-level local root covering `current` (exact match or ancestor).
fn find_root_for<'a>(
    current: &Path,
    roots: &'a [(PathBuf, String)],
) -> Option<&'a (PathBuf, String)> {
    roots
        .iter()
        .filter(|(root, _)| current == root.as_path() || current.starts_with(root))
        .max_by_key(|(root, _)| root.components().count())
}

/// Decomposes `current` into breadcrumb `(label, full_path)` segments starting
/// from its top-level root folder (e.g. `[("puppyone-qubits", ...), ("puppy-one-rust", ...)]`).
fn breadcrumb_segments(current: &Path, roots: &[(PathBuf, String)]) -> Vec<(String, PathBuf)> {
    let Some((root_path, root_name)) = find_root_for(current, roots) else {
        return vec![(folder_name(current), current.to_path_buf())];
    };
    let mut segments = vec![(root_name.clone(), root_path.clone())];
    if let Ok(rel) = current.strip_prefix(root_path) {
        let mut acc = root_path.clone();
        for comp in rel.components() {
            if let std::path::Component::Normal(part) = comp {
                acc.push(part);
                segments.push((part.to_string_lossy().into_owned(), acc.clone()));
            }
        }
    }
    segments
}

/// Collapses deep breadcrumb trails (`len > 3`) to `[first, …, parent, current]`
/// (`proto/common.js`).
fn visible_breadcrumb_slots(len: usize) -> Vec<BreadcrumbSlot> {
    if len > 3 {
        vec![
            BreadcrumbSlot::Segment(0),
            BreadcrumbSlot::Ellipsis,
            BreadcrumbSlot::Segment(len - 2),
            BreadcrumbSlot::Segment(len - 1),
        ]
    } else {
        (0..len).map(BreadcrumbSlot::Segment).collect()
    }
}

/// Ancestor directories between a top-level root and `current` that should
/// auto-expand when the place menu opens so the selected folder is visible.
fn ancestors_to_expand(current: &Path, roots: &[(PathBuf, String)]) -> Vec<PathBuf> {
    let segments = breadcrumb_segments(current, roots);
    if segments.len() <= 1 {
        return Vec::new();
    }
    segments[..segments.len() - 1]
        .iter()
        .map(|(_, path)| path.clone())
        .collect()
}

fn render_guides(guides: &[Guide], line_color: Rgba) -> impl IntoElement {
    h_flex()
        .flex_none()
        .h_full()
        .children(guides.iter().copied().map(|g| {
            let mut cell = div().w(px(GUIDE_WIDTH)).h_full().relative().flex_none();
            match g {
                Guide::Blank => {}
                Guide::Pipe => {
                    cell = cell.child(
                        div()
                            .absolute()
                            .left(px(7.5))
                            .top_0()
                            .bottom_0()
                            .w(px(1.))
                            .bg(line_color),
                    );
                }
                Guide::Tee => {
                    cell = cell
                        .child(
                            div()
                                .absolute()
                                .left(px(7.5))
                                .top_0()
                                .bottom_0()
                                .w(px(1.))
                                .bg(line_color),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(7.5))
                                .top(px(ROW_HEIGHT / 2.))
                                .w(px(8.))
                                .h(px(1.))
                                .bg(line_color),
                        );
                }
                Guide::Elbow => {
                    cell = cell.child(
                        div()
                            .absolute()
                            .left(px(7.5))
                            .top_0()
                            .h(px(ROW_HEIGHT / 2. + 1.))
                            .w(px(8.))
                            .border_l_1()
                            .border_b_1()
                            .border_color(line_color)
                            .rounded_bl(px(5.)),
                    );
                }
            }
            cell
        }))
}

fn down_stub(depth: usize, row_height: f32, line_color: Rgba) -> Div {
    div()
        .absolute()
        .left(px(15.5 + depth as f32 * GUIDE_WIDTH))
        .top(px(row_height / 2. + 9.))
        .bottom_0()
        .w(px(1.))
        .bg(line_color)
}

fn icon_slot(child: impl IntoElement) -> Div {
    div()
        .w(px(16.))
        .h(px(16.))
        .mr(px(visuals::spacing().normal))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(child)
}

fn status_dot(color: Rgba) -> Div {
    div().size(px(6.)).flex_none().rounded_full().bg(color)
}

impl AgentBenchLauncher {
    /// Open one launcher from the tab root. The root is the sole source of
    /// machine and path identity for both a new card and a split pane.
    pub(crate) fn open_blank_chat(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Id, Id)> {
        let target = match MachineId::from_tab_root(&root) {
            MachineId::Local => DraftTarget::Local,
            MachineId::Cloud(project) => DraftTarget::Cloud(project),
            MachineId::Remote(_) => DraftTarget::Remote(self.new_remote_draft(&root, cx)?),
        };
        let workbench = self.workbench.upgrade()?;
        let (group, tab) = workbench.update(cx, |wb, cx| {
            wb.open_tab_for_project(root.clone(), false, cx)
        })?;
        self.pool.close_isolated();
        let slot = LauncherSlot::Tab(tab);
        self.active_cloud_target = target.cloud_id().map(str::to_owned);
        self.page_mut(slot, cx).target = target;
        match &self.pages[&slot].target {
            DraftTarget::Cloud(project) => {
                let project = project.clone();
                self.ensure_cloud_chat_plane(&project, cx);
                self.pool.begin_connect(&project);
            }
            DraftTarget::Remote(_) => self.retry_remote_inventory(slot, cx),
            DraftTarget::Local => self.follow_root(root, cx),
        }
        self.sync_placeholders(cx);
        self.focus_page(slot, group, Some(tab), window, cx);
        cx.notify();
        Some((group, tab))
    }

    /// Switches back from a hosted Cloud Project to `This Mac` (or `root`),
    /// reusing the active blank launcher tab in place without rebuilding its
    /// `TextInput` or tearing down warm Cloud Hubs in `MachinePool`.
    pub(crate) fn switch_to_local_folder(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blank = self
            .workbench
            .upgrade()
            .and_then(|wb| wb.read(cx).active_blank_launcher())
            .filter(|(_, tab)| self.remote_draft(LauncherSlot::Tab(*tab)).is_none());
        if let Some((group, tab)) = blank {
            self.set_draft_folder(
                LauncherSlot::of(group, Some(tab)),
                group,
                tab,
                root,
                window,
                cx,
            );
        } else {
            self.show_local(root.clone(), cx);
            self.open_blank_chat(root, window, cx);
        }
    }

    /// Targets `project_id` on an existing blank launcher tab in place — zero
    /// tab teardown, zero `TextInput` rebuild, zero focus loss.
    pub(in crate::app) fn set_draft_cloud(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Id,
        project_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.remote_draft(slot).is_some() {
            return false;
        }
        let Some(workbench) = self.workbench.upgrade() else {
            return false;
        };
        let cloud_root = MachineId::cloud_tab_root(&project_id);
        let moved = workbench.update(cx, |wb, cx| wb.set_launcher_root(tab, cloud_root, cx));
        self.page_mut(slot, cx).target = DraftTarget::Cloud(project_id.clone());
        self.active_cloud_target = Some(project_id.clone());
        self.ensure_cloud_chat_plane(&project_id, cx);
        self.pool.begin_connect(&project_id);
        self.sync_placeholders(cx);
        self.focus_page(slot, group, Some(tab), window, cx);
        cx.notify();
        moved
    }

    /// The Agent a new chat starts on, as its product mark.
    pub(crate) fn draft_icon_key(&self, tab: Option<Id>) -> Option<String> {
        if let Some(draft) = tab.and_then(|id| self.remote_draft(LauncherSlot::Tab(id))) {
            return draft.selected().and_then(|p| p.icon_key.clone());
        }
        self.active_installation().map(|i| i.runtime.icon_key())
    }

    /// A chat is about to open in `root`: the Agent host may use it.
    pub(crate) fn allow_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.follow_root(root, cx);
    }

    /// The launcher now works for `root`: the Agent host may use it.
    fn follow_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let mut roots = workbench.read(cx).open_roots();
        if !roots.contains(&root) {
            roots.push(root.clone());
            roots.sort();
        }
        self.shown.root = Some(root);
        self.sync_local_roots(roots);
        self.ensure_recent_watch(cx);
    }

    /// Records `root` in recent folders (if it is a subfolder of an already
    /// tracked recent root, touches that ancestor root instead of duplicating
    /// the subfolder as a new top-level entry).
    fn remember_local_folder(&self, root: &Path, cx: &mut Context<Self>) {
        let home = crate::platform::paths::home_dir();
        if root == home.as_path() {
            return;
        }
        let Some(store) = self.preferences.clone() else {
            return;
        };
        let recent = self.recent_folders(cx);
        let roots = dedup_local_roots(recent, None, &home);
        let to_remember = find_root_for(root, &roots)
            .map(|(ancestor, _)| ancestor.clone())
            .unwrap_or_else(|| root.to_path_buf());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        store.update(cx, |store, cx| {
            store.change(
                |p| p.add_recent_projects(std::slice::from_ref(&to_remember), now),
                cx,
            )
        });
    }

    /// The launcher `tab` will start its chat in `root`; a chosen folder is
    /// remembered among the recent ones. Whether the tab now works there.
    pub(in crate::app) fn set_draft_folder(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Id,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.remote_draft(slot).is_some() {
            return false;
        }
        let Some(workbench) = self.workbench.upgrade() else {
            return false;
        };
        let was_cloud = self.is_slot_cloud(slot, None) || self.active_cloud_target.is_some();
        self.page_mut(slot, cx).target = DraftTarget::Local;
        self.active_cloud_target = None;
        self.pending_cloud_prompt = None;
        let moved = workbench.update(cx, |wb, cx| wb.set_launcher_root(tab, root.clone(), cx));
        if moved || was_cloud {
            self.follow_root(root.clone(), cx);
            self.sync_placeholders(cx);
        }
        self.remember_local_folder(&root, cx);
        self.focus_page(slot, group, Some(tab), window, cx);
        cx.notify();
        moved
    }

    fn choose_draft_folder(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("puppytwo.place.chooseFolder").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let root = crate::platform::paths::canonical_user_path_or_self(&path);
            let _ = this.update_in(cx, |s, window, cx| {
                s.select_local_place(slot, group, tab, root, window, cx);
            });
        })
        .detach();
    }

    /// Folders the user opened before, newest first, that still exist.
    fn recent_folders(&self, cx: &App) -> Vec<(PathBuf, String)> {
        let home = crate::platform::paths::home_dir();
        let Some(store) = self.preferences.as_ref() else {
            return Vec::new();
        };
        let mut recent = store.read(cx).state.recent_projects.clone();
        recent.sort_by_key(|b| std::cmp::Reverse(b.opened_at));
        recent
            .into_iter()
            .filter(|p| p.path != home && p.path.is_dir())
            .take(RECENT_FOLDERS)
            .map(|p| {
                let name = if p.name.trim().is_empty() {
                    folder_name(&p.path)
                } else {
                    p.name
                };
                (p.path, name)
            })
            .collect()
    }

    fn local_tree_roots(&self, current: Option<&Path>, cx: &App) -> Vec<(PathBuf, String)> {
        let home = crate::platform::paths::home_dir();
        dedup_local_roots(self.recent_folders(cx), current, &home)
    }

    /// Cloud Projects from the shared `CloudCatalog`, matching `AgentSidebar`'s
    /// ordering and active-project fallback.
    fn cloud_projects(&self, cx: &App) -> Vec<CloudEntry> {
        let cloud_on = self
            .preferences
            .as_ref()
            .is_some_and(|prefs| crate::features::flags::cloud_enabled(prefs, cx));
        let signed_in = matches!(user_account::state(cx), UserAccountState::SignedIn { .. });
        let active_hosted = self.effective_cloud_project();
        if !(cloud_on && signed_in) && active_hosted.is_none() {
            return Vec::new();
        }
        let mut entries: Vec<CloudEntry> = self
            .cloud_catalog
            .as_ref()
            .map(|catalog| {
                let catalog = catalog.read(cx);
                let mut list = match &catalog.state {
                    CatalogState::Ready(list) => list.clone(),
                    _ => Vec::new(),
                };
                list.sort_by(|a, b| {
                    let at = catalog.activity.get(&a.id).copied().or(a.updated);
                    let bt = catalog.activity.get(&b.id).copied().or(b.updated);
                    bt.cmp(&at).then_with(|| a.name.cmp(&b.name))
                });
                list
            })
            .unwrap_or_default();
        if let Some(active_id) = active_hosted
            && !entries.iter().any(|e| e.id == active_id)
        {
            entries.insert(
                0,
                CloudEntry {
                    id: active_id,
                    name: tr("cloud.home.location.cloud").to_owned(),
                    org: None,
                    updated: None,
                    can_rename: false,
                    can_delete: false,
                    appearance: None,
                },
            );
        }
        entries
    }

    /// Loads (or refreshes) immediate child directories of `dirs` on the
    /// background executor (zero filesystem I/O during `render()`).
    fn ensure_place_dirs(&mut self, dirs: Vec<PathBuf>, refresh: bool, cx: &mut Context<Self>) {
        let show_hidden = self
            .preferences
            .as_ref()
            .is_some_and(|p| p.read(cx).state.files.show_hidden_files);
        let to_load: Vec<PathBuf> = dirs
            .into_iter()
            .filter(|d| {
                (refresh || !self.place_dirs.contains_key(d))
                    && self.place_dirs_loading.insert(d.clone())
            })
            .collect();
        if to_load.is_empty() {
            return;
        }
        let task = cx.background_executor().spawn(async move {
            to_load
                .into_iter()
                .map(|dir| {
                    let children = list_immediate_subdirs(&dir, show_hidden);
                    (dir, children)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            let _ = this.update(cx, |s, cx| {
                for (dir, children) in loaded {
                    s.place_dirs_loading.remove(&dir);
                    s.place_dirs.insert(dir, children);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_place_menu(
        &mut self,
        slot: LauncherSlot,
        current_local: Option<&Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_picker_open(slot, false, cx);
        let roots = self.local_tree_roots(current_local, cx);
        let ancestors = current_local
            .map(|cur| ancestors_to_expand(cur, &roots))
            .unwrap_or_default();
        let (focus, dirs_to_load) = {
            let page = self.page_mut(slot, cx);
            page.place_menu_open = true;
            for ancestor in ancestors {
                page.place_expanded.insert(ancestor);
            }
            let mut dirs: Vec<PathBuf> = roots.iter().map(|(p, _)| p.clone()).collect();
            dirs.extend(page.place_expanded.iter().cloned());
            (page.place_menu_focus.clone(), dirs)
        };
        self.ensure_place_dirs(dirs_to_load, true, cx);
        focus.focus(window, cx);
        cx.notify();
    }

    fn close_place_menu(&mut self, slot: LauncherSlot, cx: &mut Context<Self>) {
        if let Some(page) = self.pages.get_mut(&slot)
            && page.place_menu_open
        {
            page.place_menu_open = false;
            cx.notify();
        }
    }

    fn toggle_place_expanded(&mut self, slot: LauncherSlot, path: PathBuf, cx: &mut Context<Self>) {
        let now_open = {
            let page = self.page_mut(slot, cx);
            if page.place_expanded.remove(&path) {
                false
            } else {
                page.place_expanded.insert(path.clone());
                true
            }
        };
        if now_open {
            self.ensure_place_dirs(vec![path], false, cx);
        }
        cx.notify();
    }

    fn select_local_place(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let switching = self.remote_draft(slot).is_some()
            || self.is_slot_cloud(slot, None)
            || self.is_cloud_target();
        self.close_place_menu(slot, cx);
        if let Some(tab) = tab {
            self.set_draft_folder(slot, group, tab, root.clone(), window, cx);
        }
        if switching {
            self.remember_local_folder(&root, cx);
            cx.emit(LauncherEvent::SelectLocalFolder { root });
        }
    }

    fn select_cloud_place(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        project_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .cloud_catalog
            .as_ref()
            .is_some_and(|c| c.read(cx).is_creating(&project_id))
        {
            self.close_place_menu(slot, cx);
            cx.emit(LauncherEvent::ShowCreatingMachineStatus);
            return;
        }
        self.close_place_menu(slot, cx);
        if let Some(tab) = tab {
            self.set_draft_cloud(slot, group, tab, project_id.clone(), window, cx);
        } else {
            self.begin_cloud_switch(project_id.clone(), cx);
        }
        cx.emit(LauncherEvent::OpenCloudProject { project_id });
    }

    /// Resolves computer identities (`"local"` + every visible Cloud Computer)
    /// from the shared `Sessions::Library`, matching the left sidebar 1:1.
    fn resolve_computer_identities(
        &self,
        cloud_projects: &[CloudEntry],
        cx: &App,
    ) -> HashMap<String, ComputerIdentity> {
        let cloud_ids: Vec<&str> = cloud_projects.iter().map(|e| e.id.as_str()).collect();
        if let Some(sessions) = self.sessions.as_ref().and_then(WeakEntity::upgrade) {
            return sessions
                .read(cx)
                .library()
                .resolve_computer_identities(&cloud_ids);
        }
        crate::app::sessions::Library::default().resolve_computer_identities(&cloud_ids)
    }

    /// Resolve the owning CloudMachine & deterministic livery for a Cloud project
    /// (used only for collaborating member-pill accent color & org label).
    fn space_for_cloud_project(
        &self,
        project_id: &str,
        entries: &[CloudEntry],
        cx: &App,
    ) -> (LiverySpec, String, Option<CloudMachine>) {
        let org_id = entries
            .iter()
            .find(|e| e.id == project_id)
            .and_then(|e| e.org.as_deref())
            .map(str::to_owned)
            .or_else(|| crate::features::cloud::owner_of(project_id, cx));
        let space = org_id.as_deref().and_then(|org| {
            crate::features::cloud::global_machines_read(cx)?
                .machines()
                .iter()
                .find(|s| s.id == org)
                .cloned()
        });
        if let Some(space) = space {
            let spec = space.livery();
            let label = crate::features::cloud::machine_name(&space);
            return (spec, label, Some(space));
        }
        let seed_id = org_id.as_deref().unwrap_or(project_id);
        (
            resolve_machine_livery(seed_id, None, None),
            cloud_computer_label().to_owned(),
            None,
        )
    }

    /// The place trigger sitting directly above the ADE homepage composer
    /// (`💻 This Mac ⌄`, `💻 This Mac / 📁 puppyone-qubits / puppy-one-rust ⌄`,
    /// or a painted CloudMachine Livery tray with frosted decals + collaborating
    /// human member faces when on a Cloud Computer).
    ///
    /// Shown for every ADE View launcher tab (both local and hosted Cloud);
    /// returns `None` for IDE View right-sidebar launchers.
    pub(super) fn place_trigger_and_menu(
        &mut self,
        slot: LauncherSlot,
        context: &LauncherContext,
        cx: &mut Context<Self>,
    ) -> Option<PlaceBarParts> {
        use po_ui_templates::surface::{PlaceFill, Region};
        // Drawn inside the workbench's own update: it is never read here.
        if !context.ade_view {
            return None;
        }
        let (group, tab, root) = (context.group, context.tab, context.root.as_deref());
        let button = context
            .skin
            .layout(Region::Launcher)
            .metrics
            .place_button
            .unwrap_or_default();
        let peer = if self.is_remote_slot(slot, root) {
            Some(self.location_for_tab(tab?, cx)?)
        } else {
            None
        };
        let active_cloud_id = self.slot_cloud_project(slot, root);
        let cloud_connecting = active_cloud_id
            .as_deref()
            .is_some_and(|id| !self.pool.is_live(id));
        let hosted = active_cloud_id.is_some();
        let t = cx.palette();
        let m = theme::ty();
        let home = crate::platform::paths::home_dir();
        let current_local = (peer.is_none() && !hosted)
            .then_some(root)
            .flatten()
            .filter(|r| *r != home.as_path());
        let local_roots = self.local_tree_roots(current_local, cx);
        let cloud_projects = self.cloud_projects(cx);
        let identities = self.resolve_computer_identities(&cloud_projects, cx);
        let local_identity = identities
            .get("local")
            .cloned()
            .unwrap_or_else(ComputerIdentity::local_default);
        let active_cloud_identity = active_cloud_id
            .as_deref()
            .and_then(|id| identities.get(id).cloned())
            .unwrap_or_else(ComputerIdentity::local_default);
        let active_cloud_name = active_cloud_id.as_deref().and_then(|id| {
            cloud_projects
                .iter()
                .find(|entry| entry.id == id)
                .map(|entry| entry.name.clone())
        });
        let hosted_meta = hosted.then(|| {
            let pid = active_cloud_id.as_deref().unwrap_or("cloud");
            self.space_for_cloud_project(pid, &cloud_projects, cx)
        });

        let (open, trigger_bounds, menu_focus, menu_scroll, expanded, members_open, members_bounds) = {
            let page = self.page_mut(slot, cx);
            (
                page.place_menu_open,
                page.place_trigger_bounds.clone(),
                page.place_menu_focus.clone(),
                page.place_menu_scroll.clone(),
                page.place_expanded.clone(),
                page.members_popover_open,
                page.members_trigger_bounds.clone(),
            )
        };

        let a = crate::features::chat_session::AgentTheme::new(&t);
        let computer_key = active_cloud_id.as_deref().unwrap_or("local");
        let active_identity = if let Some(location) = &peer {
            &location.identity
        } else if hosted {
            &active_cloud_identity
        } else {
            &local_identity
        };
        let banner = active_identity.resolved_banner(computer_key, hosted);
        let livery_tone = banner.livery_spec().map(|spec| {
            let dark = livery_is_dark(spec.family, spec.seed);
            (dark, theme::livery_banner_foreground(dark))
        });
        let banner_surface = banner
            .solid_color()
            .map(|hex| theme::computer_banner_surface(hex, a.canvas, t.text, t.dark));
        let ink = livery_tone
            .map(|(_, fg)| fg.ink)
            .or_else(|| banner_surface.map(|s| s.ink))
            .unwrap_or(t.text);
        let muted = livery_tone
            .map(|(_, fg)| fg.muted)
            .or_else(|| banner_surface.map(|s| s.muted))
            .unwrap_or(t.ink_secondary());
        let slash = livery_tone
            .map(|(_, fg)| fg.muted)
            .or_else(|| banner_surface.map(|s| s.muted))
            .unwrap_or(a.text_meta);
        let hover_bg = livery_tone
            .map(|(_, fg)| fg.hover_bg)
            .or_else(|| banner_surface.map(|s| s.hover_bg))
            .unwrap_or_else(|| theme::alpha(t.hover, 0.9));
        let underline_color = if let Some((_, fg)) = livery_tone {
            fg.muted
        } else {
            theme::mix(t.border_strong, t.subtle, 0.5)
        };
        let local_ink = if livery_tone.is_some() || open {
            ink
        } else {
            muted
        };
        let local_hover_ink = ink;
        let trigger_group = SharedString::from(format!("launcher-folder-{}", slot.element_key()));

        let hosted_org_label = hosted_meta
            .as_ref()
            .map(|(_, label, _)| label.clone())
            .unwrap_or_else(|| cloud_computer_label().to_owned());
        let local_display_name = local_identity
            .name
            .clone()
            .unwrap_or_else(|| this_machine_label().to_owned());
        let cloud_machine_label = active_cloud_identity
            .name
            .clone()
            .or_else(|| active_cloud_name.clone().filter(|n| !n.trim().is_empty()))
            .unwrap_or_else(|| hosted_org_label.clone());

        let segments = current_local
            .map(|cur| breadcrumb_segments(cur, &local_roots))
            .unwrap_or_default();

        let mut icon = ComputerMark::from_identity(active_identity)
        .size(f32::from(button.icon_px))
        .still(true);
        if let Some((dark, fg)) = livery_tone {
            icon = icon.ink(fg.icon_ink, dark);
        }
        let leading_icon = icon.into_any_element();
        let computer_text = if let Some(location) = &peer {
            std::iter::once(location.machine.as_str())
                .chain(location.segments.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" › ")
        } else if hosted {
            cloud_machine_label.clone()
        } else {
            local_display_name.clone()
        };
        let cloud_status: Option<AnyElement> = hosted.then(|| {
            let inner: AnyElement = if cloud_connecting {
                Spinner::new(
                    SharedString::from(format!("launcher-cloud-connecting-{}", slot.element_key())),
                    theme::alpha(muted, 0.35),
                    ink,
                )
                .into_any_element()
            } else {
                status_dot(t.success).into_any_element()
            };
            div()
                .debug_selector(|| "launcher-cloud-status".into())
                .flex_none()
                .flex()
                .items_center()
                .child(inner)
                .into_any_element()
        });

        // Custom computer banners own their contrast; the button's resting
        // fill belongs only to the neutral banner, never to its open state.
        let fill = match button.fill {
            PlaceFill::Transparent => None,
            PlaceFill::Selected => Some(t.selected),
            PlaceFill::Rgba(color) => Some(theme::template_color(color)),
        }
        .filter(|_| !open && livery_tone.is_none() && banner_surface.is_none());
        let mut trigger = h_flex()
            .id(("launcher-folder", slot.element_key()))
            .debug_selector(|| "launcher-folder".into())
            .group(trigger_group.clone())
            .relative()
            .flex_shrink_0()
            .min_w_0()
            .h(px(button.height_px.into()))
            .pl(px(button.left_px.into()))
            .pr(px(button.right_px.into()))
            .gap(px(button.gap_px.into()))
            .items_center()
            .rounded(px(button.radius_px.into()))
            .when_some(fill, |d, color| d.bg(color))
            .when(open, |d| d.bg(hover_bg))
            .text_size(px(m.left.content))
            .line_height(px(m.left.line_height))
            .font_weight(if livery_tone.is_some() {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            })
            .text_color(if hosted { ink } else { local_ink })
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(hover_bg).text_color(local_hover_ink))
            .child(leading_icon)
            .child(
                div()
                    .min_w_0()
                    .when(hosted || peer.is_some(), |d| {
                        d.max_w(px(220.)).truncate().text_color(ink)
                    })
                    .when(!hosted && peer.is_none(), |d| d.flex_shrink_0())
                    .child(computer_text),
            )
            .children(cloud_status);

        if !hosted && !segments.is_empty() {
            let slots = visible_breadcrumb_slots(segments.len());
            let last_idx = segments.len() - 1;
            for bslot in slots {
                trigger = trigger.child(
                    div()
                        .flex_shrink_0()
                        .text_color(slash)
                        .child(if button.chevron_separator { "›" } else { "/" }),
                );
                match bslot {
                    BreadcrumbSlot::Ellipsis => {
                        trigger = trigger.child(div().flex_shrink_0().text_color(muted).child("…"));
                    }
                    BreadcrumbSlot::Segment(idx) => {
                        let (label, target_path) = &segments[idx];
                        if idx == 0 {
                            trigger = trigger.child(
                                Icon::product(ProductIcon::Folder)
                                    .with_size(px(15.))
                                    .stroke(1.7)
                                    .color(local_ink)
                                    .group_hover_color(trigger_group.clone(), local_hover_ink),
                            );
                        }
                        if idx == last_idx {
                            trigger = trigger.child(
                                div()
                                    .min_w_0()
                                    .max_w(px(220.))
                                    .truncate()
                                    .child(label.clone()),
                            );
                        } else {
                            let widen_path = target_path.clone();
                            trigger = trigger.child(
                                div()
                                    .id(("launcher-place-up", slot.element_key() * 32 + idx as u64))
                                    .debug_selector(move || format!("launcher-place-up-{idx}"))
                                    .min_w_0()
                                    .max_w(px(180.))
                                    .truncate()
                                    .px(px(visuals::spacing().micro))
                                    .py(px(visuals::spacing().stroke))
                                    .mx(px(-visuals::spacing().micro))
                                    .rounded(px(visuals::corners().chip))
                                    .text_color(muted)
                                    .cursor(theme::clickable_cursor())
                                    .hover(move |s| {
                                        s.text_color(ink)
                                            .underline()
                                            .text_decoration_color(underline_color)
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .on_click(cx.listener(move |s, _, window, cx| {
                                        cx.stop_propagation();
                                        s.select_local_place(
                                            slot,
                                            group,
                                            tab,
                                            widen_path.clone(),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(label.clone()),
                            );
                        }
                    }
                }
            }
        }

        let bounds_writer = trigger_bounds.clone();
        let current_for_click = current_local.map(Path::to_path_buf);
        let trigger = trigger
            .child(
                Icon::new("chevron-down")
                    .with_size(px(12.))
                    .stroke(1.9)
                    .color(if hosted { muted } else { local_ink })
                    .when(!hosted, |i| {
                        i.group_hover_color(trigger_group, local_hover_ink)
                    }),
            )
            .child(
                canvas(
                    move |bounds, _, _| bounds_writer.set(bounds),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_click(cx.listener(move |s, _, window, cx| {
                if let Some(page) = s.pages.get_mut(&slot) {
                    page.members_popover_open = false;
                }
                let is_open = s.pages.get(&slot).is_some_and(|p| p.place_menu_open);
                if is_open {
                    s.close_place_menu(slot, cx);
                } else {
                    s.open_place_menu(slot, current_for_click.as_deref(), window, cx);
                }
            }))
            .into_any_element();

        let (resolved_members, current_user, star_members, activity_buckets) =
            if let Some(pid) = active_cloud_id.as_deref() {
                let presence = self.cloud_presence.as_ref().map(|p| p.read(cx));
                let live_for_pid = presence
                    .as_ref()
                    .filter(|p| p.project_id() == Some(pid) && p.has_online_members());
                if let Some(p) = live_for_pid {
                    (
                        p.members.clone(),
                        p.current_user_id().map(str::to_owned),
                        p.star_members(),
                        p.activity_buckets.clone(),
                    )
                } else {
                    let immediate_self = presence
                        .as_ref()
                        .and_then(|p| p.immediate_self_member(cx))
                        .or_else(|| {
                            let acc = crate::features::cloud::account::snapshot(cx)
                                .and_then(|s| s.account)?;
                            if acc.binding.user.is_empty() {
                                return None;
                            }
                            let uid = acc.binding.user;
                            let member = crate::workspace::cloud::presence::self_member(
                                &uid,
                                None,
                                Some(acc.email.as_str()),
                            );
                            Some((member, uid))
                        });
                    if let Some((member, uid)) = immediate_self {
                        let stars = vec![member.to_star()];
                        (vec![member], Some(uid), stars, Vec::new())
                    } else {
                        Default::default()
                    }
                }
            } else {
                Default::default()
            };

        let (exiting_members, exit_gen) = {
            let has_online = resolved_members.iter().any(|m| m.here);
            let reduce_motion =
                cx.reduce_motion() || crate::platform::accessibility::reduce_motion();
            let page = self.page_mut(slot, cx);
            if has_online {
                page.last_members = resolved_members.clone();
                page.members_exit_started = None;
                (None, page.members_exit_gen)
            } else if !page.last_members.is_empty() {
                if reduce_motion {
                    page.last_members.clear();
                    page.members_exit_started = None;
                    (None, page.members_exit_gen)
                } else {
                    let started = *page.members_exit_started.get_or_insert_with(|| {
                        page.members_exit_gen = page.members_exit_gen.wrapping_add(1);
                        std::time::Instant::now()
                    });
                    if started.elapsed() >= std::time::Duration::from_millis(180) {
                        page.last_members.clear();
                        page.members_exit_started = None;
                        (None, page.members_exit_gen)
                    } else {
                        (Some(page.last_members.clone()), page.members_exit_gen)
                    }
                }
            } else {
                (None, page.members_exit_gen)
            }
        };

        let (members_pill, members_popover) = hosted_meta
            .map(|(_spec, space_label, space)| {
                let space_id = space.map(|s| s.id);
                let toggle_weak = cx.weak_entity();
                let on_toggle = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let _ = toggle_weak.update(cx, |s, cx| {
                        let page = s.page_mut(slot, cx);
                        page.place_menu_open = false;
                        page.members_popover_open = !page.members_popover_open;
                        cx.notify();
                    });
                };
                let members_pill = member_faces_bare(
                    ("launcher-cloud-members", slot.element_key()),
                    "launcher-cloud-members",
                    slot.element_key(),
                    &resolved_members,
                    &space_label,
                    members_bounds.clone(),
                    on_toggle,
                    cx,
                );
                let members_popover = (members_open && members_pill.is_some()).then(|| {
                    let dismiss_weak = cx.weak_entity();
                    let customize_weak = cx.weak_entity();
                    let customize_space = space_id.clone();
                    member_presence_popover(
                        ("launcher-cloud-members-popover", slot.element_key()),
                        &resolved_members,
                        current_user.as_deref(),
                        &space_label,
                        members_bounds,
                        move |_, cx| {
                            let _ = dismiss_weak.update(cx, |s, cx| {
                                if let Some(page) = s.pages.get_mut(&slot) {
                                    page.members_popover_open = false;
                                }
                                cx.notify();
                            });
                        },
                        Some(Rc::new(move |_, cx| {
                            let _ = customize_weak.update(cx, |s, cx| {
                                if let Some(page) = s.pages.get_mut(&slot) {
                                    page.members_popover_open = false;
                                }
                                cx.emit(LauncherEvent::OpenSpaceLivery {
                                    space_id: customize_space.clone(),
                                });
                                cx.notify();
                            });
                        })),
                        cx,
                    )
                });
                (members_pill, members_popover)
            })
            .unwrap_or_else(|| {
                let ghost = exiting_members.as_deref().and_then(|members| {
                    member_faces_bare_exiting(slot.element_key(), exit_gen, members, cx)
                });
                (ghost, None)
            });

        let menu = open.then(|| {
            self.render_place_menu(
                slot,
                group,
                tab,
                current_local.map(Path::to_path_buf),
                &local_roots,
                &cloud_projects,
                &identities,
                active_cloud_id.as_deref(),
                &expanded,
                trigger_bounds,
                menu_focus,
                menu_scroll,
                cx,
            )
        });
        Some(PlaceBarParts {
            trigger,
            menu,
            members_pill,
            members_popover,
            banner,
            star_members,
            activity_buckets,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn render_place_menu(
        &self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        current_local: Option<PathBuf>,
        local_roots: &[(PathBuf, String)],
        cloud_projects: &[CloudEntry],
        identities: &HashMap<String, ComputerIdentity>,
        active_cloud_id: Option<&str>,
        expanded: &HashSet<PathBuf>,
        trigger_bounds: Rc<Cell<Bounds<Pixels>>>,
        menu_focus: FocusHandle,
        menu_scroll: ScrollHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let hosted = active_cloud_id.is_some();
        let cloud_on = self
            .preferences
            .as_ref()
            .is_some_and(|prefs| crate::features::flags::cloud_enabled(prefs, cx));
        let signed_in = matches!(user_account::state(cx), UserAccountState::SignedIn { .. });
        let cloud_machines: Vec<CloudMachine> = if (cloud_on && signed_in) || hosted {
            crate::features::cloud::global_machines_read(cx)
                .map(|m| m.machines().to_vec())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let cloud_ready = hosted || !cloud_projects.is_empty() || !cloud_machines.is_empty();

        let ink = t.text;
        let ink_2 = theme::mix(t.text, t.muted, 0.58);
        let muted = t.muted;
        let subtle = t.subtle;
        let line_color = if t.dark {
            theme::alpha(t.border_strong, 0.85)
        } else {
            theme::mix(t.border_strong, t.divider, 0.5)
        };
        let row_hover_bg = theme::alpha(t.hover, 0.78);
        let selected_bg = if t.dark {
            t.selected
        } else {
            theme::alpha(t.hover, 0.94)
        };
        let caret_hover_bg = if t.dark {
            theme::alpha(t.text, 0.12)
        } else {
            theme::mix(t.hover, t.border, 0.45)
        };

        let mut row_counter: usize = 0;
        let colors = (
            ink,
            muted,
            subtle,
            line_color,
            row_hover_bg,
            selected_bg,
            caret_hover_bg,
        );

        let local_group = self.render_local_place_group(
            slot,
            group,
            tab,
            current_local.as_deref(),
            local_roots,
            identities,
            hosted,
            expanded,
            &mut row_counter,
            colors,
            cx,
        );
        let peers = self.remote_place_groups(slot, colors, cx);
        let cloud_group = self.render_cloud_place_group(
            slot,
            group,
            tab,
            cloud_ready,
            cloud_projects,
            identities,
            active_cloud_id,
            (ink, ink_2, muted, subtle, row_hover_bg, selected_bg),
            cx,
        );

        let bounds = trigger_bounds.get();
        let anchor_pos = point(bounds.left(), bounds.bottom() + px(8.));
        let out_bounds = trigger_bounds;
        let this_out = cx.weak_entity();
        let this_key = cx.weak_entity();

        let frame = SurfaceFrame::menu(("launcher-folder-menu", slot.element_key()))
            .debug_selector(|| "launcher-folder-menu".into())
            .radius(12.)
            .w(px(PLACE_MENU_WIDTH))
            .p(px(visuals::spacing().inline))
            .absorb_mouse_down()
            .track_focus(&menu_focus)
            .on_key_down(move |event, window, cx| {
                if event.keystroke.key.eq_ignore_ascii_case("escape") {
                    cx.stop_propagation();
                    let _ = this_key.update(cx, |s, cx| {
                        s.close_place_menu(slot, cx);
                        s.focus_page(slot, group, tab, window, cx);
                    });
                }
            })
            .on_mouse_down_out(move |event, _, cx| {
                // Clicking the trigger itself toggles closed in the trigger's own
                // `on_click`, avoiding a close-then-immediately-reopen race.
                if out_bounds.get().contains(&event.position) {
                    return;
                }
                let _ = this_out.update(cx, |s, cx| s.close_place_menu(slot, cx));
            })
            .child(
                div()
                    .id(("launcher-place-list-wrap", slot.element_key()))
                    .relative()
                    .w_full()
                    .child(
                        v_flex()
                            .id(("launcher-place-list", slot.element_key()))
                            .w_full()
                            .max_h(px(PLACE_MENU_MAX_HEIGHT))
                            .overflow_y_scroll()
                            .track_scroll(&menu_scroll)
                            .child(local_group)
                            .children(peers)
                            .child(cloud_group),
                    )
                    .child(crate::ui::scrollbar::vertical(
                        ("launcher-place-scrollbar", slot.element_key()),
                        &menu_scroll,
                    )),
            );

        deferred(
            Positioner::corner(Anchor::TopLeft, anchor_pos)
                .margin(px(12.))
                .occlude()
                .child(frame),
        )
        .with_priority(POPUP_PRIORITY)
        .into_any_element()
    }

    // A peer grants individual paths. Neither its machine row nor a
    // file-only folder can be used as an Agent working directory.
    fn remote_place_groups(
        &self,
        slot: LauncherSlot,
        (ink, muted, subtle, line, hover, _, _): (Rgba, Rgba, Rgba, Rgba, Rgba, Rgba, Rgba),
        cx: &Context<Self>,
    ) -> Vec<Div> {
        use crate::ui::components::tooltip;
        let mut groups = Vec::new();
        if !self
            .preferences
            .as_ref()
            .is_some_and(|prefs| crate::features::flags::host_devices_enabled(prefs, cx))
        {
            return groups;
        }
        let (Some(catalog), Some(sessions), Some(account)) = (
            crate::features::hosts::current(cx),
            self.sessions.as_ref().and_then(WeakEntity::upgrade),
            crate::app::cloud_authority::account_key(cx),
        ) else {
            return groups;
        };
        let generation = sessions.read(cx).context().generation();
        let m = theme::ty();
        for host in catalog.others().filter(|host| catalog.reachable(host, cx)) {
            let mut paths: Vec<_> = host.shared_paths().collect();
            if paths.is_empty() {
                continue;
            }
            paths.sort_by_cached_key(|p| (!p.is_home, p.name.to_lowercase(), p.id.clone()));
            let mut section = v_flex().w_full().child(
                h_flex()
                    .relative()
                    .items_center()
                    .w_full()
                    .h(px(MACHINE_ROW_HEIGHT))
                    .px(px(visuals::spacing().normal))
                    .text_size(px(m.left.content))
                    .text_color(ink)
                    .child(down_stub(0, MACHINE_ROW_HEIGHT, line))
                    .child(icon_slot(
                        ComputerMark::from_identity(&ComputerIdentity::local_default()).size(16.),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(catalog.device_label(host)),
                    )
                    .child(
                        div()
                            .text_size(px(m.left.meta))
                            .text_color(muted)
                            .child(catalog.machine_detail(host, true)),
                    ),
            );
            let count = paths.len();
            for (i, path) in paths.into_iter().enumerate() {
                let device = host.id.clone();
                let folder = path.id.clone();
                let authority = account.clone();
                let selector = format!("place-path-{device}-{folder}");
                let name = host.path_label(path);
                let hint = catalog
                    .path_hint(&device, &folder)
                    .unwrap_or_else(|| name.clone());
                let guide = if i + 1 == count {
                    Guide::Elbow
                } else {
                    Guide::Tee
                };
                let row = h_flex()
                    .id(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .relative()
                    .items_center()
                    .w_full()
                    .h(px(ROW_HEIGHT))
                    .px(px(visuals::spacing().normal))
                    .rounded(px(visuals::corners().field))
                    .text_size(px(m.left.content))
                    .text_color(if path.agent() { ink } else { muted })
                    .tooltip(tooltip(hint))
                    .child(render_guides(&[guide], line))
                    .child(icon_slot(
                        Icon::product(ProductIcon::Folder)
                            .with_size(px(14.))
                            .color(subtle),
                    ))
                    .child(div().flex_1().min_w_0().truncate().child(name));
                section = section.child(if path.agent() {
                    row.cursor(theme::clickable_cursor())
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.close_place_menu(slot, cx);
                            cx.emit(LauncherEvent::SelectRemotePath {
                                device: device.clone(),
                                folder: folder.clone(),
                                authority: authority.clone(),
                                generation,
                            });
                        }))
                } else {
                    row.child(
                        div()
                            .text_size(px(m.left.meta))
                            .child(tr("hosts.paths.filesOnly")),
                    )
                });
            }
            groups.push(section);
        }
        groups
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn render_local_place_group(
        &self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        current_local: Option<&Path>,
        local_roots: &[(PathBuf, String)],
        identities: &HashMap<String, ComputerIdentity>,
        hosted: bool,
        expanded: &HashSet<PathBuf>,
        row_counter: &mut usize,
        colors: (Rgba, Rgba, Rgba, Rgba, Rgba, Rgba, Rgba),
        cx: &mut Context<Self>,
    ) -> Div {
        let m = theme::ty();
        let (ink, muted, subtle, line_color, row_hover_bg, selected_bg, _) = colors;
        let local_identity = identities
            .get("local")
            .cloned()
            .unwrap_or_else(ComputerIdentity::local_default);
        let local_name = local_identity
            .name
            .clone()
            .unwrap_or_else(|| this_machine_label().to_owned());
        let local_machine_selected = !hosted && current_local.is_none();
        let home = crate::platform::paths::home_dir();
        let local_machine_row = h_flex()
            .id(("place-machine-local", slot.element_key()))
            .debug_selector(|| "place-machine-local".into())
            .relative()
            .w_full()
            .h(px(MACHINE_ROW_HEIGHT))
            .px(px(visuals::spacing().normal))
            .items_center()
            .rounded(px(visuals::corners().field))
            .text_size(px(m.left.content))
            .line_height(px(m.left.line_height))
            .text_color(ink)
            .when(local_machine_selected, |d| d.bg(selected_bg))
            .cursor(theme::clickable_cursor())
            .hover(move |s| {
                s.bg(if local_machine_selected {
                    selected_bg
                } else {
                    row_hover_bg
                })
            })
            .child(down_stub(0, MACHINE_ROW_HEIGHT, line_color))
            .child(icon_slot(
                ComputerMark::from_identity(&local_identity)
                    .size(16.)
                    .still(true),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(local_name),
            )
            .child(
                div()
                    .ml(px(visuals::spacing().inline))
                    .flex_none()
                    .when(!local_machine_selected, |d| d.invisible())
                    .child(Icon::new("check").with_size(px(15.)).stroke(1.9).color(ink)),
            )
            .on_click(cx.listener(move |s, _, window, cx| {
                s.select_local_place(slot, group, tab, home.clone(), window, cx);
            }));

        let mut local_group = v_flex().w_full().child(local_machine_row);
        for (root_path, root_name) in local_roots {
            let children = self.place_dirs.get(root_path);
            let has_children = children.is_some_and(|list| !list.is_empty());
            let is_open = expanded.contains(root_path);
            let row = self.render_local_folder_row(
                slot,
                group,
                tab,
                root_path,
                root_name,
                1,
                &[Guide::Tee],
                has_children,
                is_open,
                !hosted && current_local == Some(root_path.as_path()),
                row_counter,
                colors,
                cx,
            );
            local_group = local_group.child(row);
            if is_open && let Some(kids) = children {
                let branch_rows = self.render_local_branch(
                    slot,
                    group,
                    tab,
                    kids,
                    2,
                    &[Guide::Pipe],
                    current_local,
                    hosted,
                    expanded,
                    row_counter,
                    colors,
                    cx,
                );
                local_group = local_group.children(branch_rows);
            }
        }
        let add_local_row = h_flex()
            .id(("place-local-add", slot.element_key()))
            .debug_selector(|| "place-local-add-folder".into())
            .relative()
            .w_full()
            .h(px(ROW_HEIGHT))
            .px(px(visuals::spacing().normal))
            .items_center()
            .rounded(px(visuals::corners().field))
            .text_size(px(m.left.content))
            .line_height(px(m.left.line_height))
            .text_color(muted)
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(row_hover_bg))
            .child(render_guides(&[Guide::Elbow], line_color))
            .child(icon_slot(
                Icon::new("plus")
                    .with_size(px(14.))
                    .stroke(1.7)
                    .color(subtle),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(tr("puppytwo.place.addFolder")),
            )
            .on_click(cx.listener(move |s, _, window, cx| {
                s.close_place_menu(slot, cx);
                s.choose_draft_folder(slot, group, tab, window, cx);
            }));
        local_group.child(add_local_row)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn render_cloud_place_group(
        &self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        cloud_ready: bool,
        cloud_projects: &[CloudEntry],
        identities: &HashMap<String, ComputerIdentity>,
        active_cloud_id: Option<&str>,
        (ink, ink_2, muted, subtle, row_hover_bg, selected_bg): (
            Rgba,
            Rgba,
            Rgba,
            Rgba,
            Rgba,
            Rgba,
        ),
        cx: &mut Context<Self>,
    ) -> Div {
        let t = cx.palette();
        let m = theme::ty();
        let mut cloud_group = v_flex()
            .w_full()
            .mt(px(visuals::spacing().inline))
            .pt(px(visuals::spacing().inline))
            .border_t_1()
            .border_color(t.divider);

        if !cloud_ready {
            let setup_row = h_flex()
                .id(("place-cloud-setup", slot.element_key()))
                .debug_selector(|| "place-cloud-setup".into())
                .relative()
                .w_full()
                .h(px(MACHINE_ROW_HEIGHT))
                .px(px(visuals::spacing().normal))
                .items_center()
                .rounded(px(visuals::corners().field))
                .text_size(px(m.left.content))
                .line_height(px(m.left.line_height))
                .text_color(ink)
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(row_hover_bg))
                .child(icon_slot(
                    Icon::product(ProductIcon::Cloud)
                        .with_size(px(16.))
                        .stroke(1.6)
                        .color(ink_2),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(cloud_computer_label()),
                )
                .child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap(px(visuals::spacing().micro))
                        .text_size(px(m.ui.caption))
                        .text_color(muted)
                        .child(tr("puppytwo.place.setUp"))
                        .child(
                            Icon::new("chevron-right")
                                .with_size(px(13.))
                                .stroke(1.8)
                                .color(muted),
                        ),
                )
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.close_place_menu(slot, cx);
                    cx.emit(LauncherEvent::SetupCloudComputer);
                }));
            return cloud_group.child(setup_row);
        }

        let creating_machine = self
            .cloud_catalog
            .as_ref()
            .and_then(|c| c.read(cx).creating.clone());
        let mut creating_matched = false;
        let mut cloud_list = v_flex()
            .w_full()
            .debug_selector(|| "place-machine-cloud".into());

        if let Some(cm) = creating_machine.as_ref()
            && !cm
                .project_id
                .as_deref()
                .is_some_and(|pid| cloud_projects.iter().any(|e| e.id == pid))
        {
            let identity = ComputerIdentity {
                name: Some(cm.name.clone()),
                shape: cm.shape,
                color: cm.color,
                banner_color: None,
                banner: None,
            };
            let key = cm
                .project_id
                .clone()
                .unwrap_or_else(|| "__creating__".to_owned());
            let row = self.render_creating_cloud_row(
                slot,
                ("place-cloud-creating", slot.element_key()),
                format!("place-cloud-project:{key}"),
                format!("place-cloud-creating-placeholder-{}", slot.element_key()),
                &identity,
                cm.name.clone(),
                (ink, muted, subtle, row_hover_bg),
                cx,
            );
            cloud_list = cloud_list.child(row);
            creating_matched = true;
        }

        for (proj_idx, entry) in cloud_projects.iter().enumerate() {
            let fallback = ComputerIdentity::local_default();
            let identity = identities.get(&entry.id).unwrap_or(&fallback);
            let display_name = identity.name.clone().unwrap_or_else(|| entry.name.clone());
            let is_creating = !creating_matched
                && creating_machine
                    .as_ref()
                    .and_then(|cm| cm.project_id.as_deref())
                    == Some(entry.id.as_str());
            let selector = format!("place-cloud-project:{}", entry.id);
            let row_id = (
                "place-cloud-project",
                slot.element_key() * 256 + proj_idx as u64,
            );
            if is_creating {
                let row = self.render_creating_cloud_row(
                    slot,
                    row_id,
                    selector,
                    format!("place-cloud-creating-{}-{proj_idx}", slot.element_key()),
                    identity,
                    display_name,
                    (ink, muted, subtle, row_hover_bg),
                    cx,
                );
                cloud_list = cloud_list.child(row);
                continue;
            }
            let row = self.render_ready_cloud_row(
                slot,
                group,
                tab,
                row_id,
                selector,
                proj_idx,
                entry.id.clone(),
                identity,
                display_name,
                active_cloud_id == Some(entry.id.as_str()),
                (ink, muted, row_hover_bg, selected_bg),
                cx,
            );
            cloud_list = cloud_list.child(row);
        }

        let add_cloud_row = h_flex()
            .id(("place-cloud-add", slot.element_key()))
            .debug_selector(|| "place-cloud-add-folder".into())
            .relative()
            .w_full()
            .h(px(ROW_HEIGHT))
            .px(px(visuals::spacing().normal))
            .mt(px(visuals::spacing().micro))
            .items_center()
            .rounded(px(visuals::corners().field))
            .text_size(px(m.left.content))
            .line_height(px(m.left.line_height))
            .text_color(muted)
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(row_hover_bg))
            .child(icon_slot(
                Icon::new("plus")
                    .with_size(px(14.))
                    .stroke(1.7)
                    .color(subtle),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(tr("puppytwo.place.newCloudMachine")),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                s.close_place_menu(slot, cx);
                cx.emit(LauncherEvent::AddCloudFolder);
            }));
        cloud_list = cloud_list.child(add_cloud_row);
        cloud_group = cloud_group.child(cloud_list);
        cloud_group
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn render_creating_cloud_row(
        &self,
        slot: LauncherSlot,
        row_id: (&'static str, u64),
        selector: String,
        spinner_id: String,
        identity: &ComputerIdentity,
        display_name: String,
        (ink, muted, subtle, row_hover_bg): (Rgba, Rgba, Rgba, Rgba),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let m = theme::ty();
        let badge = tr("ade.newMachine.creatingBadge");
        let leading = ComputerMark::from_identity(identity).size(16.).still(true);
        h_flex()
            .id(row_id)
            .debug_selector(move || selector.clone())
            .relative()
            .w_full()
            .h(px(MACHINE_ROW_HEIGHT))
            .px(px(visuals::spacing().normal))
            .items_center()
            .rounded(px(visuals::corners().field))
            .text_size(px(m.left.content))
            .line_height(px(m.left.line_height))
            .text_color(muted)
            .opacity(0.75)
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(row_hover_bg))
            .child(icon_slot(div().opacity(0.6).child(leading)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(display_name),
            )
            .child(
                h_flex()
                    .ml(px(visuals::spacing().inline))
                    .flex_none()
                    .items_center()
                    .gap(px(visuals::spacing().tight))
                    .child(Spinner::new(
                        SharedString::from(spinner_id),
                        theme::alpha(muted, 0.35),
                        ink,
                    ))
                    .child(
                        div()
                            .text_size(px(m.ui.caption))
                            .text_color(subtle)
                            .child(badge),
                    ),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                s.close_place_menu(slot, cx);
                cx.emit(LauncherEvent::ShowCreatingMachineStatus);
            }))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn render_ready_cloud_row(
        &self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        row_id: (&'static str, u64),
        selector: String,
        proj_idx: usize,
        project_id: String,
        identity: &ComputerIdentity,
        display_name: String,
        selected: bool,
        (ink, muted, row_hover_bg, selected_bg): (Rgba, Rgba, Rgba, Rgba),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = cx.palette();
        let m = theme::ty();
        let leading = ComputerMark::from_identity(identity).size(16.).still(true);
        let connecting = self.pool.is_connecting(&project_id);
        let status: AnyElement = if connecting {
            Spinner::new(
                SharedString::from(format!(
                    "place-cloud-connecting-{}-{proj_idx}",
                    slot.element_key()
                )),
                theme::alpha(muted, 0.35),
                ink,
            )
            .into_any_element()
        } else {
            status_dot(t.success).into_any_element()
        };
        h_flex()
            .id(row_id)
            .debug_selector(move || selector.clone())
            .relative()
            .w_full()
            .h(px(MACHINE_ROW_HEIGHT))
            .px(px(visuals::spacing().normal))
            .items_center()
            .rounded(px(visuals::corners().field))
            .text_size(px(m.left.content))
            .line_height(px(m.left.line_height))
            .text_color(ink)
            .when(selected, |d| d.bg(selected_bg))
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(if selected { selected_bg } else { row_hover_bg }))
            .child(icon_slot(leading))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(visuals::spacing().inline))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(display_name),
                    )
                    .child(status),
            )
            .child(
                div()
                    .ml(px(visuals::spacing().inline))
                    .flex_none()
                    .when(!selected, |d| d.invisible())
                    .child(Icon::new("check").with_size(px(15.)).stroke(1.9).color(ink)),
            )
            .on_click(cx.listener(move |s, _, window, cx| {
                s.select_cloud_place(slot, group, tab, project_id.clone(), window, cx);
            }))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_local_branch(
        &self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        entries: &[SubfolderEntry],
        depth: usize,
        prefix_guides: &[Guide],
        current_local: Option<&Path>,
        hosted: bool,
        expanded: &HashSet<PathBuf>,
        row_counter: &mut usize,
        colors: (Rgba, Rgba, Rgba, Rgba, Rgba, Rgba, Rgba),
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out = Vec::new();
        let len = entries.len();
        for (i, entry) in entries.iter().enumerate() {
            let last = i + 1 == len;
            let mut row_guides = prefix_guides.to_vec();
            row_guides.push(if last { Guide::Elbow } else { Guide::Tee });
            let children = self.place_dirs.get(&entry.path);
            let has_children = children.map_or(entry.has_children, |list| !list.is_empty());
            let is_open = expanded.contains(&entry.path);
            let selected = !hosted && current_local == Some(entry.path.as_path());
            out.push(self.render_local_folder_row(
                slot,
                group,
                tab,
                &entry.path,
                &entry.name,
                depth,
                &row_guides,
                has_children,
                is_open,
                selected,
                row_counter,
                colors,
                cx,
            ));
            if is_open && let Some(kids) = children {
                let mut child_prefix = prefix_guides.to_vec();
                child_prefix.push(if last { Guide::Blank } else { Guide::Pipe });
                out.extend(self.render_local_branch(
                    slot,
                    group,
                    tab,
                    kids,
                    depth + 1,
                    &child_prefix,
                    current_local,
                    hosted,
                    expanded,
                    row_counter,
                    colors,
                    cx,
                ));
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn render_local_folder_row(
        &self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        path: &Path,
        name: &str,
        depth: usize,
        guides: &[Guide],
        has_children: bool,
        is_open: bool,
        selected: bool,
        row_counter: &mut usize,
        (ink, muted, subtle, line_color, row_hover_bg, selected_bg, caret_hover_bg): (
            Rgba,
            Rgba,
            Rgba,
            Rgba,
            Rgba,
            Rgba,
            Rgba,
        ),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let m = theme::ty();
        let idx = *row_counter;
        *row_counter += 1;
        let row_group = SharedString::from(format!("place-row-{}-{idx}", slot.element_key()));
        let row_selector = format!("place-local-folder:{}", path.display());
        let caret_selector = format!("place-local-caret:{}", path.display());
        let pick_path = path.to_path_buf();
        let toggle_path = path.to_path_buf();
        let show_down = is_open
            && self
                .place_dirs
                .get(path)
                .is_some_and(|kids| !kids.is_empty());

        let caret: AnyElement = if has_children {
            let icon = Icon::new("chevron-right")
                .with_size(px(13.))
                .stroke(1.8)
                .color(subtle)
                .when(is_open, |i| i.rotate(std::f32::consts::FRAC_PI_2));
            let mut button = div()
                .id(("place-caret", slot.element_key() * 4096 + idx as u64))
                .debug_selector(move || caret_selector.clone())
                .w(px(20.))
                .h(px(20.))
                .ml(px(visuals::spacing().tight))
                .mr(px(-visuals::spacing().tight))
                .rounded(px(visuals::corners().control))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .cursor(theme::clickable_cursor())
                .hover(move |s| s.bg(caret_hover_bg))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |s, _, _, cx| {
                    cx.stop_propagation();
                    s.toggle_place_expanded(slot, toggle_path.clone(), cx);
                }))
                .child(icon);
            if !is_open {
                button = button
                    .invisible()
                    .group_hover(row_group.clone(), |s| s.visible());
            }
            button.into_any_element()
        } else {
            div()
                .w(px(20.))
                .h(px(20.))
                .ml(px(visuals::spacing().tight))
                .mr(px(-visuals::spacing().tight))
                .flex_none()
                .into_any_element()
        };

        h_flex()
            .id(("place-local-row", slot.element_key() * 4096 + idx as u64))
            .debug_selector(move || row_selector.clone())
            .group(row_group)
            .relative()
            .w_full()
            .h(px(ROW_HEIGHT))
            .px(px(visuals::spacing().normal))
            .items_center()
            .rounded(px(visuals::corners().field))
            .text_size(px(m.left.content))
            .line_height(px(m.left.line_height))
            .text_color(ink)
            .when(selected, |d| d.bg(selected_bg))
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(if selected { selected_bg } else { row_hover_bg }))
            .when(show_down, |d| {
                d.child(down_stub(depth, ROW_HEIGHT, line_color))
            })
            .child(render_guides(guides, line_color))
            .child(icon_slot(
                Icon::product(ProductIcon::Folder)
                    .with_size(px(15.))
                    .stroke(1.6)
                    .color(muted),
            ))
            .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
            .child(
                div()
                    .ml(px(visuals::spacing().inline))
                    .flex_none()
                    .when(!selected, |d| d.invisible())
                    .child(Icon::new("check").with_size(px(15.)).stroke(1.9).color(ink)),
            )
            .child(caret)
            .on_click(cx.listener(move |s, _, window, cx| {
                s.select_local_place(slot, group, tab, pick_path.clone(), window, cx);
            }))
            .into_any_element()
    }
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/agent_bench/place.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/integration/po_app/app/agent_bench/place.rs"]
mod integration_tests;
