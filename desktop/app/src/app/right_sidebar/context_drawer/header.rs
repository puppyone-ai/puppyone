//! Resource tabs, contextual actions and computer toggle for the ADE drawer.
use super::{ContextDrawer, ContextDrawerEvent, devices::ScreenSource, inspector_header_height};
use crate::app::{explorer::ExplorerEvent, transfer::Action};
use crate::features::ui_templates as parts;
use crate::theme::visuals;
use crate::{
    app::{chrome::window_frame::title_bar, header::GitTitlebarStatus, right_sidebar::Surface},
    features::settings::AdeFilesView,
    localization::t as tr,
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{ComputerMark, Icon, IconButton, Menu, MenuItem, MenuVariant, PopoverMenu},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{base::h_flex, component::Sizable as _};
use po_ui_templates::surface::{Node, Slot};

impl ContextDrawer {
    /// Built-in layouts have a device row above the selected device’s resources.
    pub(super) fn render_frame(
        &self,
        root: &Node,
        body: AnyElement,
        showing_files: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let drawer_metrics = visuals::drawer();
        let t = cx.palette();
        let ty = theme::ty().left;
        let browser = self.files_browser.read(cx);
        let drawer = browser.skin.resolve_drawer();
        let render = browser.skin.regions.drawer_header;
        let standard = self.two_rows(cx);
        let phone = self.showing_phone();
        let added = self.has_phone(cx);
        let offer = self.phone_offered(cx);
        let available = self.resources(cx);
        let computer_screen = available.screen == Some(ScreenSource::Computer);
        let drawer_ty = drawer.reading.map(|r| r.at(theme::scale().index()));
        let computer = self.resolve_computer(cx);
        let (location, hint) = self.computer_location(&computer, cx);
        let hosted = computer.hosted;
        let git_status = if hosted {
            GitTitlebarStatus::default()
        } else {
            GitTitlebarStatus::of(self.context.source_control.read(cx))
        };
        let changes_count = git_status.conflicts + git_status.local;

        let colors = t.drawer_colors();
        let selected_bg = colors.selected;
        let selected_hover_bg = colors.selected_hover;
        let unselected_hover_bg = colors.hover;

        let resource_tab =
            |id: &'static str, selector: &'static str, selected: bool, label: String| {
                let hover_bg = if selected {
                    selected_hover_bg
                } else {
                    unselected_hover_bg
                };
                h_flex()
                    .id(id)
                    .debug_selector(move || selector.into())
                    .h(px(theme::control_compact()))
                    .px(px(visuals::spacing().normal))
                    .items_center()
                    .rounded(px(visuals::corners().button))
                    .when(selected && !standard, |tab| tab.bg(selected_bg))
                    .min_w_0()
                    .text_size(px(ty.content))
                    .line_height(px(ty.line_height))
                    .font_weight(if selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if selected { t.text } else { t.muted })
                    .cursor(theme::navigation_cursor())
                    .hover(move |s| {
                        let s = if standard { s } else { s.bg(hover_bg) };
                        s.text_color(t.text)
                    })
                    .active(move |s| s.bg(selected_hover_bg).text_color(t.text))
                    .child(
                        div()
                            .when(selected, |label| {
                                label.debug_selector(|| "inspector-selected-resource".into())
                            })
                            .max_w(px(drawer_metrics.widths.tab))
                            .truncate()
                            .child(label),
                    )
            };

        let files_selected = available.files
            && matches!(
                self.surface,
                Surface::Files | Surface::Preview | Surface::Browser
            );
        let screen_selected = match available.screen {
            Some(ScreenSource::IPhoneMirror) => true,
            Some(ScreenSource::Computer) => self.surface == Surface::Screen,
            None => false,
        };
        let history_selected = matches!(self.surface, Surface::Git | Surface::CloudHistory);
        let settings_selected = self.surface == Surface::ComputerSettings;
        let secondary_selected = !phone && (history_selected || settings_selected);

        let folders = self.remote_device(cx).filter(|device| {
            self.surface == Surface::Files
                && crate::features::computers::current(cx)
                    .and_then(|catalog| {
                        catalog
                            .other_device(device)
                            .filter(|host| catalog.reachable(host, cx))
                    })
                    .is_some_and(|host| host.readable_projects().nth(1).is_some())
        });
        let files_tab = resource_tab(
            "inspector-tab-files",
            "inspector-tab-files",
            files_selected,
            tr("puppytwo.inspector.files").to_owned(),
        )
        .when(folders.is_some(), |d| {
            d.gap(px(visuals::spacing().tight)).child(
                Icon::new("chevron-down")
                    .with_size(px(drawer_metrics.controls.small_icon))
                    .color(t.muted),
            )
        })
        .on_click(cx.listener(move |_, e: &ClickEvent, _, cx| {
            if let Some(device) = &folders {
                cx.emit(ContextDrawerEvent::ChooseRemoteFolder {
                    device: device.clone(),
                    at: e.position(),
                });
            } else {
                cx.emit(ContextDrawerEvent::OpenFiles);
            }
        }));

        let screen_tab = available.screen.map(|source| {
            resource_tab(
                "inspector-tab-screen",
                "inspector-tab-screen",
                screen_selected,
                tr("puppytwo.inspector.screen").to_owned(),
            )
            .when(source == ScreenSource::Computer, |tab| {
                tab.on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenScreen)))
            })
        });

        let history_badge = (!hosted && changes_count > 0).then(|| {
            if changes_count > 99 {
                "99+".to_owned()
            } else {
                changes_count.to_string()
            }
        });
        let history_label = if hosted {
            tr("puppytwo.inspector.history").to_owned()
        } else {
            tr("puppytwo.inspector.changes").to_owned()
        };

        let current_view = browser.view_mode(cx);
        let screen = self.context.machine_screen.clone();
        let show_display_actions =
            computer_screen && screen_selected && screen.read(cx).display_actions_available(cx);
        let explorer = self.context.explorer.clone();
        let session = explorer.read(cx).session().read(cx);
        let workspace = session.workspace();
        let download = workspace
            .filter(|ws| {
                standard
                    && !phone
                    && self.surface == Surface::Preview
                    && ws.local_root().is_none()
                    && ws.capabilities().read
            })
            .and_then(|ws| ws.resource_id(&self.preview_path(cx)?).ok());
        let upload = workspace
            .filter(|ws| showing_files && ws.capabilities().create && ws.capabilities().write)
            .and_then(|ws| ws.resource_id(browser.current_directory()).ok());
        let file_actions = standard && showing_files && browser.search_in_header();
        let preview_actions =
            (standard && !phone && self.surface == Surface::Preview && self.preview_in_header(cx))
                .then(|| self.preview_path(cx))
                .flatten();
        let primary_action = if file_actions {
            Some(super::FilesBrowser::search_button(
                self.files_browser.clone(),
                cx,
            ))
        } else if let Some(id) = download {
            let explorer = explorer.clone();
            Some(
                IconButton::new(
                    "inspector-download",
                    Icon::new("download")
                        .with_size(px(drawer_metrics.controls.icon))
                        .stroke(drawer_metrics.lines.icon),
                )
                .debug_selector(|| "inspector-download".into())
                .small()
                .color(t.muted)
                .label(Action::Download.label())
                .on_click(move |_, _, cx| {
                    explorer.update(cx, |_, cx| {
                        cx.emit(ExplorerEvent::Transfer(Action::Download, id.clone()))
                    });
                })
                .into_any_element(),
            )
        } else if preview_actions.is_some() {
            // Keep the history pair at the same x position when a local file
            // has no download action in place of the folder search button.
            Some(
                div()
                    .size(px(drawer_metrics.controls.button))
                    .flex_none()
                    .into_any_element(),
            )
        } else if standard && show_display_actions {
            let screen = screen.clone();
            Some(
                IconButton::new(
                    "inspector-expand-screen",
                    Icon::new("maximize-2")
                        .with_size(px(drawer_metrics.controls.icon))
                        .stroke(drawer_metrics.lines.icon),
                )
                .debug_selector(|| "inspector-expand-screen".into())
                .small()
                .color(t.muted)
                .label(tr("cloud.sandbox.screen.expand"))
                .on_click(move |_, _, cx| {
                    screen.update(cx, |s, cx| {
                        if s.display_actions_available(cx) {
                            s.set_expanded(true, cx);
                        }
                    });
                })
                .into_any_element(),
            )
        } else {
            None
        };
        let collapse_label = tr(if hosted {
            "puppytwo.inspector.collapseCloud"
        } else {
            "puppytwo.inspector.collapse"
        });
        const CHIP_GROUP: &str = "inspector-computer-identity";
        let locked_collapse =
            self.collapsed_from_chip && self.panes.read(cx).right_phase().is_closing();
        let leading_logo = div()
            .relative()
            .size(px(drawer_metrics.controls.mark))
            .flex_none()
            .when(!locked_collapse, |d| {
                d.child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .visible()
                        .group_hover(CHIP_GROUP, |s| s.invisible())
                        .child(
                            div()
                                .debug_selector(|| "inspector-computer-mark".into())
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    ComputerMark::from_identity(&computer.identity)
                                        .size(drawer_metrics.controls.mark)
                                        .busy(
                                            computer.busy,
                                            format!("drawer-computer-{}", computer.key),
                                        ),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(!locked_collapse, |d| {
                        d.invisible().group_hover(CHIP_GROUP, |s| s.visible())
                    })
                    .child(
                        div()
                            .debug_selector(|| "inspector-computer-collapse-icon".into())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new("sidebar-drawer-collapse")
                                    .with_size(px(drawer_metrics.controls.icon))
                                    .color(t.muted),
                            ),
                    ),
            );
        let computer_chip = gpui_kit::base::Button::new("inspector-computer-identity")
            .debug_selector(|| "inspector-computer-identity".into())
            .group(CHIP_GROUP)
            .accessibility_label(collapse_label)
            .tooltip(crate::ui::components::tooltip(if hint == computer.label {
                hint
            } else {
                format!("{} · {hint}", computer.label)
            }))
            .relative()
            .when(standard, |d| d.w(px(theme::control_compact())).flex_none())
            .when(!standard, |d| {
                d.min_w(px(drawer_metrics.controls.mark)).flex_shrink(1.)
            })
            .overflow_hidden()
            .h(px(theme::control_compact()))
            .px(px(visuals::spacing().tight))
            .flex()
            .flex_row()
            .gap(px(visuals::spacing().inline))
            .items_center()
            .justify_center()
            .rounded(px(visuals::corners().button))
            .cursor(theme::clickable_cursor())
            .when(locked_collapse, |d| d.bg(unselected_hover_bg))
            .hover(move |s| s.bg(unselected_hover_bg))
            .on_click(cx.listener(|s, _, _, cx| {
                s.collapsed_from_chip = true;
                cx.notify();
                cx.emit(ContextDrawerEvent::Collapse);
            }))
            .child(leading_logo)
            .when(!standard, |chip| {
                chip.child(
                    crate::features::ui_templates::pane_title(&t)
                        .flex_shrink(1.)
                        .max_w(px(drawer_metrics.widths.name))
                        .text_color(if drawer.header_secondary {
                            t.sidebar_text
                        } else {
                            t.text
                        })
                        .when_some(drawer_ty, |d, ty| {
                            d.text_size(px(ty.title))
                                .line_height(px(ty.title_line_height))
                                .font_weight(FontWeight(ty.title_weight))
                        })
                        .child(computer.label.clone()),
                )
            })
            .when(computer.running && !locked_collapse, |d| {
                d.child(
                    div()
                        .id("inspector-computer-running-dot")
                        .when(standard, |dot| {
                            dot.absolute()
                                .top(px(visuals::spacing().micro))
                                .right(px(visuals::spacing().micro))
                                .group_hover(CHIP_GROUP, |s| s.invisible())
                        })
                        .size(px(drawer_metrics.controls.status))
                        .flex_none()
                        .rounded_full()
                        .bg(t.success),
                )
            });

        let more_highlighted = self.actions_menu_open || secondary_selected;
        let actions_trigger = gpui_kit::base::Button::new("inspector-computer-more")
            .debug_selector(|| "inspector-computer-more".into())
            .accessibility_label(tr("puppytwo.inspector.computerActions"))
            .w(px(theme::control_compact()))
            .h(px(theme::control_compact()))
            .flex_none()
            .rounded(px(visuals::corners().button))
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor())
            .when(more_highlighted, |d| d.bg(selected_bg))
            .hover(move |s| {
                s.bg(if more_highlighted {
                    selected_hover_bg
                } else {
                    unselected_hover_bg
                })
            })
            .child(
                Icon::new("ellipsis")
                    .with_size(px(drawer_metrics.controls.icon))
                    .stroke(drawer_metrics.lines.action)
                    .color(if more_highlighted { t.text } else { t.muted }),
            );

        let can_install_screen =
            hosted && self.context.machine_screen.read(cx).can_install_screen(cx);
        let installing_screen =
            hosted && self.context.machine_screen.read(cx).is_installing_screen();
        let show_hidden_files = self.preferences.read(cx).state.files.show_hidden_files;
        let host = cx.weak_entity();
        let history_title = history_label.clone();
        let actions_menu = PopoverMenu::new("inspector-computer-more-menu")
            .anchor(if standard {
                Anchor::TopRight
            } else {
                Anchor::TopLeft
            })
            .offset(px(visuals::spacing().tight))
            .open(self.actions_menu_open)
            .on_open_change({
                let host = host.clone();
                move |opened, _, cx| {
                    let _ = host.update(cx, |s, cx| {
                        if s.actions_menu_open != *opened {
                            s.actions_menu_open = *opened;
                            cx.notify();
                        }
                    });
                }
            })
            .trigger(actions_trigger)
            .menu(move |menu, _, _| {
                let mut menu = menu
                    .variant(MenuVariant::SidebarAction)
                    .min_w(px(drawer_metrics.widths.menu))
                    .keyboard_navigation();
                if phone {
                    let host = host.clone();
                    return menu.item(
                        MenuItem::new(tr(if added {
                            "ade.iphone.disconnect"
                        } else {
                            "ade.iphone.cancel"
                        }))
                        .selector("inspector-menu-disconnect-phone")
                        .icon("x")
                        .on_click(move |_, cx| {
                            let _ = host.update(cx, |drawer, cx| drawer.leave_phone(added, cx));
                        }),
                    );
                }
                if offer && !added {
                    let host = host.clone();
                    menu = menu
                        .item(
                            MenuItem::new(tr("ade.iphone.connect"))
                                .selector("inspector-menu-connect-phone")
                                .icon("plus")
                                .on_click(move |_, cx| {
                                    let _ = host.update(cx, |drawer, cx| drawer.select_phone(cx));
                                }),
                        )
                        .separator();
                }
                if show_display_actions {
                    let screen = screen.clone();
                    menu = menu
                        .item(
                            MenuItem::new(tr("cloud.sandbox.screen.displayOptions"))
                                .selector("inspector-menu-display-options")
                                .icon("monitor")
                                .submenu(move |_, cx| {
                                    screen.read(cx).display_options_menu(
                                        &screen,
                                        Menu::new("inspector-screen-options"),
                                        cx,
                                    )
                                }),
                        )
                        .separator();
                }
                if files_selected {
                    if let Some(id) = upload.clone() {
                        for (action, selector, icon) in [
                            (Action::Upload, "inspector-menu-upload", "upload"),
                            (
                                Action::UploadFolder,
                                "inspector-menu-upload-folder",
                                "folder-plus",
                            ),
                        ] {
                            let host = host.clone();
                            let explorer = explorer.clone();
                            let id = id.clone();
                            menu = menu.item(
                                MenuItem::new(action.label())
                                    .selector(selector)
                                    .icon(icon)
                                    .on_click(move |_, cx| {
                                        let _ = host.update(cx, |s, cx| {
                                            s.actions_menu_open = false;
                                            cx.notify();
                                        });
                                        explorer.update(cx, |_, cx| {
                                            cx.emit(ExplorerEvent::Transfer(action, id.clone()))
                                        });
                                    }),
                            );
                        }
                        menu = menu.separator();
                    }
                    for (mode, selector, icon_name, label_key) in [
                        (
                            AdeFilesView::Grid,
                            "inspector-menu-view-grid",
                            "layout-grid",
                            "ade.files.view.icons",
                        ),
                        (
                            AdeFilesView::List,
                            "inspector-menu-view-list",
                            "list",
                            "ade.files.view.list",
                        ),
                        (
                            AdeFilesView::Tree,
                            "inspector-menu-view-tree",
                            "list-tree",
                            "ade.files.view.outline",
                        ),
                    ] {
                        let host = host.clone();
                        menu = menu.item(
                            MenuItem::new(tr(label_key))
                                .selector(selector)
                                .icon(icon_name)
                                .checked(current_view == mode)
                                .on_click(move |_, cx| {
                                    let _ = host.update(cx, |s, cx| {
                                        s.actions_menu_open = false;
                                        s.files_browser
                                            .update(cx, |fb, cx| fb.set_view_mode(mode, cx));
                                        cx.emit(ContextDrawerEvent::OpenFiles);
                                    });
                                }),
                        );
                    }
                    menu = menu.item({
                        let host = host.clone();
                        MenuItem::new(tr("settings.files.showHidden"))
                            .selector("inspector-menu-show-hidden")
                            .icon("eye")
                            .checked(show_hidden_files)
                            .on_click(move |_, cx| {
                                let _ = host.update(cx, |s, cx| {
                                    s.actions_menu_open = false;
                                    s.preferences.update(cx, |p, cx| {
                                        p.change(
                                            |p| p.files.show_hidden_files = !show_hidden_files,
                                            cx,
                                        )
                                    });
                                });
                            })
                    });
                    menu = menu.separator();
                }
                let open_history = {
                    let host = host.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let _ = host.update(cx, |s, cx| {
                            s.actions_menu_open = false;
                            cx.emit(ContextDrawerEvent::OpenHistory);
                        });
                    }
                };
                let mut history_item = MenuItem::new(history_label.clone())
                    .selector("inspector-menu-history")
                    .icon(if hosted { "history" } else { "git-branch" })
                    .checked(history_selected)
                    .on_click(open_history);
                if let Some(count) = history_badge.clone() {
                    history_item = history_item.detail(count);
                }
                let open_inline_settings = {
                    let host = host.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let _ = host.update(cx, |s, cx| {
                            s.actions_menu_open = false;
                            cx.emit(ContextDrawerEvent::OpenComputerSettings);
                        });
                    }
                };
                menu = menu
                    .item(
                        MenuItem::new(tr("puppytwo.inspector.settings"))
                            .selector("inspector-menu-settings")
                            .icon("settings")
                            .checked(settings_selected)
                            .on_click(open_inline_settings),
                    )
                    .item(history_item)
                    .separator();
                if hosted {
                    if can_install_screen {
                        let activate_screen = {
                            let host = host.clone();
                            move |_: &mut Window, cx: &mut App| {
                                let _ = host.update(cx, |s, cx| {
                                    s.actions_menu_open = false;
                                    cx.emit(ContextDrawerEvent::ActivateScreen);
                                });
                            }
                        };
                        menu = menu.item(
                            MenuItem::new(tr(if installing_screen {
                                "puppytwo.inspector.activatingScreen"
                            } else {
                                "puppytwo.inspector.activateScreen"
                            }))
                            .selector("inspector-menu-activate-screen")
                            .icon("monitor")
                            .disabled(installing_screen)
                            .on_click(activate_screen),
                        );
                    }
                    let open_cloud = {
                        let host = host.clone();
                        move |_: &mut Window, cx: &mut App| {
                            let _ = host.update(cx, |s, cx| {
                                s.actions_menu_open = false;
                                cx.emit(ContextDrawerEvent::OpenCloudComputerSettings);
                            });
                        }
                    };
                    menu = menu.item(
                        MenuItem::new(tr("puppytwo.inspector.cloudComputerSettings"))
                            .icon("monitor")
                            .on_click(open_cloud),
                    );
                }
                let open_project_settings = {
                    let host = host.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let _ = host.update(cx, |s, cx| {
                            s.actions_menu_open = false;
                            cx.emit(ContextDrawerEvent::OpenProjectSettings);
                        });
                    }
                };
                let collapse = {
                    let host = host.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let _ = host.update(cx, |s, cx| {
                            s.actions_menu_open = false;
                            cx.emit(ContextDrawerEvent::Collapse);
                        });
                    }
                };
                menu.item(
                    MenuItem::new(tr("shell.navigation.projectSettings"))
                        .icon("sliders-horizontal")
                        .on_click(open_project_settings),
                )
                .separator()
                .item(
                    MenuItem::new(tr("puppytwo.inspector.collapse"))
                        .icon("sidebar-drawer-collapse")
                        .on_click(collapse),
                )
            });

        let mut body = Some(body);
        if render.is_none() && root.find(Slot::DrawerHeader).is_none() {
            let mut files = Some(files_tab.into_any_element());
            let mut screen = screen_tab.map(IntoElement::into_any_element);
            let mut more = Some(actions_menu.into_any_element());
            return parts::children(root, |n| {
                let control = match n.slot {
                    Slot::ActiveSurface => return Some(parts::viewport(n, body.take()?)),
                    Slot::ComputerName => return Some(parts::label(n, location.clone())),
                    Slot::ComputerIcon => ComputerMark::from_identity(&computer.identity)
                        .size(n.paint.width_px().map(f32::from).unwrap_or(18.))
                        .busy(computer.busy, format!("drawer-computer-{}", computer.key))
                        .into_any_element(),
                    Slot::Online => {
                        return Some(
                            n.paint
                                .apply(
                                    div()
                                        .id("inspector-computer-running-dot")
                                        .size(px(drawer_metrics.controls.status))
                                        .flex_none()
                                        .rounded_full()
                                        .bg(if computer.running {
                                            t.success
                                        } else {
                                            t.subtle
                                        }),
                                    true,
                                )
                                .into_any_element(),
                        );
                    }
                    Slot::FilesButton => files.take()?,
                    Slot::ScreenButton => screen.take()?,
                    Slot::More => more.take()?,
                    Slot::HistoryButton => resource_tab(
                        "inspector-tab-history",
                        "inspector-tab-history",
                        history_selected,
                        history_title.clone(),
                    )
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::OpenHistory)))
                    .into_any_element(),
                    Slot::SettingsButton => {
                        resource_tab(
                            "inspector-tab-settings",
                            "inspector-tab-settings",
                            settings_selected,
                            tr("puppytwo.inspector.settings").to_owned(),
                        )
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(ContextDrawerEvent::OpenComputerSettings)
                        }))
                        .into_any_element()
                    }
                    Slot::Collapse => gpui_kit::base::Button::new("inspector-computer-identity")
                        .debug_selector(|| "inspector-computer-identity".into())
                        .accessibility_label(collapse_label)
                        .size(px(theme::control_compact()))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(theme::clickable_cursor())
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.collapsed_from_chip = true;
                            cx.emit(ContextDrawerEvent::Collapse);
                        }))
                        .child(
                            Icon::new("sidebar-drawer-collapse")
                                .with_size(px(drawer_metrics.controls.icon))
                                .color(t.muted),
                        )
                        .into_any_element(),
                    _ => return None,
                };
                Some(parts::decorate(n, control))
            });
        }
        let hidden_header = self.preferences.read(cx).state.experimental.hidden_header;
        let spacer: AnyElement = if hidden_header {
            title_bar::drag_area("header-drag-inspector")
                .flex_1()
                .min_w_0()
                .into_any_element()
        } else {
            div().flex_1().min_w_0().into_any_element()
        };

        let header = h_flex()
            .id("inspector-drawer-header")
            .debug_selector(|| "inspector-drawer-header".into())
            .relative()
            .w_full()
            .h(px(inspector_header_height()))
            .flex_shrink_0()
            .items_center()
            .border_color(t.divider);
        if let Some(render) = render {
            let mut ui = po_ui_templates::native::DrawerHeaderUi {
                inks: parts::inks(&t),
                running: computer.running,
                files_selected,
                screen_selected,
                computer: Some(computer_chip.into_any_element()),
                files: Some(files_tab.into_any_element()),
                screen: screen_tab.map(IntoElement::into_any_element),
                more: Some(actions_menu.into_any_element()),
                drag_area: Some(spacer),
            };
            let content = render(&mut ui);
            let header = header
                .child(content)
                .children(ui.files)
                .children(ui.screen)
                .children(ui.drag_area)
                .children(ui.more);
            return vec![
                header.into_any_element(),
                parts::viewport(
                    root.find(Slot::ActiveSurface)
                        .expect("validated drawer viewport"),
                    body.take().unwrap(),
                ),
            ];
        }
        let collapse = gpui_kit::base::Button::new("inspector-computer-identity")
            .debug_selector(|| "inspector-computer-identity".into())
            .accessibility_label(collapse_label)
            .tooltip(crate::ui::components::tooltip(collapse_label))
            .size(px(theme::control_compact()))
            .flex_none()
            .rounded(px(visuals::corners().button))
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor())
            .hover(move |s| s.bg(unselected_hover_bg))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ContextDrawerEvent::Collapse)))
            .child(
                div()
                    .debug_selector(|| "inspector-computer-collapse-icon".into())
                    .child(
                        Icon::new("sidebar-drawer-collapse")
                            .with_size(px(drawer_metrics.controls.icon))
                            .color(t.muted),
                    ),
            );
        let header = header
            .child(self.device_tabs(&computer, cx))
            .child(spacer)
            .child(actions_menu)
            .child(collapse);
        let mut resources = available.visible().then(|| {
            h_flex()
                .id("inspector-resource-row")
                .debug_selector(|| "inspector-resource-row".into())
                .h(px(drawer_metrics.files.toolbar))
                .w_full()
                .flex_none()
                .px(px(visuals::spacing().normal))
                .items_center()
                .when(available.files, |row| row.child(files_tab))
                .children(screen_tab)
                .child(div().flex_1().min_w_0())
                .when(file_actions, |row| {
                    row.children(super::FilesBrowser::navigation_buttons(
                        self.files_browser.clone(),
                        cx,
                    ))
                })
                .when_some(preview_actions, |row, path| {
                    row.children(Self::preview_navigation(path, cx))
                })
                .children(primary_action)
        });
        let mut header = Some(header);
        parts::children(root, |n| match n.slot {
            Slot::DrawerHeader => {
                let mut bar = n
                    .paint
                    .apply(header.take()?, false)
                    .gap(px(n.gap_px().into()));
                if !n.paint.has_border_bottom() {
                    match drawer.divider {
                        po_theme::visuals::DrawerDivider::None => {}
                        po_theme::visuals::DrawerDivider::Full => {
                            bar = bar.border_b_1();
                        }
                        po_theme::visuals::DrawerDivider::Inset(inset) => {
                            bar = bar.child(
                                div()
                                    .debug_selector(|| "inspector-drawer-header-divider".into())
                                    .absolute()
                                    .bottom_0()
                                    .left(px(inset))
                                    .right(px(inset))
                                    .h(px(visuals::spacing().stroke))
                                    .bg(t.sidebar_divider),
                            );
                        }
                    }
                }
                Some(
                    gpui_kit::base::v_flex()
                        .w_full()
                        .flex_none()
                        .child(bar)
                        .children(resources.take())
                        .into_any_element(),
                )
            }
            Slot::ActiveSurface => Some(parts::viewport(n, body.take()?)),
            _ => None,
        })
    }
}
