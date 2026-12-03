//! Finder-style 3-view file browser (`Icons` Grid, `List`, `Outline` Tree)
//! mounted inside the ADE View right-sidebar [`ContextDrawer`](super::context_drawer::ContextDrawer)
//! (`ade-computer-identity` v2.1).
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
mod artwork;
mod state;
mod views;

use self::state::{BrowserNav, filter_items};
use crate::{
    app::{
        explorer::{Explorer, ExplorerSession},
        fill,
    },
    features::settings::{AdeFilesView, PreferencesStore},
    localization::t as tr,
    ui::{
        appearance::ActiveAppearance as _,
        form_input::{InputEvent, TextInput},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
};

/// User actions emitted upward to `ContextDrawer` -> `RightSidebar`.
pub(super) enum FilesBrowserEvent {
    OpenFile(PathBuf),
}

/// Finder-style 3-view browser entity over the window's shared `Explorer`.
pub(super) struct FilesBrowser {
    explorer: Entity<Explorer>,
    session: Entity<ExplorerSession>,
    preferences: Entity<PreferencesStore>,
    nav: BrowserNav,
    hosted_project: Option<String>,
    pane_width: Rc<Cell<f32>>,
    search_open: bool,
    search_input: Option<Entity<TextInput>>,
    search_query: String,
    _search_sub: Option<Subscription>,
}

impl EventEmitter<FilesBrowserEvent> for FilesBrowser {}

impl FilesBrowser {
    pub fn new(
        explorer: Entity<Explorer>,
        preferences: Entity<PreferencesStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = explorer.read(cx).session().clone();
        let mut nav = BrowserNav::default();
        nav.sync_tree(session.read(cx).tree());
        cx.observe(&session, |s, session, cx| {
            let tree = session.read(cx).tree();
            if s.nav.sync_tree(tree) {
                s.search_open = false;
                s.search_query.clear();
            }
            cx.notify();
        })
        .detach();
        cx.observe(&preferences, |_, _, cx| cx.notify()).detach();
        let machines = crate::features::cloud::global_machines(cx);
        cx.observe(&machines, |_, _, cx| cx.notify()).detach();
        Self {
            explorer,
            session,
            preferences,
            nav,
            hosted_project: None,
            pane_width: Rc::new(Cell::new(560.)),
            search_open: false,
            search_input: None,
            search_query: String::new(),
            _search_sub: None,
        }
    }

    pub fn set_hosted_project(&mut self, hosted_project: Option<String>, cx: &mut Context<Self>) {
        if self.hosted_project != hosted_project {
            self.hosted_project = hosted_project;
            cx.notify();
        }
    }

    /// Current persisted view mode (`Grid` | `List` | `Tree`).
    pub fn view_mode(&self, cx: &App) -> AdeFilesView {
        self.preferences.read(cx).state.ade_files_view
    }

    /// Persists the chosen Finder view mode so the next open remembers it.
    pub(super) fn set_view_mode(&mut self, mode: AdeFilesView, cx: &mut Context<Self>) {
        if self.view_mode(cx) == mode {
            return;
        }
        if mode == AdeFilesView::Tree {
            self.search_open = false;
            self.search_query.clear();
        }
        self.preferences.update(cx, |store, cx| {
            store.change(|p| p.ade_files_view = mode, cx);
        });
        cx.notify();
    }

    /// Label shown on the `< {folder}` button when a document is open in Preview.
    pub fn preview_return_label(&self, opened_path: &Path, cx: &App) -> String {
        let root_name = self.root_name(cx);
        let tree_mode = self.view_mode(cx) == AdeFilesView::Tree;
        self.nav
            .preview_return_label(opened_path, &root_name, tree_mode)
    }

    fn root_name(&self, cx: &App) -> String {
        let session = self.session.read(cx);
        if let Some(name) = session
            .switching_target()
            .or_else(|| session.preview_target())
            .and_then(|t| t.display_name())
        {
            return name;
        }
        session
            .workspace()
            .map(|ws| ws.name().to_owned())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| tr("puppytwo.inspector.files").to_owned())
    }

    pub(super) fn navigate_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.nav.go(path.clone()) {
            return;
        }
        self.search_query.clear();
        if let Some(input) = &self.search_input {
            input.update(cx, |i, cx| i.clear(cx));
        }
        self.session.update(cx, |s, cx| {
            s.ensure_loaded(&path, cx);
        });
        cx.notify();
    }

    pub(super) fn go_back(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.nav.go_back() else {
            return;
        };
        self.search_query.clear();
        self.session.update(cx, |s, cx| {
            s.ensure_loaded(&target, cx);
        });
        cx.notify();
    }

    pub(super) fn go_forward(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.nav.go_forward() else {
            return;
        };
        self.search_query.clear();
        self.session.update(cx, |s, cx| {
            s.ensure_loaded(&target, cx);
        });
        cx.notify();
    }

    pub(super) fn activate_entry(&mut self, path: PathBuf, folder: bool, cx: &mut Context<Self>) {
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
        if let Some(input) = &self.search_input {
            input.update(cx, |i, cx| i.clear(cx));
        }
        cx.notify();
    }
}

