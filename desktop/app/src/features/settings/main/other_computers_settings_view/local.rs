//! Inbound access and individual grants belong to this computer. Stopping
//! live sharing remains available even if credentials or deployment expire.
use super::*;
use crate::features::settings::ComputerAction;

impl LocalAccess {
    fn automatic(&self, surface: &SettingsWorkspaceSurface, cx: &App) -> bool {
        self.available()
            && computers::read_link(cx)
                .is_some_and(LocalServerConnection::supports_automatic_access)
            && surface.preferences.read(cx).state.automatic_computer_access
    }

    pub(super) fn enabled(&self, surface: &SettingsWorkspaceSurface, cx: &App) -> bool {
        !self.sharing.as_ref().is_some_and(|s| s.paused)
            && (self.automatic(surface, cx)
                || self.sharing.as_ref().is_some_and(|s| {
                    s.state != "off"
                        && (s.active.is_some() || s.device_id.is_some() || s.state == "online")
                }))
    }
}

impl SettingsWorkspaceSurface {
    pub(super) fn local_panel(&self, state: &LocalAccess, t: Theme, cx: &Context<Self>) -> Div {
        let mac = crate::platform::conventions::Conventions::current().os
            == crate::platform::os::Os::Macos;
        let title = tr(if mac {
            "settings.computers.useMac"
        } else {
            "settings.computers.useLocal"
        });
        let status = state.sharing.as_ref();
        let paused = status.is_some_and(|s| s.paused);
        let enabled = state.enabled(self, cx);
        let automatic_supported =
            computers::read_link(cx).is_some_and(LocalServerConnection::supports_automatic_access);
        let mut head = heading(t, title, tr("settings.computers.onlyMine"));
        let reason = match state.progress {
            Some(ConnectionProgress::RetryPending) => Some("hosts.settings.reconnectFailure"),
            Some(ConnectionProgress::Connecting) => Some("hosts.sharing.connecting"),
            _ if paused && state.can_pause => None,
            _ => state.reason,
        };
        if state.available() && (automatic_supported || state.can_pause) {
            let prefs = self.preferences.read(cx);
            let disabled = state.pending
                || !prefs.loaded
                || prefs.error.is_some()
                || (!enabled && reason.is_some())
                || (paused && !state.can_pause);
            let surface = cx.weak_entity();
            head = head.child(
                Switch::new("automatic-computer-access", title)
                    .checked(enabled)
                    .disabled(disabled)
                    .tooltip(tr("hosts.settings.automaticAccessHint"))
                    .on_change(move |on, _, cx| {
                        let _ = surface.update(cx, |s, cx| s.set_inbound(on, cx));
                    }),
            );
        } else if matches!(state.access, Access::SignedOut | Access::Revoked) {
            head = head.child(
                Button::new("computer-access-account")
                    .debug_selector(|| "computer-access-account".into())
                    .variant(ButtonVariant::OutlinePrimary)
                    .label(tr("settings.sidebar.account"))
                    .disabled(self.cloud.is_none())
                    .on_click(cx.listener(|s, _, _, cx| s.select_page(Page::Account, cx))),
            );
        }
        let mut body = panel().child(head);
        if let Some(reason) = reason {
            let mut row = h_flex()
                .w_full()
                .gap(px(8.))
                .justify_between()
                .child(access_description(t, tr(reason)));
            if state.progress == Some(ConnectionProgress::RetryPending) {
                row = row.child(
                    Button::new("sharing-retry")
                        .debug_selector(|| "sharing-retry".into())
                        .label(tr("common.action.retry"))
                        .disabled(state.pending)
                        .on_click(cx.listener(|_, _, _, cx| {
                            computers::local_server(cx).update(cx, |l, cx| l.retry_connection(cx));
                        })),
                );
            } else if state.reconnect {
                row = row.child(
                    Button::new("sharing-reconnect")
                        .debug_selector(|| "sharing-reconnect".into())
                        .label(tr("hosts.settings.reconnect"))
                        .disabled(state.pending)
                        .on_click(cx.listener(|_, _, _, cx| {
                            computers::local_server(cx).update(cx, |l, cx| l.reconnect(cx));
                        })),
                );
            } else if state.access == Access::Unavailable {
                row =
                    row.child(
                        Button::new("retry-computer-discovery")
                            .debug_selector(|| "retry-computer-discovery".into())
                            .label(tr("common.action.retry"))
                            .on_click(cx.listener(|s, _, _, cx| {
                                computers::discover(&s.preferences, true, cx)
                            })),
                    );
            }
            body = body.child(row);
        }
        if state.access == Access::Revoked {
            body = body.child(access_description(t, tr("hosts.settings.verifyHint")));
        }
        if !state.available() && state.can_pause && !paused {
            body = body.child(
                Button::new("sharing-pause")
                    .debug_selector(|| "sharing-pause".into())
                    .label(tr("hosts.sharing.pause"))
                    .disabled(state.pending)
                    .on_click(cx.listener(|_, _, _, cx| {
                        computers::local_server(cx).update(cx, |l, cx| l.set_paused(true, cx));
                    })),
            );
        }
        if state.available() && !automatic_supported && !state.can_pause {
            body = body.child(access_description(t, tr("hosts.settings.separateProfile")));
        }
        if state.available() && !enabled {
            return body;
        }
        let blocked =
            !state.available() || state.reason.is_some() || state.pending || !state.registered;
        if state.available() {
            body = body.child(self.folder_disclosure(state, t, cx));
            if self.access_page == AccessPage::Folders {
                body = body.child(self.folder_rows(state, t, cx));
            }
        }
        if let Some(mode) = status.and_then(|s| s.screen_mode.as_deref()) {
            let mut row = line(t, Some("monitor"), "settings.computers.screen");
            let offered = flags::personal_screen_offered(cx);
            if mode == "off" && offered && self.personal_upgrade(cx) && state.available() {
                row = row.child(self.upgrade_link(t, cx));
            } else if blocked && mode == "off" || !offered && mode == "off" {
                row = row.child(fixed(
                    t,
                    tr(if !offered {
                        "hosts.settings.screenUnavailable"
                    } else {
                        "hosts.settings.off"
                    }),
                ));
            } else {
                row = row.child(self.screen_menu(mode, blocked || !offered, t, cx));
            }
            body = body.child(row);
        }
        if let Some(on) = status.and_then(|s| s.device_exec) {
            let row = line(t, Some("terminal"), "settings.computers.commands");
            body = body.child(if blocked && !on {
                row.child(fixed(t, tr("hosts.settings.off")))
            } else {
                row.child(self.command_menu(on, blocked, t, cx))
            });
        }
        body
    }

