//! This computer owns permission changes. The other computers only report
//! status and grants through the account catalog and the live status feed.
use super::super::settings_workspace_surface::{SettingsEvent, SettingsWorkspaceSurface};
use super::Page;
use crate::{
    features::hosts::{self, HostLink},
    localization::{bidi_isolate, t as tr, tf},
    theme::{self, Theme},
    ui::components::{
        Button, ButtonVariant, ComputerIdentity, ComputerMark, FolderIcon, Icon, MutedRow,
        SettingsNote, SettingsSection, Switch, peer_identity,
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Disableable as _, h_flex, v_flex},
    component::Sizable as _,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ComputerList {
    Sidebar,
    Security,
}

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
        let access = if matches!(
            status,
            Status::Restoring | Status::SigningIn | Status::SigningOut
        ) {
            Access::Checking
        } else if hosts::read(cx).is_some_and(|c| c.reauth) {
            Access::Revoked
        } else if crate::features::cloud::account::broker_and_binding(cx).is_some() {
            Access::Ready
        } else {
            Access::SignedOut
        };
        let remote = if access == Access::Ready {
            self.other_computer_list(t, ComputerList::Sidebar, cx)
        } else {
            access_panel(t).child(MutedRow::new(tr(match access {
                Access::Checking => "common.status.loading",
                Access::Revoked => "hosts.settings.verifyHint",
                _ => "hosts.settings.signInList",
            })))
        };
        SettingsSection::new(tr(Page::OtherComputers.title()))
            .child(access_group(
                t,
                "hosts.settings.thisComputer",
                self.this_computer(t, access, cx),
            ))
            .child(access_group(t, "hosts.settings.others", remote))
            .when(access == Access::Ready, |section| {
                section.child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .gap(px(12.))
                        .px(px(10.))
                        .child(SettingsNote::new(tr("hosts.settings.addHint")))
                        .child(
                            Button::new("manage-devices")
                                .variant(ButtonVariant::Ghost)
                                .label(tr("hosts.settings.manageDevices"))
                                .on_click(
                                    cx.listener(|s, _, _, cx| s.select_page(Page::Account, cx)),
                                ),
                        ),
                )
            })
            .into_any_element()
    }
    fn this_computer(&self, t: Theme, access: Access, cx: &mut Context<Self>) -> Div {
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
            mine.and_then(|device| device.shared_paths().find(|f| f.is_home && f.agent()));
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
            ComputerIdentity::local_default(),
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
                Button::new("computer-access-account")
                    .debug_selector(|| "computer-access-account".into())
                    .variant(ButtonVariant::OutlinePrimary)
                    .label(tr("settings.sidebar.account"))
                    .disabled(self.cloud.is_none())
                    .on_click(cx.listener(|s, _, _, cx| s.select_page(Page::Account, cx))),
            );
        }
        if can_pause {
            device = device.child(
                Button::new("sharing-pause")
                    .debug_selector(|| "sharing-pause".into())
                    .icon(
                        Icon::new(if paused { "play" } else { "circle-pause" }).with_size(px(14.)),
                    )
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
            Access::Revoked => Some("hosts.settings.accessRevoked"),
            Access::Ready if restart => Some("hosts.settings.restart"),
            Access::Ready if reconnect => Some("hosts.settings.reconnectHint"),
            Access::Ready if outdated => Some("hosts.sharing.outdated"),
            Access::Ready if paused => Some("hosts.settings.resumeHint"),
            _ => None,
        };
        let mut list = access_panel(t).child(device);
        if let Some(key) = reason {
            list = list.child(access_note(key));
        }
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
        let mut folders = v_flex().w_full().min_w_0().pt(px(8.)).pb(px(10.)).child(
            h_flex()
                .w_full()
                .pl(px(18.))
                .pr(px(10.))
                .min_h(px(34.))
                .gap(px(10.))
                .justify_between()
                .text_size(px(theme::ty().ui.body))
                .text_color(t.text)
                .child(
                    div()
                        .min_w_0()
                        .font_weight(FontWeight::MEDIUM)
                        .child(tr("hosts.settings.folders")),
                )
                .child(add),
        );
        if can_extend && !paused && status.is_some_and(|s| s.home_pending) {
            folders = folders.child(access_note("hosts.paths.homePending"));
        } else if can_extend && no_folders {
            folders = folders.child(access_note("hosts.paths.none"));
        }
        for row in rows.into_iter().flatten() {
            let home = home_access.is_some_and(|f| f.id == row.id);
            folders = folders.child(self.folder_row(t, row, home, pending, cx));
        }
        list = list.child(rule(t)).child(folders);
        if let Some(enabled) = status.and_then(|s| s.device_exec) {
            let blocked = !enabled && (reason.is_some() || this_device.is_none());
            let toggle = Switch::new("host-device-exec", tr("hosts.exec.allow"))
                .checked(enabled)
                .disabled(blocked)
                .on_change(|on, _, cx| {
                    hosts::host_link(cx).update(cx, |l, cx| l.set_device_exec(on, cx))
                });
            list = list
                .child(rule(t))
                .child(permission_row(
                    t,
                    "terminal",
                    "hosts.exec.allow",
                    blocked,
                    toggle,
                ))
                .child(access_note("hosts.exec.scope"));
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
            let view_blocked = blocked.filter(|_| !viewing);
            list = list.child(rule(t)).child(permission_row(
                t,
                "monitor",
                "hosts.screen.share",
                view_blocked.is_some(),
                match view_blocked {
                    Some(key) => view.opacity(0.5).tooltip(tr(key)),
                    None => view,
                },
            ));
            if status.is_some_and(|s| s.screen_viewing) {
                list = list.child(access_note("hosts.screen.viewing"));
            } else if reason.is_none()
                && let Some(key) = view_blocked
            {
                list = list.child(access_note(key));
            }
            let control_blocked =
                blocked.or_else(|| (!viewing).then_some("hosts.settings.viewFirst"));
            list = list.child(rule(t)).child(permission_row(
                t,
                "mouse-pointer-2",
                "hosts.screen.control",
                control_blocked.is_some(),
                match control_blocked {
                    Some(key) => control.opacity(0.5).tooltip(tr(key)),
                    None => control,
                },
            ));
        }
        if let Some(key) = hosts::read(cx).and_then(|c| c.action_error)
            && !matches!(
                key,
                "hosts.settings.visibilityFailed" | "hosts.settings.revokeFailed"
            )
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
            list = list.child(rule(t)).child(permission_row(
                t,
                "log-in",
                "hosts.settings.startAtLogin",
                pending,
                Switch::new("start-at-login", tr("hosts.settings.startAtLogin"))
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
            ));
        }
        list
    }
    fn folder_row(
        &self,
        t: Theme,
        row: hosts::SharedRow,
        home: bool,
        pending: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ty = theme::ty();
        let (folder, name) = (row.id.clone(), row.name.clone());
        let permissions = hosts::permission_labels([row.access]);
        let selector = format!("shared-folder-{}", row.id);
        let folder_row = v_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .when_some(row.path, |d, root| {
                d.tooltip(crate::ui::components::tooltip(root.display().to_string()))
            })
            .w_full()
            .min_w_0()
            .px(px(10.))
            .py(px(8.))
            .gap(px(3.))
            .rounded(px(8.))
            .bg(theme::fade(t.text, if t.dark { 0.06 } else { 0.035 }))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(10.))
                    .child(FolderIcon::blue().size_px(20.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(ty.ui.body))
                            .text_color(t.text)
                            .child(row.name),
                    )
                    .child(grant_summary(t, permissions))
                    .when(row.manageable, |d| {
                        d.child(Icon::new("chevron-right").with_size(px(14.)).color(t.muted))
                    }),
            )
            .when(home, |d| {
                d.child(
                    div()
                        .pl(px(30.))
                        .pr(px(12.))
                        .text_size(px(ty.ui.meta))
                        .line_height(px(ty.ui.meta * 1.4))
                        .text_color(t.muted)
                        .child(tr("hosts.paths.homeAccess")),
                )
            })
            .when(row.manageable && !pending, |d| {
                d.cursor(theme::clickable_cursor())
                    .hover(|d| d.bg(t.hover))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(SettingsEvent::FolderSharing {
                            folder: folder.clone(),
                            name: name.clone(),
                        })
                    }))
            });
        div()
            .w_full()
            .min_w_0()
            .px(px(12.))
            .py(px(2.))
            .child(folder_row)
            .into_any_element()
    }
    pub(super) fn device_security(&self, t: Theme, cx: &mut Context<Self>) -> Option<Div> {
        if !crate::features::flags::host_devices_available(cx)
            || crate::features::cloud::account::broker_and_binding(cx).is_none()
        {
            return None;
        }
        let panel = if hosts::read(cx).is_some_and(|c| c.reauth) {
            access_panel(t).child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .child(SettingsNote::new(tr("hosts.settings.sessionEnded")))
                    .child(
                        Button::new("account-verify-access")
                            .debug_selector(|| "account-verify-access".into())
                            .label(tr("hosts.settings.verify"))
                            .on_click(
                                cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::RequestSignIn)),
                            ),
                    ),
            )
        } else {
            self.other_computer_list(t, ComputerList::Security, cx)
                .child(SettingsNote::new(tr("hosts.settings.securityHint")))
        };
        Some(access_group(t, "hosts.settings.securityDevices", panel))
    }

    fn other_computer_list(&self, t: Theme, mode: ComputerList, cx: &mut Context<Self>) -> Div {
        let catalog = hosts::read(cx);
        let failed = catalog.is_some_and(|c| c.error());
        let pending = catalog.is_some_and(|c| c.pending);
        let mut list = access_panel(t);
        let failure = match mode {
            ComputerList::Security => "hosts.settings.revokeFailed",
            ComputerList::Sidebar => "hosts.settings.visibilityFailed",
        };
        if catalog.and_then(|c| c.action_error) == Some(failure) {
            list = list.child(SettingsNote::new(tr(failure)).danger());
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
        let Some(catalog) = hosts::current(cx) else {
            return if failed {
                list
            } else {
                list.child(MutedRow::new(tr("common.status.loading")))
            };
        };
        let now = chrono::Utc::now().timestamp();
        let mut others = catalog.others().peekable();
        if others.peek().is_none() && !failed {
            return list.child(MutedRow::new(tr("hosts.settings.noOthers")));
        }
        for (index, d) in others.enumerate() {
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
                Some(catalog.machine_detail(d, online))
            } else {
                let seen = hosts::presence(false, d.last_seen_at.as_deref(), now);
                (!failed && !d.paused() && seen != tr("hosts.catalog.offline")).then_some(seen)
            };
            let name = catalog.device_label(d);
            let identity = peer_identity(&d.platform, &name);
            let mut row = computer_row(t, &d.id, identity, name.clone(), presence, online, detail);
            if online {
                let grants =
                    hosts::permission_labels(d.shared_paths().map(|folder| folder.access()));
                if !grants.is_empty() {
                    row = row.child(grant_summary(t, grants));
                }
            }
            let id = d.id.clone();
            match mode {
                ComputerList::Sidebar => {
                    let hidden = catalog.sidebar_hidden(&id);
                    row = row.child(
                        Button::new(SharedString::from(format!("computer-visibility-{id}")))
                            .variant(ButtonVariant::Ghost)
                            .label(tr(if hidden {
                                "hosts.settings.show"
                            } else {
                                "hosts.settings.hide"
                            }))
                            .tooltip(tr("hosts.settings.hideHint"))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                hosts::global(cx)
                                    .update(cx, |c, cx| c.set_sidebar_hidden(&id, !hidden, cx));
                            })),
                    );
                }
                ComputerList::Security if catalog.can_revoke(&id, cx) => {
                    row = row.child(
                        Button::new(SharedString::from(format!("revoke-access-{id}")))
                            .label(tr("hosts.settings.revoke"))
                            .disabled(pending)
                            .on_click(cx.listener(move |s, _, window, cx| {
                                s.confirm_revoke(id.clone(), &name, window, cx);
                            })),
                    );
                }
                ComputerList::Security => {}
            }
            if index > 0 {
                list = list.child(rule(t));
            }
            list = list.child(row);
        }
        list
    }
    fn confirm_revoke(
        &mut self,
        device: String,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(scope) = hosts::read(cx).and_then(|c| c.revocation_scope(&device, cx)) else {
            return;
        };
        let title = tf(
            "hosts.settings.revokeTitle",
            &[("host", bidi_isolate(name).into())],
        );
        let answer = window.prompt(
            PromptLevel::Warning,
            &title,
            Some(tr("hosts.settings.revokeHint")),
            &[tr("native.host.cancel"), tr("hosts.settings.revoke")],
            cx,
        );
        cx.spawn(async move |_, cx| {
            if answer.await == Ok(1) {
                cx.update(|cx| {
                    hosts::global(cx).update(cx, |c, cx| {
                        if c.revocation_scope(&device, cx).as_ref() == Some(&scope) {
                            c.revoke_access(device, cx);
                        }
                    })
                });
            }
        })
        .detach();
        cx.notify();
    }
}

