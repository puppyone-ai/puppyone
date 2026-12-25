//! Explorer menus: `DesktopCreateEntryMenu` (new file or folder, with the
//! Custom files submenu) and `DesktopNodeActionMenu` (pin, copy path,
//! clipboard, duplicate, reveal, rename, delete).
//!
//! GPUI Kit places, layers and dismisses them: a row's "+" / "⋮" and the
//! list-end "New" row own a [`PopoverMenu`], a right click opens an
//! [`AnchoredMenu`] at the pointer. The Explorer holds which one is open.
use super::*;
use crate::{
    localization::tf,
    ui::components::{AnchoredMenu, FileIcon, Icon, Menu, MenuItem, MenuVariant, PopoverMenu},
};
use gpui_kit::{base::Selectable, component::Sizable as _};

/// `CREATE_ENTRY_MENU_WIDTH` (the Custom files submenu is as wide).
const CREATE_MENU_WIDTH: f32 = 184.;
/// `NODE_ACTION_MENU_WIDTH`.
const NODE_MENU_WIDTH: f32 = 224.;
/// `SIDEBAR_ACTION_MENU_GAP` / the 6px gap of `getCreateEntryMenuPosition`.
const NODE_MENU_GAP: f32 = 4.;
const CREATE_MENU_GAP: f32 = 6.;

