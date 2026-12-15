//! AgentBench menus on the product menu surface. A tab's context menu (its
//! session actions, then Close) is pinned at the pointer; the header's
//! overflow list
//! (`AuxiliaryWorkbenchOverflowMenu`) hangs from its trigger. GPUI Kit
//! places and dismisses them; the workbench holds which one is open.
use super::*;
use crate::ui::components::{AnchoredMenu, Icon, IconButton, Menu, MenuItem, PopoverMenu};
use gpui_kit::component::Sizable as _;

/// `AuxiliaryWorkbenchOverflowMenu` `preferredWidth`.
const OVERFLOW_MENU_WIDTH: f32 = 260.;
const OVERFLOW_MENU_MAX_HEIGHT: f32 = 320.;

/// The open context menu and where it was opened.
pub(super) enum ContextMenu {
    Tab {
        tab: Id,
        at: Point<Pixels>,
        previous_focus: Option<FocusHandle>,
    },
}

impl AgentBench {
    pub(super) fn open_context_menu(&mut self, menu: ContextMenu, cx: &mut Context<Self>) {
        self.context_menu = Some(menu);
        cx.notify();
    }
    fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.take().is_some() {
            cx.notify();
        }
    }
    /// The open context menu, pinned at the pointer.
    pub(super) fn render_context_menu(&self, cx: &mut Context<Self>) -> Option<AnchoredMenu> {
        let host = cx.weak_entity();
        let (at, surface) = match self.context_menu.as_ref()? {
            ContextMenu::Tab {
                tab,
                at,
                previous_focus,
            } => {
                let tab = *tab;
                let root = self.root.clone();
                let previous_focus = previous_focus.clone();
                let escape = host.clone();
                let content = self.project()?.content.get(&tab)?;
                let title = self.tab_title(tab, content, cx);
                let surface = Menu::new("workbench-tab-menu")
                    .min_w(px(200.))
                    .keyboard_navigation()
                    .on_escape(move |window, cx| {
                        let _ = escape.update(cx, |s, cx| s.close_context_menu(cx));
                        if let Some(focus) = &previous_focus {
                            focus.focus(window, cx);
                        }
                    });
                let surface = if let Some(path) = self
                    .host
                    .as_ref()
                    .and_then(|h| h.pane_location(tab, cx))
                    .and_then(|p| p.path)
                {
                    let owner = host.clone();
                    surface.item(
                        MenuItem::new(crate::localization::t("workspace.node.copyPath"))
                            .selector("workbench-menu-copy-path")
                            .on_click(move |_, cx| {
                                // Stale menus cannot copy a previous computer's path.
                                let current = owner
                                    .read_with(cx, |bench, cx| {
                                        bench.host.as_ref()?.pane_location(tab, cx)?.path
                                    })
                                    .ok()
                                    .flatten();
                                if current.as_ref() == Some(&path) {
                                    cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                                }
                            }),
                    )
                } else {
                    surface
                };
                let host = host.clone();
                let close =
                    crate::localization::tf("terminal.closeSession", &[("title", title.into())]);
                (
                    *at,
                    surface.item(
                        MenuItem::new(close)
                            .selector("workbench-menu-close-tab")
                            .on_click(move |_, cx| {
                                let _ = host.update(cx, |s, cx| {
                                    // A queued click must not outlive the tab's project.
                                    if s.root == root && matches!(s.context_menu, Some(ContextMenu::Tab { tab: open, .. }) if open == tab) {
                                        s.close(tab, false, cx);
                                    }
                                });
                            }),
                    ),
                )
            }
        };
        let close = move |cx: &mut App| {
            let _ = host.update(cx, |s, cx| s.close_context_menu(cx));
        };
        let close_after_item = close.clone();
        Some(
            AnchoredMenu::new(
                "workbench-context-menu",
                at,
                surface.on_dismiss(move |_, cx| close_after_item(cx)),
            )
            .on_dismiss(move |_, cx| close(cx)),
        )
    }
    /// The header's "N more" trigger and the hidden tabs it lists.
    pub(super) fn overflow_menu(
        &self,
        group: Id,
        label: SharedString,
        width: f32,
        cx: &mut Context<Self>,
    ) -> PopoverMenu {
        let t = cx.palette();
        let open = self.overflow == Some(group);
        let host = cx.weak_entity();
        let trigger = IconButton::new(
            ElementId::NamedInteger("overflow".into(), group),
            Icon::new("ellipsis").small().stroke(1.9),
        )
        .label(label)
        .no_tooltip()
        .w(px(header_layout::COMPACT))
        .h(px(theme::control_compact()))
        .color(t.muted)
        .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS));
        let mut popover = PopoverMenu::new(ElementId::NamedInteger("overflow-menu".into(), group))
            .offset(px(4.))
            .open(open)
            .on_open_change(move |opened, _, cx| {
                let _ = host.update(cx, |s, cx| {
                    s.overflow = opened.then_some(group);
                    cx.notify();
                });
            })
            .trigger(trigger);
        if open {
            let items = self.overflow_items(group, cx);
            let menu_width = OVERFLOW_MENU_WIDTH.min(width - 16.);
            popover = popover.menu(move |menu, _, _| {
                menu.w(px(menu_width))
                    .max_h(px(OVERFLOW_MENU_MAX_HEIGHT))
                    .items(items)
            });
        }
        popover
    }
    /// One row per hidden tab: its status glyph, title and a close button.
    fn overflow_items(&self, group: Id, cx: &mut Context<Self>) -> Vec<MenuItem> {
        let t = cx.palette();
        let hidden = self
            .overflow_hidden
            .get(&group)
            .cloned()
            .unwrap_or_default();
        hidden
            .into_iter()
            .filter_map(|tab| {
                let content = self.project()?.content.get(&tab)?;
                let title = self.tab_title(tab, content, cx);
                let status = self.tab_status(tab, content, t.muted, cx);
                let mut item = MenuItem::new(title.clone());
                if let Some(detail) = content.detail(cx) {
                    item = item.detail(detail);
                }
                let close_label = crate::localization::tf(
                    "terminal.closeSession",
                    &[("title", title.clone().into())],
                );
                let activate = cx.weak_entity();
                let close = cx.weak_entity();
                Some(
                    item.icon_element(status)
                        .trailing(
                            IconButton::new(
                                ("overflow-close", tab),
                                Icon::new("x").xsmall().stroke(1.8),
                            )
                            .label(close_label)
                            .no_tooltip()
                            .with_size(px(theme::control()))
                            .color(t.subtle)
                            .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let _ = close.update(cx, |s, cx| {
                                    s.overflow = None;
                                    s.close(tab, false, cx)
                                });
                            }),
                        )
                        .on_click(move |_, cx| {
                            let _ = activate.update(cx, |s, cx| {
                                if let Some(p) = s.project_mut() {
                                    p.layout.activate(group, tab);
                                }
                                s.overflow = None;
                                cx.notify();
                            });
                        }),
                )
            })
            .collect()
    }
}