fn access_group(t: Theme, key: &'static str, panel: Div) -> Div {
    v_flex()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .px(px(10.))
        .pb(px(6.))
        .gap(px(9.))
        .child(
            div()
                .text_size(px(theme::ty().ui.body))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text)
                .child(tr(key)),
        )
        .child(panel)
}

fn access_panel(t: Theme) -> Div {
    v_flex()
        .w_full()
        .min_w_0()
        .rounded(px(12.))
        .border_1()
        .border_color(t.border)
        .bg(t.panel_raised)
}

fn rule(t: Theme) -> Div {
    div().mx(px(18.)).h(px(1.)).flex_shrink_0().bg(t.divider)
}

fn access_note(key: &'static str) -> Div {
    div()
        .px(px(8.))
        .pb(px(8.))
        .child(SettingsNote::new(tr(key)))
}

fn permission_row(
    t: Theme,
    icon: &'static str,
    key: &'static str,
    disabled: bool,
    toggle: Switch,
) -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .min_h(px(46.))
        .px(px(18.))
        .py(px(8.))
        .gap(px(12.))
        .child(
            Icon::new(icon)
                .with_size(px(17.))
                .color(if disabled { t.subtle } else { t.muted }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(theme::ty().ui.body))
                .text_color(if disabled { t.muted } else { t.text })
                .child(tr(key)),
        )
        .child(toggle)
}