/// A row's menu trigger (`explorerOpenActionMenu.trigger`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowTrigger {
    /// The folder row's "+".
    Create,
    /// The row's "⋮".
    More,
}
/// Where an open menu hangs.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuAt {
    /// Below a row's "+" or "⋮".
    Row(PathBuf, RowTrigger),
    /// Below the list-end "New" row, end aligned.
    NewRow,
    /// A context menu at the pointer.
    Pointer(Point<Pixels>),
}
#[derive(Clone, Debug, PartialEq)]
pub enum MenuKind {
    /// Create in a parent folder (`""` is the workspace root).
    Create { parent: PathBuf },
    /// Act on the selection; `primary` is the row the menu was opened from.
    Node {
        paths: Vec<PathBuf>,
        primary: PathBuf,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct ExplorerMenu {
    pub kind: MenuKind,
    pub at: MenuAt,
    /// The Custom files submenu opens without a hover.
    pub submenu_open: bool,
}
impl ExplorerMenu {
    /// Which trigger of `path`'s row the menu lights (`data-action-menu-open`):
    /// its own, or for a context menu the one it stands in for.
    pub fn row_trigger(&self, path: &Path) -> Option<RowTrigger> {
        match (&self.at, &self.kind) {
            (MenuAt::Row(row, trigger), _) => (row == path).then_some(*trigger),
            (MenuAt::Pointer(_), MenuKind::Node { primary, .. }) => {
                (primary == path).then_some(RowTrigger::More)
            }
            (MenuAt::Pointer(_), MenuKind::Create { parent }) => {
                (parent == path).then_some(RowTrigger::Create)
            }
            (MenuAt::NewRow, _) => None,
        }
    }
    fn variant(&self) -> MenuVariant {
        match (&self.at, &self.kind) {
            (MenuAt::NewRow, _) => MenuVariant::SidebarLauncher,
            (_, MenuKind::Node { .. }) => MenuVariant::SidebarAction,
            (_, MenuKind::Create { .. }) => MenuVariant::Default,
        }
    }
}
/// Fills a menu surface with an Explorer menu's rows.
type MenuFill = Box<dyn FnOnce(Menu) -> Menu>;
/// A menu command against the Explorer.
type Action = Box<dyn Fn(&mut Explorer, &mut Window, &mut Context<Explorer>)>;

/// `getPlatformShortcut`: the primary modifier glyph from platform conventions.
fn shortcut(key: &str) -> String {
    crate::platform::conventions::Conventions::current().format_primary_shortcut(key)
}

impl Explorer {
    // ------------------------------------------------------------ open state
    /// `openCreateEntryMenu`.
    pub(in crate::app) fn open_create_menu(
        &mut self,
        parent: PathBuf,
        at: MenuAt,
        cx: &mut Context<Self>,
    ) {
        if !self.session.read(cx).capabilities().create {
            return;
        }
        self.menu = Some(ExplorerMenu {
            kind: MenuKind::Create { parent },
            at,
            submenu_open: false,
        });
        cx.notify();
    }
    /// `openNodeActionMenu`: the menu acts on the selection when the row is
    /// part of it, otherwise on the row alone. A right click also selects the
    /// row (`onContextMenu`); the "⋮" leaves the selection alone.
    pub(in crate::app) fn open_node_menu(
        &mut self,
        index: usize,
        at: MenuAt,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.session.read(cx).tree().rows.get(index).cloned() else {
            return;
        };
        let select = matches!(at, MenuAt::Pointer(_));
        let paths = self.session.update(cx, |session, cx| {
            let in_selection = session.tree().selection.contains(&row.path);
            if select && !in_selection {
                session.select(&row.path, false, false, cx);
            }
            if in_selection || select {
                session.tree().selected_roots()
            } else {
                vec![row.path.clone()]
            }
        });
        self.menu = Some(ExplorerMenu {
            kind: MenuKind::Node {
                paths,
                primary: row.path,
            },
            at,
            submenu_open: false,
        });
        cx.notify();
    }
    /// Opens the pointer-anchored node action menu for an arbitrary workspace
    /// path (used by sibling views such as `FilesBrowser` Icons, List, and
    /// Search where entries are not indexed by `tree.rows`).
    pub(in crate::app) fn open_node_menu_for_path(
        &mut self,
        path: PathBuf,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.menu = Some(ExplorerMenu {
            kind: MenuKind::Node {
                paths: vec![path.clone()],
                primary: path,
            },
            at: MenuAt::Pointer(at),
            submenu_open: false,
        });
        cx.notify();
    }
    /// Closes the menu if it is still the one at `at`.
    fn close_menu_at(&mut self, at: &MenuAt, cx: &mut Context<Self>) {
        if self.menu.as_ref().is_some_and(|m| m.at == *at) {
            self.menu = None;
            cx.notify();
        }
    }

    // -------------------------------------------------------------- surfaces
    /// A trigger and the menu it owns, open while the shell's menu hangs
    /// from it; `open` opens it from a click.
    pub(super) fn menu_trigger<T: Selectable + IntoElement + 'static>(
        &self,
        id: impl Into<ElementId>,
        at: MenuAt,
        trigger: T,
        open: impl Fn(&mut Explorer, &mut Context<Explorer>) + 'static,
        cx: &App,
    ) -> PopoverMenu {
        let menu = self.menu.as_ref().filter(|m| m.at == at);
        let (anchor, gap, width) = match &at {
            MenuAt::Row(_, RowTrigger::More) => (Anchor::TopLeft, NODE_MENU_GAP, NODE_MENU_WIDTH),
            MenuAt::NewRow => (
                Anchor::TopRight,
                CREATE_MENU_GAP,
                // The sidebar launcher spans its row.
                CREATE_MENU_WIDTH.max(self.host.frame.w - 2. * metric::SIDEBAR_ROW_LEFT_GAP),
            ),
            _ => (Anchor::TopLeft, CREATE_MENU_GAP, CREATE_MENU_WIDTH),
        };
        let host = self.weak.clone();
        let mut popover = PopoverMenu::new(id)
            .anchor(anchor)
            .offset(px(gap))
            .open(menu.is_some())
            .on_open_change(move |opened, _, cx| {
                let _ = host.update(cx, |s, cx| {
                    if *opened {
                        open(s, cx)
                    } else {
                        s.close_menu_at(&at, cx)
                    }
                });
            })
            .trigger(trigger);
        if let Some(menu) = menu {
            let variant = menu.variant();
            let fill = self.menu_fill(menu, cx);
            popover = popover.menu(move |surface, _, _| {
                fill(surface.variant(variant).w(px(width)).keyboard_navigation())
            });
        }
        popover
    }
    /// The open context menu, pinned at the pointer.
    pub(super) fn context_menu(&self, cx: &App) -> Option<AnchoredMenu> {
        let menu = self.menu.as_ref()?;
        let MenuAt::Pointer(position) = menu.at else {
            return None;
        };
        let (gap, width) = match menu.kind {
            MenuKind::Node { .. } => (NODE_MENU_GAP, NODE_MENU_WIDTH),
            MenuKind::Create { .. } => (CREATE_MENU_GAP, CREATE_MENU_WIDTH),
        };
        let surface = self.menu_fill(menu, cx)(
            Menu::new("explorer-context-menu")
                .variant(menu.variant())
                .w(px(width)),
        );
        let host = self.weak.clone();
        let at = menu.at.clone();
        Some(
            AnchoredMenu::new(
                "explorer-context",
                position + point(px(0.), px(gap)),
                surface,
            )
            .on_dismiss(move |_, cx| {
                let _ = host.update(cx, |s, cx| s.close_menu_at(&at, cx));
            }),
        )
    }
    #[cfg(test)]
    pub(in crate::app) fn open_menu_labels(&self, cx: &App) -> Vec<String> {
        let menu = self.menu.as_ref().expect("an open menu");
        self.menu_fill(menu, cx)(Menu::new("labels")).labels()
    }
    #[cfg(test)]
    pub(in crate::app) fn open_menu_separator_count(&self, cx: &App) -> usize {
        let menu = self.menu.as_ref().expect("an open menu");
        self.menu_fill(menu, cx)(Menu::new("separators")).separator_count()
    }
    #[cfg(test)]
    pub(in crate::app) fn set_menu_submenu_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.menu {
            menu.submenu_open = open;
            cx.notify();
        }
    }
    fn menu_fill(&self, menu: &ExplorerMenu, cx: &App) -> MenuFill {
        match &menu.kind {
            MenuKind::Create { parent } => {
                self.create_menu(parent.clone(), menu.variant(), menu.submenu_open, cx)
            }
            MenuKind::Node { paths, primary } => {
                // "New file or folder" reopens as the row's create menu (or
                // at the same pointer).
                let create_at = match &menu.at {
                    MenuAt::Pointer(p) => MenuAt::Pointer(*p),
                    _ => MenuAt::Row(primary.clone(), RowTrigger::Create),
                };
                // `showPin`: one file of a project.
                let session = self.session.read(cx);
                let pinned = (paths.len() == 1 && session.pinnable(primary)).then(|| {
                    session
                        .pins(cx)
                        .is_pinned(&primary.to_string_lossy().replace('\\', "/"))
                });
                self.node_menu(paths.clone(), primary.clone(), create_at, pinned, cx)
            }
        }
    }