    fn set_inbound(&mut self, on: bool, cx: &mut Context<Self>) {
        let state = LocalAccess::read(cx);
        let link = computers::local_server(cx);
        let paused = state.sharing.as_ref().is_some_and(|s| s.paused);
        if !state.available() || state.pending || on == state.enabled(self, cx) {
            return;
        }
        if on && paused && state.can_pause {
            link.update(cx, |l, cx| l.set_paused(false, cx));
        } else if !on && !state.automatic(self, cx) && state.can_pause {
            // A manually shared server has no automatic preference to opt out of.
            link.update(cx, |l, cx| l.set_paused(true, cx));
        } else if link.read(cx).supports_automatic_access() && (!on || state.reason.is_none()) {
            self.preferences.update(cx, |p, cx| {
                p.change(|p| p.automatic_computer_access = on, cx)
            });
            computers::discover(&self.preferences, true, cx);
        }
        if !on {
            self.access_page = AccessPage::Overview;
        }
        cx.notify();
    }

    pub(super) fn personal_upgrade(&self, cx: &App) -> bool {
        // The gateway accepts any qualifying workspace on the account.
        // Unknown plans are not a denial and must not block an existing grant.
        flags::payments_enabled(&self.preferences, cx)
            && flags::cloud_enabled(&self.preferences, cx)
            && flags::personal_screen_offered(cx)
            && cloud::current_memberships(cx).is_some_and(|m| {
                !m.organizations().is_empty()
                    && m.organizations()
                        .iter()
                        .all(|o| o.plan_id.as_deref() == Some("free"))
            })
    }