fn grant_summary(t: Theme, permissions: String) -> Div {
    div()
        .min_w_0()
        .max_w(relative(0.48))
        .text_size(px(theme::ty().ui.meta))
        .text_color(t.muted)
        .text_right()
        .child(permissions)
}

/// One identity row per machine. Status is explicit even without colour.
fn computer_row(
    t: Theme,
    id: &str,
    identity: ComputerIdentity,
    name: String,
    presence: &str,
    online: bool,
    detail: Option<String>,
) -> Stateful<Div> {
    let ty = theme::ty().ui;
    let selector = format!("computer-{id}");
    let ink = if online { t.success } else { t.muted };
    let status = h_flex()
        .gap(px(5.))
        .flex_shrink_0()
        .px(px(8.))
        .py(px(2.))
        .rounded_full()
        .bg(theme::fade(ink, if t.dark { 0.16 } else { 0.085 }))
        .child(div().size(px(6.)).rounded_full().bg(ink))
        .child(
            div()
                .text_size(px(ty.meta - 1.))
                .line_height(px(ty.meta + 4.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .child(presence.to_owned()),
        );
    let mark = h_flex()
        .size(px(40.))
        .flex_shrink_0()
        .justify_center()
        .rounded(px(10.))
        .bg(theme::fade(
            theme::computer_mark_body(identity.color, t.dark),
            if t.dark { 0.18 } else { 0.10 },
        ))
        .child(ComputerMark::from_identity(&identity).size(26.).still(true));
    let label = v_flex()
        .flex_1()
        .min_w_0()
        .gap(px(3.))
        .child(
            h_flex()
                .gap(px(10.))
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(ty.body + 1.))
                        .text_color(t.text)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .child(status),
        )
        .when_some(detail, |row, label| {
            row.child(
                div()
                    .text_size(px(ty.meta))
                    .text_color(t.muted)
                    .child(label),
            )
        });
    h_flex()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector.clone())
        .w_full()
        .min_w_0()
        .gap(px(12.))
        .px(px(18.))
        .py(px(14.))
        .child(mark)
        .child(label)
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/settings/component/po_app/settings/main/other_computers_settings_view.rs"]
mod component_tests;
