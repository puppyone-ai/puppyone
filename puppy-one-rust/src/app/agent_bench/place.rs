//! Where a new chat works, under the first screen's prompt: the machine
//! (this computer) and, only when the user picks one, a folder. Without a
//! folder the chat works in the home folder; the folder is the chat's own
//! fact and never decides where it sits in the left sidebar.
use super::*;
use crate::localization::t as tr;
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{AnchoredMenu, Menu, MenuItem, MenuVariant, ProductIcon};
use gpui_kit::base::h_flex;
use std::path::Path;

/// Recent folders the menu offers.
const RECENT_FOLDERS: usize = 8;

/// The machine's name as the user's computer calls itself.
pub(crate) fn this_machine_label() -> &'static str {
    let os = crate::platform::conventions::Conventions::current().os;
    tr(if os == crate::platform::os::Os::Macos {
        "puppytwo.machine.thisMac"
    } else {
        "puppytwo.machine.thisComputer"
    })
}

impl AgentBenchLauncher {
    /// A fresh launcher tab of the global container whose chat will work in
    /// `root`, focused. Never reuses another launcher: each is its own row.
    pub(crate) fn open_blank_chat(
        &mut self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Id, Id)> {
        self.hosted.close();
        let workbench = self.workbench.upgrade()?;
        let (group, tab) = workbench.update(cx, |wb, cx| {
            wb.open_tab_for_project(root.clone(), false, cx)
        })?;
        self.follow_root(root, cx);
        self.focus_page(
            LauncherSlot::of(group, Some(tab)),
            group,
            Some(tab),
            window,
            cx,
        );
        cx.notify();
        Some((group, tab))
    }