    pub(super) fn upgrade_link(&self, t: Theme, cx: &Context<Self>) -> impl IntoElement {
        let label = tf(
            "native.plan.upgradeTo",
            &[("plan", tr("native.plan.name.pro").into())],
        );
        gpui_kit::base::Button::new("computer-upgrade")
            .debug_selector(|| "computer-upgrade".into())
            .accessibility_label(label.clone())
            .flex()
            .items_center()
            .h(px(28.))
            .text_color(t.accent_text)
            .cursor(theme::clickable_cursor())
            .hover(|d| d.underline())
            .child(label)
            .on_click(cx.listener(|s, _, _, cx| s.select_page(Page::Plan, cx)))
    }

    fn screen_menu(
        &self,
        mode: &str,
        blocked: bool,
        t: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let options = ["off", "view", "control"]
            .into_iter()
            .map(|target| {
                let selected = mode == target;
                let host = cx.weak_entity();
                choice(
                    format!("host-screen-{target}"),
                    screen_label(target),
                    selected,
                )
                .disabled(blocked && target != "off")
                .on_click(move |_, cx| {
                    if selected {
                        return;
                    }
                    if target == "control" {
                        let _ = host.update(cx, |s, cx| s.open_access_dialog(Action::Control, cx));
                    } else {
                        computers::local_server(cx)
                            .update(cx, |l, cx| l.set_screen_access(target, cx));
                    }
                })
            })
            .collect();
        value_menu(
            "host-screen-mode",
            tr("settings.computers.screen"),
            tr(screen_label(mode)),
            options,
            t,
        )
    }

    fn command_menu(
        &self,
        enabled: bool,
        blocked: bool,
        t: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let host = cx.weak_entity();
        let key = "settings.computers.anyCommand";
        let options = vec![
            choice("host-commands-off", "hosts.settings.off", !enabled).on_click(move |_, cx| {
                if enabled {
                    computers::local_server(cx)
                        .update(cx, |l, cx| l.set_computer_execution(false, cx));
                }
            }),
            choice("host-commands-on", key, enabled)
                .disabled(blocked)
                .on_click(move |_, cx| {
                    if !enabled {
                        let _ = host.update(cx, |s, cx| s.open_access_dialog(Action::Commands, cx));
                    }
                }),
        ];
        value_menu(
            "host-device-exec",
            tr("settings.computers.commands"),
            tr(if enabled { key } else { "hosts.settings.off" }),
            options,
            t,
        )
    }