    // ----------------------------------------------------------- create menu
    /// `resolveVisibleCreateNewMenuItems`: the configured main entries and the
    /// Custom files submenu, with unavailable experiments removed.
    fn create_menu_entries(&self, cx: &App) -> (Vec<Entry>, Vec<Entry>) {
        let prefs = &self.preferences.read(cx).state;
        prefs
            .create_new
            .visible(prefs.experimental.puppy_flow_files)
    }
    /// `DesktopCreateEntryMenu`: Folder, then the main entries; Custom files
    /// opens its submenu.
    fn create_menu(
        &self,
        parent: PathBuf,
        variant: MenuVariant,
        submenu_open: bool,
        cx: &App,
    ) -> MenuFill {
        let (main, submenu) = self.create_menu_entries(cx);
        let icon_theme: SharedString = self
            .preferences
            .read(cx)
            .state
            .file_icon_theme
            .clone()
            .into();
        let host = self.weak.clone();
        // `CreateEntryGlyph`: the 18px file glyph in the active icon theme.
        let item = move |entry: Entry| {
            let glyph = match entry {
                Entry::Folder => FileIcon::folder(icon_theme.clone()),
                e => FileIcon::file(format!("x{}", e.extension()), icon_theme.clone()),
            };
            let (host, parent) = (host.clone(), parent.clone());
            MenuItem::new(tr(entry.label_key()))
                .icon_element(glyph)
                .disabled(!entry.available())
                .on_click(move |_, cx| {
                    let _ = host.update(cx, |s, cx| {
                        s.menu = None;
                        cx.emit(ExplorerEvent::Create {
                            entry,
                            parent: parent.clone(),
                        });
                        cx.notify();
                    });
                })
        };
        Box::new(move |mut menu| {
            menu = menu.item(item(Entry::Folder));
            if !main.is_empty() {
                menu = menu.separator();
            }
            for entry in main {
                if entry != Entry::CustomFiles {
                    menu = menu.item(item(entry));
                    continue;
                }
                let (item, submenu) = (item.clone(), submenu.clone());
                menu = menu.item(
                    MenuItem::new(tr("workspace.node.customFiles"))
                        .icon("workflow")
                        .trailing(Icon::new("chevron-right").small().stroke(2.).opacity(0.86))
                        .open_submenu(submenu_open)
                        .submenu(move |_, _| {
                            Menu::new("explorer-create-submenu")
                                .variant(variant)
                                .items(submenu.iter().map(|entry| item(*entry)))
                        }),
                );
            }
            menu
        })
    }

