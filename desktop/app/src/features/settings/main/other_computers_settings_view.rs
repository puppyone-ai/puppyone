//! Port of `OtherComputersSettings.tsx` (Settings › Computer access, behind
//! `HOST_DEVICES_AVAILABLE`): this computer's sharing — pause, its shared
//! folders, start at login — and the owner's other computers, each of which
//! can be removed after the system's own confirmation (`host:revoke-device`).
use super::super::settings_workspace_surface::{SettingsEvent, SettingsWorkspaceSurface};
use super::Page;
use crate::{
    features::hosts::{self, HostLink},
    localization::{bidi_isolate, t as tr, tf},
    theme::{self, Theme},
    ui::components::{
        AnchoredMenu, Button, ButtonVariant, Icon, Menu, MenuItem, MutedRow, ProductIcon,
        SettingRow, SettingsSection, SettingsSubsection, Switch,
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Disableable as _, h_flex, v_flex},
    component::Sizable as _,
};

impl SettingsWorkspaceSurface {
    /// Refresh the same discovery state as Home and the workbench.
    pub(in crate::features::settings) fn read_computers(&mut self, cx: &mut Context<Self>) {
        let catalog = hosts::global(cx);
        let link = hosts::host_link(cx);
        link.update(cx, |l, cx| {
            l.sync_account(cx);
            l.ensure(false, cx);
            l.refresh(cx);
        });
        hosts::refresh_catalog(true, true, cx);
        self.computers = vec![
            cx.observe(&catalog, |_, _, cx| cx.notify()),
            cx.observe(&link, |_, _, cx| {
                hosts::refresh_catalog(true, false, cx);
                cx.notify();
            }),
        ];
    }
    pub(super) fn other_computers(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        use crate::features::cloud::account::Status;
        let status = self
            .cloud
            .as_ref()
            .and_then(|c| c.read(cx).snapshot.as_ref().map(|s| s.status))
            .unwrap_or(Status::SignedOut);
        let restoring = status == Status::Restoring;
        let signed_in = crate::features::cloud::account::broker_and_binding(cx).is_some();
        let reauth = hosts::read(cx).is_some_and(|c| c.reauth);
        let available = signed_in && !restoring && !reauth;
        let remote = if available {
            self.other_computer_list(t, cx)
        } else if restoring {
            SettingsSubsection::new()
                .title(tr("hosts.settings.others"))
                .child(MutedRow::new(tr("common.status.loading")))
        } else {
            SettingsSubsection::new()
                .title(tr("hosts.settings.others"))
                .child(MutedRow::new(tr(if reauth {
                    "hosts.settings.sessionEnded"
                } else {
                    "hosts.settings.thisComputerDetail"
                })))
                .child(
                    h_flex().px(px(10.)).py(px(6.)).child(
                        Button::new("computers-sign-in")
                            .debug_selector(|| "sharing-sign-in".into())
                            .variant(ButtonVariant::OutlinePrimary)
                            .label(tr("settings.account.signInWithBrowser"))
                            .disabled(self.cloud.is_none())
                            .on_click(cx.listener(|s, _, _, cx| {
                                if let Some(cloud) = &s.cloud {
                                    cloud.read(cx).sign_in();
                                }
                            })),
                    ),
                )
        };
        SettingsSection::new(tr(Page::OtherComputers.title()))
            .child(self.this_computer(t, available, cx))
            .child(remote)
            .children(
                hosts::read(cx)
                    .and_then(|c| c.action_error)
                    .map(|key| MutedRow::new(tr(key)).danger()),
            )
            .children(self.computer_menu(cx))
            .into_any_element()
    }
    fn this_computer(
        &self,
        t: Theme,
        available: bool,
        cx: &mut Context<Self>,
    ) -> SettingsSubsection {
        let catalog = hosts::read(cx).filter(|_| available);
        let link = hosts::read_link(cx);
        let sharing = link.and_then(HostLink::sharing);
        let this_device = catalog.and_then(|c| c.this_device().map(str::to_owned));
        let mine = catalog.and_then(|c| c.this_registration());
        let rows = available
            .then(|| hosts::shared_rows(sharing.as_ref(), mine))
            .flatten();
        let home_access =
            mine.is_some_and(|device| device.shared_paths().any(|f| f.is_home && f.agent()));
        let local_name = mine
            .map(|d| d.name.clone())
            .or_else(|| link.map(|link| link.name.clone()))
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| tr("hosts.settings.thisComputer").to_owned());
        let no_folders =
            hosts::no_folders(rows.as_deref(), sharing.as_ref(), this_device.as_deref());
        let pending = catalog.is_some_and(|c| c.pending);
        let restart = catalog.is_some_and(|c| c.restart_required);
        let reconnect = available && link.is_some_and(HostLink::needs_reconnect);
        let outdated = sharing.as_ref().is_some_and(|s| s.state == "outdated");
        let can_extend = available && !restart && !reconnect && !outdated;
        let paused = sharing.as_ref().is_some_and(|s| s.paused);
        let can_pause = if paused {
            can_extend && this_device.is_some()
        } else {
            !outdated
                && (this_device.is_some()
                    || sharing.as_ref().is_some_and(|s| {
                        s.active.is_some() || s.registered.is_some() || s.device_id.is_some()
                    }))
        };
        let presence = if restart {
            tr("hosts.settings.restart").to_owned()
        } else if reconnect {
            tr("hosts.settings.reconnectHint").to_owned()
        } else {
            hosts::sharing_status(sharing.as_ref(), rows.as_ref().map(Vec::len))
        };
        let mut device = computer_row(t, "this-computer", local_name, presence);
        if can_pause {
            device = device.child(
                Button::new("sharing-pause")
                    .debug_selector(|| "sharing-pause".into())
                    .label(tr(if paused {
                        "hosts.sharing.resume"
                    } else {
                        "hosts.sharing.pause"
                    }))
                    .disabled(pending)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        hosts::host_link(cx).update(cx, |l, cx| l.set_paused(!paused, cx));
                    })),
            );
        }
        if reconnect && !restart {
            device = device.child(
                Button::new("sharing-reconnect")
                    .debug_selector(|| "sharing-reconnect".into())
                    .label(tr("hosts.settings.reconnect"))
                    .disabled(pending)
                    .on_click(cx.listener(|_, _, _, cx| {
                        hosts::host_link(cx).update(cx, |l, cx| l.reconnect(cx));
                    })),
            );
        }
        let mut list = SettingsSubsection::new()
            .title(tr("hosts.settings.localSharing"))
            .child(device);
        if can_extend
            && paused
            && sharing
                .as_ref()
                .is_some_and(|s| s.screen_mode.as_deref() == Some("off"))
        {
            list = list.child(MutedRow::new(tr("hosts.settings.resumeHint")));
        }
        if can_extend && !paused && sharing.as_ref().is_some_and(|status| status.home_pending) {
            list = list.child(MutedRow::new(tr("hosts.paths.homePending")));
        } else if can_extend && no_folders {
            list = list.child(MutedRow::new(tr("hosts.settings.emptyFolders")));
        } else if home_access {
            list = list.child(MutedRow::new(tr("hosts.paths.homeAccess")));
        }
        for row in rows.into_iter().flatten() {
            list = list.child(self.folder_row(t, row, pending, cx));
        }
        if can_extend {
            list = list.child(
                Button::new("sharing-add-folder")
                    .debug_selector(|| "sharing-add-folder".into())
                    .variant(ButtonVariant::Ghost)
                    .icon(Icon::new("plus").with_size(px(14.)))
                    .label(tr("puppytwo.place.addFolder"))
                    .disabled(pending)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::AddSharedFolder))),
            );
        }
        if let Some(status) = sharing.as_ref()
            && let Some(mode) = status.screen_mode.as_deref()
        {
            if status.screen_viewing {
                list = list.child(MutedRow::new(tr("hosts.screen.viewing")));
            }
            list = list.child(
                SettingRow::new(tr("hosts.screen.share")).control(
                    Switch::new("host-share-screen", tr("hosts.screen.share"))
                        .checked(mode != "off")
                        .disabled(mode == "off" && (!can_extend || paused || this_device.is_none()))
                        .on_change(|on, _, cx| {
                            hosts::host_link(cx).update(cx, |l, cx| {
                                l.set_screen_access(if on { "view" } else { "off" }, cx)
                            })
                        }),
                ),
            );
            if can_extend && !paused && mode != "off" {
                list = list.child(
                    SettingRow::new(tr("hosts.screen.control")).control(
                        Switch::new("host-control-screen", tr("hosts.screen.control"))
                            .checked(mode == "control")
                            .on_change(|on, _, cx| {
                                hosts::host_link(cx).update(cx, |l, cx| {
                                    l.set_screen_access(if on { "control" } else { "view" }, cx)
                                })
                            }),
                    ),
                );
            }
        }
        if let Some(autostart) = HostLink::autostart().filter(|_| {
            can_extend
                && this_device.is_some()
                && (!no_folders
                    || sharing.as_ref().is_some_and(|s| {
                        matches!(s.screen_mode.as_deref(), Some("view" | "control"))
                    }))
        }) {
            let surface = cx.weak_entity();
            let on = autostart.enabled();
            list = list.child(
                SettingRow::new(tr("hosts.sharing.startAtLogin")).control(
                    Switch::new("start-at-login", tr("hosts.sharing.startAtLogin"))
                        .checked(on)
                        .disabled(pending)
                        .on_change(move |enabled, _, cx| {
                            if let Some(failure) = hosts::start_at_login(&autostart, enabled) {
                                hosts::global(cx).update(cx, |c, cx| {
                                    c.action_error = Some(failure);
                                    cx.notify();
                                });
                            }
                            let _ = surface.update(cx, |_, cx| cx.notify());
                        }),
                ),
            );
        }
        list
    }
    fn folder_row(
        &self,
        t: Theme,
        row: hosts::SharedRow,
        pending: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ty = theme::ty();
        let (folder, name) = (row.id.clone(), row.name.clone());
        h_flex()
            .id(SharedString::from(format!("shared-folder-{}", row.id)))
            .when_some(row.path, |d, root| {
                d.tooltip(crate::ui::components::tooltip(root.display().to_string()))
            })
            .w_full()
            .min_h(px(32.))
            .gap(px(8.))
            .pl(px(36.))
            .pr(px(10.))
            .rounded(px(6.))
            .text_size(px(ty.ui.body))
            .text_color(t.text)
            .child(
                Icon::product(ProductIcon::Folder)
                    .with_size(px(14.))
                    .color(t.muted),
            )
            .child(div().flex_1().min_w_0().truncate().child(row.name))
            .child(
                div()
                    .text_size(px(ty.ui.meta))
                    .text_color(t.subtle)
                    .child(tr(if row.agent {
                        "hosts.agent.filesAndAgent"
                    } else if row.writable {
                        "hosts.catalog.editable"
                    } else {
                        "hosts.catalog.readOnly"
                    })),
            )
            .when(row.manageable, |d| {
                d.child(
                    Icon::new("chevron-right")
                        .with_size(px(13.))
                        .color(t.subtle),
                )
                .when(!pending, |d| {
                    d.cursor(theme::clickable_cursor())
                        .hover(|d| d.bg(t.hover))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SettingsEvent::FolderSharing {
                                folder: folder.clone(),
                                name: name.clone(),
                            })
                        }))
                })
            })
            .into_any_element()
    }
    fn other_computer_list(&self, t: Theme, cx: &mut Context<Self>) -> SettingsSubsection {
        let catalog = hosts::read(cx);
        let failed = catalog.is_some_and(|c| c.error());
        let pending = catalog.is_some_and(|c| c.pending);
        let mut list = SettingsSubsection::new().title(tr("hosts.settings.others"));
        if failed {
            list = list.child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .px(px(10.))
                    .py(px(4.))
                    .text_size(px(theme::ty().ui.body))
                    .text_color(t.muted)
                    .child(tr("hosts.catalog.unavailable"))
                    .child(
                        Button::new("computers-retry")
                            .label(tr("common.action.retry"))
                            .disabled(catalog.is_some_and(|c| c.reading()))
                            .on_click(
                                cx.listener(|_, _, _, cx| hosts::refresh_catalog(true, true, cx)),
                            ),
                    ),
            );
        }
        let Some(catalog) = catalog.filter(|c| c.loaded()) else {
            return if failed {
                list
            } else {
                list.child(MutedRow::new(tr("common.status.loading")))
            };
        };
        let now = chrono::Utc::now().timestamp();
        let others: Vec<_> = catalog
            .others()
            .map(|d| {
                let presence = if d.online && d.shared_paths().next().is_some() {
                    catalog.machine_detail(d, true)
                } else {
                    hosts::presence(d.online, d.last_seen_at.as_deref(), now)
                };
                (
                    d.id.clone(),
                    catalog.device_label(d),
                    presence,
                    catalog.removable(&d.id, cx),
                )
            })
            .collect();
        if others.is_empty() && !failed {
            return list.child(MutedRow::new(tr("hosts.settings.noOthers")));
        }
        for (id, name, presence, removable) in others {
            list = list.child(
                computer_row(t, &id, name.clone(), presence).when(removable, |row| {
                    row.child(self.computer_more(id, name, pending, cx))
                }),
            );
        }
        list
    }
    /// `ComputerActionsMenu`'s trigger.
    fn computer_more(
        &self,
        id: String,
        name: String,
        pending: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        Button::new(SharedString::from(format!("computer-more-{id}")))
            .variant(ButtonVariant::Ghost)
            .icon(Icon::new("ellipsis").with_size(px(16.)))
            .accessibility_label(tf(
                "hosts.home.computerActions",
                &[("host", bidi_isolate(&name).into())],
            ))
            .disabled(pending)
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                s.computer_menu = Some((id.clone(), name.clone(), e.position()));
                cx.notify();
            }))
    }
    /// The open computer's one action: remove it, after the system asks.
    fn computer_menu(&self, cx: &mut Context<Self>) -> Option<AnchoredMenu> {
        let (id, name, position) = self.computer_menu.clone()?;
        if !hosts::read(cx)?.removable(&id, cx) {
            return None;
        }
        let close = cx.weak_entity();
        let label = tf(
            "hosts.settings.removeComputer",
            &[("host", bidi_isolate(&name).into())],
        );
        let remove = close.clone();
        let menu = Menu::new("computer-actions")
            .min_w(px(210.))
            .items([MenuItem::new(label)
                .icon("trash-2")
                .danger()
                .on_click(move |window, cx| {
                    let _ = remove.update(cx, |s, cx| {
                        s.computer_menu = None;
                        s.confirm_remove(id.clone(), window, cx);
                    });
                })])
            .on_dismiss({
                let close = close.clone();
                move |_, cx| {
                    let _ = close.update(cx, |s, cx| {
                        s.computer_menu = None;
                        cx.notify();
                    });
                }
            });
        Some(
            AnchoredMenu::new("computer-actions-anchor", position, menu).on_dismiss(
                move |_, cx| {
                    let _ = close.update(cx, |s, cx| {
                        s.computer_menu = None;
                        cx.notify();
                    });
                },
            ),
        )
    }
    /// `host:revoke-device`'s warning, then the removal.
    fn confirm_remove(&mut self, device: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scope) = hosts::read(cx).and_then(|c| c.removal_scope(&device, cx)) else {
            return;
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            tr("native.host.revoke.title"),
            Some(tr("native.host.revoke.message")),
            &[tr("native.host.cancel"), tr("native.host.remove")],
            cx,
        );
        cx.spawn(async move |_, cx| {
            if answer.await == Ok(1) {
                cx.update(|cx| {
                    hosts::global(cx).update(cx, |c, cx| {
                        if c.removal_scope(&device, cx).as_ref() == Some(&scope) {
                            c.remove_device(device, cx);
                        }
                    })
                });
            }
        })
        .detach();
        cx.notify();
    }
}

/// `.computer-access-device`: the computer mark, its name and presence;
/// actions follow.
fn computer_row(t: Theme, id: &str, name: String, presence: String) -> Stateful<Div> {
    let ty = theme::ty();
    let selector = format!("computer-{id}");
    h_flex()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .w_full()
        .min_h(px(44.))
        .gap(px(10.))
        .px(px(10.))
        .child(
            div()
                .size(px(26.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .bg(t.control)
                .child(
                    Icon::product(ProductIcon::Local)
                        .with_size(px(16.))
                        .color(t.muted),
                ),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(ty.ui.body))
                        .text_color(t.text)
                        .child(name),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(ty.ui.meta))
                        .text_color(t.subtle)
                        .child(presence),
                ),
        )
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/settings/component/po_app/settings/main/other_computers_settings_view.rs"]
mod component_tests;