impl Render for FilesBrowser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.palette();
        let view_mode = self.view_mode(cx);
        let tree_mode = view_mode == AdeFilesView::Tree;
        let root_name = self.root_name(cx);
        let title = self.nav.folder_title(&root_name, tree_mode);

        let (switching_target, switching_error) = {
            let session = self.session.read(cx);
            (
                session.switching_target().cloned(),
                session
                    .switching_error()
                    .map(|(t, msg)| (t.clone(), msg.to_owned())),
            )
        };
        let effective_title = if switching_target.is_some() {
            root_name.clone()
        } else {
            title
        };

        let (body, item_count): (AnyElement, Option<usize>) =
            if let Some((_, err)) = switching_error {
                (self.render_switching_error(err, cx), None)
            } else if switching_target.is_some() {
                (self.render_switching_skeleton(view_mode, cx), None)
            } else if tree_mode {
                (
                    div()
                        .id("ade-files-tree")
                        .debug_selector(|| "ade-files-tree".into())
                        .size_full()
                        .child(self.explorer.clone().cached(fill()))
                        .into_any_element(),
                    None,
                )
            } else {
                let (current_error, loaded) = {
                    let session = self.session.read(cx);
                    let tree = session.tree();
                    let current_error = (!self.nav.current.as_os_str().is_empty())
                        .then(|| tree.find(&self.nav.current).and_then(|n| n.error.clone()))
                        .flatten();
                    let loaded = tree.visible_children(&self.nav.current).map(|children| {
                        filter_items(children, &self.search_query)
                            .into_iter()
                            .cloned()
                            .collect::<Vec<_>>()
                    });
                    (current_error, loaded)
                };
                match loaded {
                    None => (
                        self.render_state_body(current_error.is_none(), current_error, false, cx),
                        None,
                    ),
                    Some(items) => {
                        let filtered = !self.search_query.trim().is_empty();
                        let count = items.len();
                        let content = if items.is_empty() {
                            self.render_state_body(false, current_error, filtered, cx)
                        } else if view_mode == AdeFilesView::Grid {
                            self.render_grid(&items, cx)
                        } else {
                            self.render_list(&items, cx)
                        };
                        (content, Some(count))
                    }
                }
            };

        v_flex()
            .id("ade-files-browser")
            .debug_selector(|| "ade-files-browser".into())
            .size_full()
            .min_h_0()
            .bg(t.canvas)
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" && s.search_open {
                    cx.stop_propagation();
                    s.close_search(window, cx);
                }
            }))
            .child(self.render_toolbar(view_mode, effective_title, cx))
            .children(self.render_search_bar(cx))
            .child(div().relative().flex_1().min_h_0().w_full().child(body))
            .child(self.render_pathbar(view_mode, root_name, item_count, cx))
            .into_any_element()
    }
}