    // ------------------------------------------------------------- node menu
    fn node_menu(
        &self,
        paths: Vec<PathBuf>,
        primary: PathBuf,
        create_at: MenuAt,
        pinned: Option<bool>,
        cx: &App,
    ) -> MenuFill {
        let host = self.weak.clone();
        let act = move |f: Action| {
            let host = host.clone();
            move |w: &mut Window, cx: &mut App| {
                let _ = host.update(cx, |s, cx| {
                    s.menu = None;
                    f(s, w, cx);
                    cx.notify()
                });
            }
        };
        let session = self.session.read(cx);
        let count = paths.len();
        let single = count == 1;
        let folder = session.is_folder(&primary);
        let capabilities = session.capabilities();
        let workspace = session.workspace();
        let absolute = workspace.and_then(|ws| ws.absolute(&primary).ok());
        // `None` is a separator.
        let mut rows: Vec<Option<MenuItem>> = vec![];
        if let Some(pinned) = pinned {
            let path = primary.clone();
            rows.push(Some(
                MenuItem::new(tr(if pinned {
                    "workspace.node.unpin"
                } else {
                    "workspace.node.pin"
                }))
                .icon(if pinned { "pin-off" } else { "pin" })
                .on_click(act(Box::new(move |s, _, cx| {
                    s.session
                        .update(cx, |session, cx| session.toggle_pin(&path, cx))
                }))),
            ));
            rows.push(None);
        }
        let copy_text = absolute.as_ref().unwrap_or(&primary).display().to_string();
        rows.push(Some(
            MenuItem::new(tr("workspace.node.copyPath"))
                .icon("copy")
                .on_click(act(Box::new(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()))
                }))),
        ));
        // Cloud Explorer: Copy Link beside Copy Path (`workspaceResourceUrl`);
        // local-only actions (reveal, default app, copy/duplicate) are not
        // presented for hosted files.
        let hosted = workspace.is_some_and(|ws| ws.local_root().is_none());
        if hosted && single {
            let (path, is_folder) = (primary.clone(), folder);
            rows.push(Some(
                MenuItem::new(tr("workspace.node.copyLink"))
                    .icon("link-2")
                    .on_click(act(Box::new(move |_, _, cx| {
                        cx.emit(ExplorerEvent::CopyLink {
                            path: path.clone(),
                            folder: is_folder,
                        })
                    }))),
            ));
        }
        if single
            && let Some(ws) = workspace
            && let Ok(id) = ws.resource_id(&primary)
        {
            use crate::app::transfer::Action::*;
            let mut transfer =
                |action: crate::app::transfer::Action, icon: &'static str, enabled: bool| {
                    let id = id.clone();
                    rows.push(Some(
                        MenuItem::new(action.label())
                            .icon(icon)
                            .disabled(!enabled || session.busy())
                            .on_click(act(Box::new(move |_, _, cx| {
                                cx.emit(ExplorerEvent::Transfer(action, id.clone()));
                            }))),
                    ));
                };
            if hosted {
                transfer(Download, "download", capabilities.read);
            }
            transfer(Copy, "copy-plus", capabilities.read);
            transfer(
                Move,
                "folder-input",
                capabilities.move_entry || ws.can_move_out(),
            );
            if folder {
                let writable = capabilities.create && capabilities.write;
                transfer(Upload, "upload", writable);
                transfer(UploadFolder, "folder-plus", writable);
            }
        }
        rows.push(None);
        if folder {
            let parent = primary.clone();
            rows.push(Some(
                MenuItem::new(tr("workspace.node.newFileOrFolder"))
                    .icon("folder-plus")
                    .disabled(!capabilities.create)
                    .on_click(act(Box::new(move |s, _, cx| {
                        s.open_create_menu(parent.clone(), create_at.clone(), cx)
                    }))),
            ));
            let target = primary.clone();
            rows.push(Some(
                MenuItem::new(tr("workspace.node.pasteIntoFolder"))
                    .icon("clipboard-paste")
                    .shortcut(shortcut("V"))
                    .disabled(match session.clipboard() {
                        Some(FileClipboard::Copy(_)) => !capabilities.copy,
                        Some(FileClipboard::Cut(_)) => !capabilities.move_entry,
                        None => true,
                    })
                    .on_click(act(Box::new(move |s, _, cx| {
                        let target = target.clone();
                        s.session
                            .update(cx, |session, cx| session.paste_into(target, cx))
                    }))),
            ));
            rows.push(None);
        }
        let copy = paths.clone();
        if !hosted {
            rows.push(Some(
                MenuItem::new(tf("workspace.node.copyItems", &[("count", count.into())]))
                    .icon("copy")
                    .shortcut(shortcut("C"))
                    .disabled(!capabilities.copy)
                    .on_click(act(Box::new(move |s, _, cx| {
                        let copy = copy.clone();
                        s.session.update(cx, |session, cx| session.copy(copy, cx))
                    }))),
            ));
            let cut = paths.clone();
            rows.push(Some(
                MenuItem::new(tf("workspace.node.cutItems", &[("count", count.into())]))
                    .icon("scissors")
                    .shortcut(shortcut("X"))
                    .disabled(!capabilities.move_entry)
                    .on_click(act(Box::new(move |s, _, cx| {
                        let cut = FileClipboard::Cut(cut.clone());
                        s.session
                            .update(cx, |session, cx| session.set_clipboard(cut, cx))
                    }))),
            ));
            let duplicate = paths.clone();
            rows.push(Some(
                MenuItem::new(tf(
                    "workspace.node.duplicateItems",
                    &[("count", count.into())],
                ))
                .icon("copy-plus")
                .shortcut(shortcut("D"))
                .disabled(!capabilities.copy)
                .on_click(act(Box::new(move |s, _, cx| {
                    let paths = duplicate.clone();
                    s.session
                        .update(cx, |session, cx| session.duplicate(paths, cx))
                }))),
            ));
            rows.push(None);
        }
        if single
            && !folder
            && let Some(path) = absolute.clone()
        {
            rows.push(Some(
                MenuItem::new(tr("workspace.node.openDefaultApp"))
                    .icon("external-link")
                    .on_click(act(Box::new(move |_, window, cx| {
                        let explorer = cx.weak_entity();
                        crate::file_bench::question::open_external(
                            Some(window.window_handle()),
                            path.clone(),
                            move |e, cx| {
                                let _ =
                                    explorer.update(cx, |_, cx| cx.emit(ExplorerEvent::Error(e)));
                            },
                            cx,
                        );
                    }))),
            ));
        }
        if single {
            if let Some(reveal) = absolute.clone() {
                rows.push(Some(
                    MenuItem::new(tr(
                        crate::platform::conventions::Conventions::current().reveal_label_key
                    ))
                    .product_icon(crate::ui::components::ProductIcon::Folder)
                    .disabled(
                        !crate::platform::capabilities::Capabilities::probe()
                            .file_reveal
                            .is_available(),
                    )
                    .on_click(act(Box::new(move |_, _, cx| {
                        if let Err(e) = crate::platform::desktop::reveal(&reveal) {
                            cx.emit(ExplorerEvent::Error(e))
                        }
                    }))),
                ));
            }
            let path = primary.clone();
            rows.push(Some(
                MenuItem::new(tr("workspace.node.rename"))
                    .icon("pencil")
                    .disabled(!capabilities.rename)
                    .on_click(act(Box::new(move |_, _, cx| {
                        cx.emit(ExplorerEvent::Rename {
                            path: path.clone(),
                            change_type: false,
                            folder,
                        })
                    }))),
            ));
        }
        if single && !folder {
            let path = primary.clone();
            rows.push(Some(
                MenuItem::new(tr("workspace.node.changeType"))
                    .icon("file-text")
                    .disabled(!capabilities.rename)
                    .on_click(act(Box::new(move |_, _, cx| {
                        cx.emit(ExplorerEvent::Rename {
                            path: path.clone(),
                            change_type: true,
                            folder: false,
                        })
                    }))),
            ));
        }
        let delete = paths;
        rows.push(Some(
            MenuItem::new(tf("workspace.node.deleteItems", &[("count", count.into())]))
                .icon("trash-2")
                .disabled(!capabilities.remove)
                .danger()
                .on_click(act(Box::new(move |s, w, cx| {
                    s.confirm_delete(delete.clone(), w, cx)
                }))),
        ));
        Box::new(move |menu| {
            rows.into_iter().fold(menu, |menu, row| match row {
                Some(item) => menu.item(item),
                None => menu.separator(),
            })
        })
    }
}
