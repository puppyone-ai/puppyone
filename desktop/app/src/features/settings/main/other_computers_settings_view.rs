//! This computer owns permission changes. The other computers only report
//! status and grants through the account catalog and the live status feed.
use super::super::settings_workspace_surface::{SettingsEvent, SettingsWorkspaceSurface};
use super::Page;
use crate::{
    features::hosts::{self, HostLink},
    localization::{bidi_isolate, t as tr, tf},
    theme::{self, Theme},
    ui::components::{
        AnchoredMenu, Button, ButtonVariant, Icon, Menu, MenuItem, MutedRow, ProductIcon,
        SettingRow, SettingsNote, SettingsSection, SettingsSubsection, Switch,
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Disableable as _, h_flex, v_flex},
    component::Sizable as _,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Checking,
    SignedOut,
    Revoked,
    Ready,
}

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
        let feed = hosts::host_status_feed(cx);
        self.computers = vec![
            cx.observe(&feed, |_, _, cx| cx.notify()),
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
        let access = if status == Status::Restoring {
            Access::Checking
        } else if hosts::read(cx).is_some_and(|c| c.reauth) {
            Access::Revoked
        } else if crate::features::cloud::account::broker_and_binding(cx).is_some() {
            Access::Ready
        } else {
            Access::SignedOut
        };
        let remote = if access == Access::Ready {
            self.other_computer_list(t, cx)
        } else {
            SettingsSubsection::new()
                .title(tr("hosts.settings.others"))
                .child(MutedRow::new(tr(if access == Access::Checking {
                    "common.status.loading"
                } else {
                    "hosts.settings.signInList"
                })))
        };
        SettingsSection::new(tr(Page::OtherComputers.title()))
            .child(self.this_computer(t, access, cx))
            .child(remote)
            .children(self.computer_menu(cx))
            .into_any_element()
    }
    fn this_computer(
        &self,
        t: Theme,
        access: Access,
        cx: &mut Context<Self>,
    ) -> SettingsSubsection {
        let available = access == Access::Ready;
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
        let status = sharing.as_ref();
        let screen_mode = status.and_then(|s| s.screen_mode.as_deref());
        let online = status.is_some_and(|s| s.state == "online" && !s.paused);
        let mut device = computer_row(
            t,
            "this-computer",
            local_name,
            if outdated {
                tr("hosts.catalog.offline")
            } else {
                hosts::connection_status(status)
            },
            online,
            None,
        );
        if matches!(access, Access::SignedOut | Access::Revoked) {
            device = device.child(
                Button::new("computers-sign-in")
                    .debug_selector(|| "sharing-sign-in".into())
                    .variant(ButtonVariant::OutlinePrimary)
                    .label(tr("settings.account.signInWithBrowser"))
                    .disabled(self.cloud.is_none())
                    .on_click(|_, _, cx| {
                        crate::features::cloud::account::sign_in_or_reopen(cx);
                    }),
            );
        }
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
        // Keep the recovery action next to its reason. A refused login must
        // still allow stopping an existing screen session or pausing access.
        let reason = match access {
            Access::Checking => Some("common.status.loading"),
            Access::SignedOut => Some("hosts.settings.signInLocal"),
            Access::Revoked => Some("hosts.settings.sessionEnded"),
            Access::Ready if restart => Some("hosts.settings.restart"),
            Access::Ready if reconnect => Some("hosts.settings.reconnectHint"),
            Access::Ready if outdated => Some("hosts.sharing.outdated"),
            Access::Ready if paused => Some("hosts.settings.resumeHint"),
            _ => None,
        };
        let mut list = SettingsSubsection::new()
            .title(tr("hosts.settings.thisComputer"))
            .child(device)
            .child(SettingsNote::new(tr(
                reason.unwrap_or("hosts.settings.permissions")
            )));
        let add = Button::new("sharing-add-folder")
            .variant(ButtonVariant::Ghost)
            .icon(Icon::new("plus").with_size(px(14.)))
            .label(tr("puppytwo.place.addFolder"))
            .disabled(!can_extend || pending);
        let add = if can_extend {
            add.debug_selector(|| "sharing-add-folder".into())
                .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::AddSharedFolder)))
        } else {
            add
        };
        list = list.child(SettingRow::new(tr("hosts.settings.folders")).control(add));
        if can_extend && !paused && status.is_some_and(|s| s.home_pending) {
            list = list.child(SettingsNote::new(tr("hosts.paths.homePending")));
        } else if can_extend && no_folders {
            list = list.child(SettingsNote::new(tr("hosts.paths.none")));
        } else if home_access {
            list = list.child(SettingsNote::new(tr("hosts.paths.homeAccess")));
        }
        for row in rows.into_iter().flatten() {
            list = list.child(self.folder_row(t, row, pending, cx));
        }
        if let Some(mode) = screen_mode {
            let viewing = matches!(mode, "view" | "control");
            let blocked = reason.or_else(|| {
                this_device
                    .is_none()
                    .then_some("hosts.settings.needsConnection")
            });
            let view = Switch::new("host-share-screen", tr("hosts.screen.share"))
                .checked(viewing)
                .disabled(!viewing && blocked.is_some())
                .on_change(|on, _, cx| {
                    hosts::host_link(cx).update(cx, |l, cx| {
                        l.set_screen_access(if on { "view" } else { "off" }, cx)
                    })
                });
            let control = Switch::new("host-control-screen", tr("hosts.screen.control"))
                .checked(mode == "control")
                .disabled(!viewing || blocked.is_some())
                .on_change(|on, _, cx| {
                    hosts::host_link(cx).update(cx, |l, cx| {
                        l.set_screen_access(if on { "control" } else { "view" }, cx)
                    })
                });
            list = list.child(SettingRow::new(tr("hosts.screen.share")).control(
                match blocked.filter(|_| !viewing) {
                    Some(key) => view.opacity(0.5).tooltip(tr(key)),
                    None => view,
                },
            ));
            if status.is_some_and(|s| s.screen_viewing) {
                list = list.child(SettingsNote::new(tr("hosts.screen.viewing")));
            } else if reason.is_none()
                && !viewing
                && let Some(key) = blocked
            {
                list = list.child(SettingsNote::new(tr(key)));
            }
            list = list.child(SettingRow::new(tr("hosts.screen.control")).control(
                match blocked.or_else(|| (!viewing).then_some("hosts.settings.viewFirst")) {
                    Some(key) => control.opacity(0.5).tooltip(tr(key)),
                    None => control,
                },
            ));
        }
        if let Some(key) = hosts::read(cx).and_then(|c| c.action_error)
            && key != "hosts.settings.removeFailure"
        {
            list = list.child(SettingsNote::new(tr(key)).danger());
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
        let permissions = hosts::permission_labels([row.access]);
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
                    .child(permissions),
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
        if catalog.and_then(|c| c.action_error) == Some("hosts.settings.removeFailure") {
            list = list.child(SettingsNote::new(tr("hosts.settings.removeFailure")).danger());
        }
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
                let online = !failed && !d.paused() && catalog.reachable(d, cx);
                let presence = if failed {
                    tr("hosts.agent.state.unknown")
                } else if d.paused() {
                    tr("hosts.sharing.paused")
                } else if online {
                    tr("hosts.catalog.online")
                } else {
                    tr("hosts.catalog.offline")
                };
                let detail = if online {
                    let scope = catalog.machine_detail(d, online);
                    let grants =
                        hosts::permission_labels(d.shared_paths().map(|folder| folder.access()));
                    Some(if grants.is_empty() {
                        scope
                    } else {
                        format!("{scope} · {grants}")
                    })
                } else {
                    let seen = hosts::presence(false, d.last_seen_at.as_deref(), now);
                    (!failed && !d.paused() && seen != tr("hosts.catalog.offline")).then_some(seen)
                };
                (
                    d.id.clone(),
                    catalog.device_label(d),
                    presence,
                    online,
                    detail,
                    catalog.removable(&d.id, cx),
                )
            })
            .collect();
        if others.is_empty() && !failed {
            return list.child(MutedRow::new(tr("hosts.settings.noOthers")));
        }
        for (id, name, presence, online, detail, removable) in others {
            list = list.child(
                computer_row(t, &id, name.clone(), presence, online, detail)
                    .when(removable, |row| {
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

/// One identity row per machine. Status is explicit even without colour.
fn computer_row(
    t: Theme,
    id: &str,
    name: String,
    presence: &str,
    online: bool,
    detail: Option<String>,
) -> Stateful<Div> {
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
                    h_flex()
                        .gap(px(8.))
                        .min_w_0()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(ty.ui.body))
                                .text_color(t.text)
                                .child(name),
                        )
                        .child(
                            h_flex()
                                .gap(px(5.))
                                .flex_shrink_0()
                                .child(div().size(px(6.)).rounded_full().bg(if online {
                                    t.success
                                } else {
                                    t.subtle
                                }))
                                .child(
                                    div()
                                        .text_size(px(ty.ui.meta))
                                        .text_color(t.muted)
                                        .child(presence.to_owned()),
                                ),
                        ),
                )
                .when_some(detail, |row, label| {
                    row.child(
                        div()
                            .text_size(px(ty.ui.meta))
                            .text_color(t.subtle)
                            .child(label),
                    )
                }),
        )
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/settings/component/po_app/settings/main/other_computers_settings_view.rs"]
mod component_tests;