    fn folder_disclosure(
        &self,
        state: &LocalAccess,
        t: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let expanded = self.access_page == AccessPage::Folders;
        let summary = if state.home_pending {
            tr("hosts.paths.homePending").to_owned()
        } else if let Some(rows) = &state.rows {
            folder_names(rows.iter().map(|r| r.name.clone()))
        } else {
            tr("common.status.loading").to_owned()
        };
        let name = tr("settings.computers.files");
        gpui_kit::base::Button::new("access-folders")
            .debug_selector(|| "access-folders".into())
            .accessibility_label(format!("{name} · {summary}"))
            .flex()
            .items_center()
            .min_h(px(44.))
            .w_full()
            .min_w_0()
            .gap(px(11.))
            .cursor(theme::clickable_cursor())
            .text_color(t.muted)
            .hover(move |d| d.text_color(t.text))
            .child(
                Icon::product(crate::ui::components::ProductIcon::Folder)
                    .with_size(px(17.))
                    .color(t.muted),
            )
            .child(div().flex_1().min_w_0().child(name))
            .child(
                h_flex()
                    .gap(px(6.))
                    .max_w(relative(0.60))
                    .when(!expanded, |d| {
                        d.child(div().min_w_0().truncate().text_color(t.text).child(summary))
                    })
                    .child(
                        Icon::new(if expanded {
                            "chevron-up"
                        } else {
                            "chevron-down"
                        })
                        .with_size(px(13.))
                        .color(t.muted),
                    ),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                s.access_page = if expanded {
                    AccessPage::Overview
                } else {
                    AccessPage::Folders
                };
                cx.notify();
            }))
    }

    fn folder_rows(&self, state: &LocalAccess, t: Theme, cx: &Context<Self>) -> Div {
        let blocked = state.reason.is_some() || state.pending;
        let mut rows = v_flex().w_full().min_w_0().pl(px(28.));
        if state.home_pending {
            rows = rows.child(access_description(t, tr("hosts.paths.homePending")));
        } else if state.no_folders {
            rows = rows.child(access_description(t, tr("hosts.paths.none")));
        }
        for row in state.rows.iter().flatten() {
            let id = format!("shared-folder-{}", row.id);
            let mut line = h_flex()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .w_full()
                .min_w_0()
                .h(px(38.))
                .gap(px(11.))
                .child(FolderIcon::blue().size_px(20.))
                .child(div().flex_1().min_w_0().truncate().child(row.name.clone()));
            let mut hint = row
                .path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default();
            if state.home.as_ref() == Some(&row.id) {
                hint.push_str(&format!("\n{}", tr("hosts.paths.homeAccess")));
            }
            if !hint.is_empty() {
                line = line.tooltip(tooltip(hint));
            }
            let current = if row.access.write && row.access.execution.agent {
                2
            } else {
                usize::from(row.access.write)
            };
            let levels = [
                "hosts.settings.view",
                "native.menu.edit",
                "settings.computers.editAgents",
            ];
            if row.manageable && !blocked {
                let mut options = vec![];
                if let Some(status) = state.sharing.as_ref().filter(|_| row.path.is_some()) {
                    let supported = status.access();
                    for (level, label) in levels.into_iter().enumerate() {
                        let action = ComputerAction::FolderPermission {
                            folder: row.id.clone(),
                            name: row.name.clone(),
                            writable: level > 0,
                            agent: level == 2,
                        };
                        let target = cx.weak_entity();
                        let unsupported = (level > current && !supported.write)
                            || (level == 2 && !supported.execution.agent);
                        options.push(
                            choice(
                                format!("folder-{}-{level}", row.id),
                                label,
                                current == level,
                            )
                            .disabled(unsupported)
                            .on_click(move |_, cx| {
                                if level != current {
                                    let _ = target.update(cx, |_, cx| {
                                        cx.emit(SettingsEvent::Computer(action.clone()))
                                    });
                                }
                            }),
                        );
                    }
                }
                let host = cx.weak_entity();
                let folder = row.id.clone();
                let name = row.name.clone();
                options.push(
                    MenuItem::new(tr("hosts.settings.manage"))
                        .icon("sliders-horizontal")
                        .selector(format!("manage-folder-{folder}"))
                        .on_click(move |_, cx| {
                            let _ = host.update(cx, |_, cx| {
                                cx.emit(SettingsEvent::FolderSharing {
                                    folder: folder.clone(),
                                    name: name.clone(),
                                })
                            });
                        }),
                );
                line = line.child(value_menu(
                    format!("permissions-{}", row.id),
                    tr("settings.computers.files"),
                    tr(levels[current]),
                    options,
                    t,
                ));
            } else {
                line = line.child(fixed(t, tr(levels[current])));
            }
            rows = rows.child(line);
        }
        rows.when(!blocked, |d| {
            d.child(
                gpui_kit::base::Button::new("sharing-add-folder")
                    .debug_selector(|| "sharing-add-folder".into())
                    .accessibility_label(tr("settings.computers.addFolder"))
                    .h(px(38.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_start()
                    .gap(px(11.))
                    .text_color(t.muted)
                    .cursor(theme::clickable_cursor())
                    .hover(move |d| d.text_color(t.text))
                    .child(
                        div()
                            .px(px(3.))
                            .child(Icon::new("plus").with_size(px(14.)).color(t.muted)),
                    )
                    .child(tr("settings.computers.addFolder"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::AddSharedFolder))),
            )
        })
    }
}