    /// The Agent a new chat starts on, as its product mark.
    pub(crate) fn draft_icon_key(&self) -> Option<&'static str> {
        self.active_installation().map(|i| i.runtime.icon_key())
    }

    /// A chat is about to open in `root`: the Agent host may use it.
    pub(crate) fn allow_root(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.follow_root(root, cx);
    }

    /// The launcher now works for `root`: the Agent host may use it and the
    /// composer's pickers inspect the Agent there.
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
        if self.shown.roots != roots {
            self.shown.roots = roots.clone();
            self.chats.set_roots(roots);
        }
        self.ensure_recent_watch(cx);
        self.ensure_active_inspection(cx);
    }

    /// The launcher `tab` will start its chat in `root`; a chosen folder is
    /// remembered among the recent ones. Whether the tab now works there.
    pub(super) fn set_draft_folder(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Id,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(workbench) = self.workbench.upgrade() else {
            return false;
        };
        let moved = workbench.update(cx, |wb, cx| wb.set_launcher_root(tab, root.clone(), cx));
        if moved {
            self.follow_root(root.clone(), cx);
        }
        if root != crate::platform::paths::home_dir()
            && let Some(store) = self.preferences.clone()
        {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            store.update(cx, |store, cx| {
                store.change(
                    |p| p.add_recent_projects(std::slice::from_ref(&root), now),
                    cx,
                )
            });
        }
        self.focus_page(slot, group, Some(tab), window, cx);
        moved
    }

    fn choose_draft_folder(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Id,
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
            let root = path.canonicalize().unwrap_or(path);
            let _ = this.update_in(cx, |s, window, cx| {
                s.set_draft_folder(slot, group, tab, root, window, cx)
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
        recent.sort_by(|a, b| b.opened_at.cmp(&a.opened_at));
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

    /// The row under a new chat's prompt: the machine, then the folder
    /// picker. Only a launcher tab of the window's global tabs has one.
    pub(super) fn place_row(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        root: Option<&Path>,
        global: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // Drawn inside the workbench's own update: it is never read here.
        let tab = tab?;
        if self.hosted.is_open() || !global {
            return None;
        }
        let t = cx.palette();
        let size = theme::ty().ui.meta;
        let home = crate::platform::paths::home_dir();
        let folder = root.filter(|r| *r != home.as_path());
        let menu_at = self.pages.get(&slot).and_then(|p| p.place_menu);
        let machine = h_flex()
            .debug_selector(|| "launcher-machine".into())
            .h(px(28.))
            .px(px(8.))
            .gap(px(7.))
            .items_center()
            .text_color(t.subtle)
            .child(
                Icon::product(ProductIcon::Local)
                    .small()
                    .stroke(1.7)
                    .color(t.subtle),
            )
            .child(this_machine_label());
        let label = folder.map_or_else(|| tr("puppytwo.place.noFolder").to_owned(), folder_name);
        let picker = h_flex()
            .id(("launcher-folder", slot.element_key()))
            .debug_selector(|| "launcher-folder".into())
            .h(px(28.))
            .px(px(8.))
            .gap(px(7.))
            .items_center()
            .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
            .text_color(if menu_at.is_some() { t.text } else { t.muted })
            .when(menu_at.is_some(), |d| d.bg(t.hover))
            .cursor(theme::clickable_cursor())
            .hover(|s| s.bg(t.hover).text_color(t.text))
            .tooltip(crate::ui::components::tooltip(folder.map_or_else(
                || tr("puppytwo.place.noFolderDetail").to_owned(),
                |f| f.display().to_string(),
            )))
            .child(
                Icon::product(ProductIcon::Folder)
                    .small()
                    .stroke(1.7)
                    .color(t.subtle),
            )
            .child(div().max_w(px(260.)).truncate().child(label))
            .child(
                Icon::new("chevron-down")
                    .with_size(px(11.))
                    .stroke(2.)
                    .color(t.subtle),
            )
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                // Below the trigger, from where it was pressed.
                let at = e.position() + point(px(-12.), px(18.));
                let page = s.page_mut(slot, cx);
                page.place_menu = page.place_menu.is_none().then_some(at);
                cx.notify();
            }));
        let menu = menu_at
            .map(|at| self.folder_menu(slot, group, tab, folder.map(Path::to_path_buf), at, cx));
        Some(
            h_flex()
                .debug_selector(|| "launcher-place".into())
                .min_w_0()
                .gap(px(2.))
                .text_size(px(size))
                .child(machine)
                .child(picker)
                .children(menu)
                .into_any_element(),
        )
    }

    fn folder_menu(
        &self,
        slot: LauncherSlot,
        group: Id,
        tab: Id,
        current: Option<PathBuf>,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.weak_entity();
        let home = crate::platform::paths::home_dir();
        let pick = {
            let this = this.clone();
            move |root: PathBuf| {
                let this = this.clone();
                move |window: &mut Window, cx: &mut App| {
                    let _ = this.update(cx, |s, cx| {
                        s.set_draft_folder(slot, group, tab, root.clone(), window, cx);
                    });
                }
            }
        };
        let mut menu = Menu::new("launcher-folder-menu")
            .variant(MenuVariant::Default)
            .w(px(260.))
            .item(
                MenuItem::new(tr("puppytwo.place.noFolder"))
                    .product_icon(ProductIcon::Local)
                    .detail_below(tr("puppytwo.place.noFolderDetail"))
                    .checked(current.is_none())
                    .on_click(pick(home)),
            );
        let recent = self.recent_folders(cx);
        if !recent.is_empty() {
            menu = menu.separator();
            for (path, name) in recent {
                let checked = current.as_ref() == Some(&path);
                menu = menu.item(
                    MenuItem::new(name)
                        .product_icon(ProductIcon::Folder)
                        .checked(checked)
                        .on_click(pick(path)),
                );
            }
        }
        let choose = this.clone();
        menu = menu.separator().item(
            MenuItem::new(tr("puppytwo.place.chooseFolder"))
                .product_icon(ProductIcon::Folder)
                .on_click(move |window, cx| {
                    let _ = choose.update(cx, |s, cx| {
                        s.choose_draft_folder(slot, group, tab, window, cx)
                    });
                }),
        );
        let close = this.clone();
        let menu = menu.keyboard_navigation().on_dismiss(move |_, cx| {
            let _ = close.update(cx, |s, cx| {
                if let Some(page) = s.pages.get_mut(&slot) {
                    page.place_menu = None;
                }
                cx.notify();
            });
        });
        AnchoredMenu::new("launcher-folder-anchor", at, menu)
            .on_dismiss(move |_, cx| {
                let _ = this.update(cx, |s, cx| {
                    if let Some(page) = s.pages.get_mut(&slot) {
                        page.place_menu = None;
                    }
                    cx.notify();
                });
            })
            .into_any_element()
    }
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| path.display().to_string())
}
