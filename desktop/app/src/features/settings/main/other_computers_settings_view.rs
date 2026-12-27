//! This computer owns permission changes. The other computers only report
//! status and grants through the account catalog and the live status feed.
use super::super::settings_workspace_surface::{SettingsEvent, SettingsWorkspaceSurface};
use super::Page;
use crate::{
    features::computers::{self, LocalServerConnection},
    localization::{bidi_isolate, t as tr, tf},
    theme::{self, Theme},
    ui::components::{
        Button, ButtonVariant, ComputerIdentity, ComputerMark, FolderIcon, Icon, MutedRow, Segment,
        SegmentLayout, SegmentedControl, SettingsNote, SettingsSection, Switch, peer_identity,
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Disableable as _, h_flex, v_flex},
    component::Sizable as _,
};

use po_client::application::computers::presence::ConnectionProgress;
mod access_dialog;
pub(in crate::features::settings) use access_dialog::AccessDialog;
use access_dialog::{Action, mention_text};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(in crate::features::settings) enum AccessPage {
    #[default]
    Overview,
    Folders,
    More,
}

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
    Unavailable,
    Ready,
}

impl SettingsWorkspaceSurface {
    /// Refresh the same discovery state as Home and the workbench.
    pub(in crate::features::settings) fn read_computers(&mut self, cx: &mut Context<Self>) {
        let catalog = computers::global(cx);
        let link = computers::local_server(cx);
        link.update(cx, |l, cx| {
            l.sync_account(cx);
            l.ensure(false, cx);
            l.refresh(cx);
        });
        computers::discover(&self.preferences, true, cx);
        let feed = computers::server_status_feed(cx);
        self.computers = vec![
            cx.observe(&feed, |_, _, cx| cx.notify()),
            cx.observe(&catalog, |_, _, cx| cx.notify()),
            cx.observe(&link, |_, _, cx| {
                computers::refresh_computers(false, cx);
                cx.notify();
            }),
        ];
    }
    pub(super) fn other_computers(&mut self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let state = LocalAccess::read(cx);
        if !state.available() {
            self.access_page = AccessPage::Overview;
        }
        let mut section = self.access_header(cx);
        let mut content = match self.access_page {
            AccessPage::Overview => self.access_overview(t, &state, cx),
            AccessPage::Folders => self.shared_folders(t, &state, cx),
            AccessPage::More => self.login_setting(t, &state, cx),
        };
        if state.sharing.as_ref().is_some_and(|s| s.screen_viewing) {
            content = content.child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .gap(px(8.))
                    .child(access_description(t, tr("hosts.screen.viewing")))
                    .child(
                        Button::new("access-stop-screen")
                            .debug_selector(|| "access-stop-screen".into())
                            .label(tr("hosts.screen.stop"))
                            .on_click(cx.listener(|_, _, _, cx| {
                                computers::local_server(cx)
                                    .update(cx, |l, cx| l.set_screen_access("off", cx));
                            })),
                    ),
            );
        }
        if let Some(key) = computers::read(cx).and_then(|c| c.action_error)
            && !matches!(
                key,
                "hosts.settings.visibilityFailed" | "hosts.settings.revokeFailed"
            )
        {
            content = content.child(SettingsNote::new(tr(key)).danger());
        }
        section = section.child(content);
        if self.access_page == AccessPage::More {
            let remote = self.other_computer_list(t, ComputerList::Sidebar, cx);
            section = section
                .child(access_group(t, "hosts.settings.others", remote))
                .child(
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
                );
        }
        section.into_any_element()
    }

    fn access_header(&self, cx: &Context<Self>) -> SettingsSection {
        let page = self.access_page;
        match page {
            AccessPage::Overview => SettingsSection::new(tr(Page::OtherComputers.title())).action(
                Button::new("access-help")
                    .debug_selector(|| "access-help".into())
                    .variant(ButtonVariant::Ghost)
                    .icon(Icon::new("circle-help").with_size(px(15.)))
                    .label(tr("hosts.settings.how"))
                    .on_click(
                        cx.listener(|s, _, _, cx| s.open_access_dialog(Action::Examples, cx)),
                    ),
            ),
            AccessPage::Folders | AccessPage::More => {
                SettingsSection::new(tr(if page == AccessPage::Folders {
                    "hosts.settings.folders"
                } else {
                    "hosts.settings.more"
                }))
                .action(
                    access_link("access-back", "ade.files.back", AccessPage::Overview, cx)
                        .icon(Icon::new("arrow-left").with_size(px(15.))),
                )
            }
        }
    }

    fn local_device(&self, t: Theme, state: &LocalAccess, cx: &Context<Self>) -> Div {
        let status = state.sharing.as_ref();
        let online = status.is_some_and(|s| s.state == "online" && !s.paused);
        let paused = status.is_some_and(|s| s.paused);
        // Connection status already shows the spinner text while the Server starts.
        // Keep the same explanatory line and card height through sign-in.
        let detail = match (state.access, status, state.progress) {
            (Access::Checking, None, _) => "hosts.settings.verified",
            (_, _, Some(ConnectionProgress::RetryPending)) => "hosts.settings.reconnectFailure",
            _ => state.reason.unwrap_or("hosts.settings.verified"),
        };
        let mut device = computer_row(
            t,
            "this-computer",
            ComputerIdentity::local_default(),
            state.name.clone(),
            match state.progress {
                Some(ConnectionProgress::Connecting) => tr("hosts.sharing.connecting"),
                Some(ConnectionProgress::RetryPending) => tr("hosts.catalog.offline"),
                None if status.is_some_and(|s| s.state == "outdated") => {
                    tr("hosts.catalog.offline")
                }
                None => computers::connection_status(status),
            },
            online,
            Some(tr(detail).to_owned()),
        );
        if matches!(state.access, Access::SignedOut | Access::Revoked) {
            device = device.child(
                Button::new("computer-access-account")
                    .debug_selector(|| "computer-access-account".into())
                    .variant(ButtonVariant::OutlinePrimary)
                    .label(tr("settings.sidebar.account"))
                    .disabled(self.cloud.is_none())
                    .on_click(cx.listener(|s, _, _, cx| s.select_page(Page::Account, cx))),
            );
        }
        if state.can_pause {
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
                    .disabled(state.pending)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        computers::local_server(cx).update(cx, |l, cx| l.set_paused(!paused, cx));
                    })),
            );
        }
        if state.progress == Some(ConnectionProgress::RetryPending) {
            device = device.child(
                Button::new("sharing-retry")
                    .debug_selector(|| "sharing-retry".into())
                    .label(tr("common.action.retry"))
                    .disabled(state.pending)
                    .on_click(cx.listener(|_, _, _, cx| {
                        computers::local_server(cx).update(cx, |l, cx| l.retry_connection(cx));
                    })),
            );
        } else if state.reconnect {
            device = device.child(
                Button::new("sharing-reconnect")
                    .debug_selector(|| "sharing-reconnect".into())
                    .label(tr("hosts.settings.reconnect"))
                    .disabled(state.pending)
                    .on_click(cx.listener(|_, _, _, cx| {
                        computers::local_server(cx).update(cx, |l, cx| l.reconnect(cx));
                    })),
            );
        }

        access_panel(t).child(device)
    }

    fn access_overview(&self, t: Theme, state: &LocalAccess, cx: &Context<Self>) -> Div {
        let mut content = access_content().child(self.local_device(t, state, cx));
        let status = state.sharing.as_ref();
        let blocked = state.reason.is_some() || !state.registered;
        if state.access == Access::Revoked {
            content = content.child(access_note("hosts.settings.verifyHint"));
        }
        if state.access == Access::Unavailable {
            let prefs = self.preferences.clone();
            content = content.child(
                Button::new("retry-computer-discovery")
                    .debug_selector(|| "retry-computer-discovery".into())
                    .label(tr("common.action.retry"))
                    .on_click(cx.listener(move |_, _, _, cx| computers::discover(&prefs, true, cx))),
            );
        }
        if state.available() {
            if computers::read_link(cx).is_some_and(|link| !link.supports_automatic_access()) {
                content = content.child(access_note("hosts.settings.separateProfile"));
            }
            if crate::features::flags::personal_computers_available(cx)
                && computers::read_link(cx)
                    .is_some_and(LocalServerConnection::supports_automatic_access)
            {
                let prefs = self.preferences.clone();
                let current = prefs.read(cx);
                let automatic = current.state.automatic_computer_access;
                let pending = !current.loaded || current.error.is_some() || state.pending;
                content = content
                    .child(access_row(
                        t,
                        "laptop",
                        tr("hosts.settings.automaticAccess"),
                        access_description(t, tr("hosts.settings.automaticAccessHint")),
                        Switch::new(
                            "automatic-computer-access",
                            tr("hosts.settings.automaticAccess"),
                        )
                        .checked(automatic)
                        .disabled(pending || (!automatic && state.reason.is_some()))
                        .on_change(move |enabled, _, cx| {
                            prefs.update(cx, |store, cx| {
                                store.change(|p| p.automatic_computer_access = enabled, cx)
                            });
                            computers::discover(&prefs, true, cx);
                        }),
                    ))
                    .child(rule(t));
            }
            let summary = if state.home_pending {
                tr("hosts.paths.homePending").to_owned()
            } else {
                folder_summary(state.rows.as_deref())
            };
            let manage = access_link(
                "access-folders",
                "hosts.settings.manage",
                AccessPage::Folders,
                cx,
            )
            .trailing(Icon::new("chevron-right").with_size(px(14.)).color(t.muted));
            content = content.child(div().h(px(12.))).child(access_row(
                t,
                "folder",
                "hosts.settings.folders",
                summary,
                manage,
            ));
        }
        // A refused login must still allow turning off commands and screen sharing.
        if let Some(enabled) = status.and_then(|s| s.device_exec) {
            content = content
                .child(rule(t))
                .child(commands(t, &state.name, enabled, blocked, cx));
        }
        if let Some(mode) = status.and_then(|s| s.screen_mode.as_deref()) {
            let screen_offered = crate::features::flags::personal_screen_offered(cx);
            let selector = screen_selector(mode, blocked || !screen_offered, cx);
            let description = match mode {
                "control" => "hosts.settings.controlHint",
                "view" => "hosts.settings.viewHint",
                _ if !screen_offered && state.available() => "hosts.settings.screenUnavailable",
                _ if state.reason.is_none() && !state.registered => {
                    "hosts.settings.needsConnection"
                }
                _ => "hosts.settings.offHint",
            };
            content = content.child(rule(t)).child(access_row(
                t,
                "monitor",
                "hosts.settings.screen",
                tr(description),
                selector,
            ));
        }
        if state.available() {
            content = content.child(rule(t)).child(
                h_flex().pt(px(10.)).child(
                    access_link("access-more", "hosts.settings.more", AccessPage::More, cx)
                        .icon(Icon::new("sliders-horizontal").with_size(px(15.)))
                        .trailing(Icon::new("chevron-right").with_size(px(14.)).color(t.muted)),
                ),
            );
        }

        content
    }

    fn shared_folders(&self, t: Theme, state: &LocalAccess, cx: &Context<Self>) -> Div {
        let can_extend = state.reason.is_none();
        let pending = state.pending;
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
        let content = access_content().child(
            h_flex()
                .w_full()
                .gap(px(12.))
                .justify_between()
                .child(access_description(t, tr("hosts.settings.foldersHint")))
                .child(add),
        );
        let mut folders = access_panel(t).py(px(10.));
        if state.home_pending {
            folders = folders.child(access_note("hosts.paths.homePending"));
        } else if state.no_folders {
            folders = folders.child(access_note("hosts.paths.none"));
        }
        for row in state.rows.iter().flatten() {
            let home = state.home.as_ref() == Some(&row.id);
            folders =
                folders.child(self.folder_row(t, row.clone(), home, pending || !can_extend, cx));
        }
        content.gap(px(14.)).child(folders)
    }

    fn login_setting(&self, t: Theme, state: &LocalAccess, cx: &Context<Self>) -> Div {
        let mut content = access_content();
        let pending = state.pending;
        if let Some(autostart) = LocalServerConnection::autostart().filter(|_| {
            state.reason.is_none()
                && state.registered
                && (!state.no_folders
                    || state.sharing.as_ref().is_some_and(|s| {
                        s.device_exec == Some(true)
                            || matches!(s.screen_mode.as_deref(), Some("view" | "control"))
                    }))
        }) {
            let surface = cx.weak_entity();
            let on = autostart.enabled();
            content = content.child(access_row(
                t,
                "log-in",
                "hosts.settings.startAtLogin",
                tr("hosts.settings.loginHint"),
                Switch::new("start-at-login", tr("hosts.settings.startAtLogin"))
                    .checked(on)
                    .disabled(pending)
                    .on_change(move |enabled, _, cx| {
                        if let Some(failure) = computers::start_at_login(&autostart, enabled) {
                            computers::global(cx).update(cx, |c, cx| {
                                c.action_error = Some(failure);
                                cx.notify();
                            });
                        }
                        #[cfg(any(target_os = "macos", windows))]
                        crate::app::background::login_changed(cx);
                        let _ = surface.update(cx, |_, cx| cx.notify());
                    }),
            ));
        }

        content
    }
    fn folder_row(
        &self,
        t: Theme,
        row: computers::SharedRow,
        home: bool,
        pending: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let ty = theme::ty();
        let (folder, name) = (row.id.clone(), row.name.clone());
        let permissions = computers::permission_labels([row.access]);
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
        if !crate::features::flags::personal_computers_available(cx)
            || crate::features::cloud::account::broker_and_binding(cx).is_none()
        {
            return None;
        }
        let panel = if computers::read(cx).is_some_and(|c| c.reauth) {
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
        let catalog = computers::read(cx);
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
                                cx.listener(|_, _, _, cx| computers::refresh_computers(true, cx)),
                            ),
                    ),
            );
        }
        let Some(catalog) = computers::current(cx) else {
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
                let seen = computers::presence(false, d.last_seen_at.as_deref(), now);
                (!failed && !d.paused() && seen != tr("hosts.catalog.offline")).then_some(seen)
            };
            let name = catalog.device_label(d);
            let identity = peer_identity(&d.platform, &name);
            let mut row = computer_row(t, &d.id, identity, name.clone(), presence, online, detail);
            if online {
                let grants =
                    computers::permission_labels(d.shared_paths().map(|folder| folder.access()));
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
                                computers::global(cx)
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
        let Some(scope) = computers::read(cx).and_then(|c| c.revocation_scope(&device, cx)) else {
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
                    computers::global(cx).update(cx, |c, cx| {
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

/// One snapshot per draw. A live local share can outlast the cloud login:
/// keep the local stop controls but never show the previous account's paths.
struct LocalAccess {
    access: Access,
    sharing: Option<computers::LocalServerStatus>,
    name: String,
    registered: bool,
    can_pause: bool,
    pending: bool,
    reconnect: bool,
    progress: Option<ConnectionProgress>,
    reason: Option<&'static str>,
    rows: Option<Vec<computers::SharedRow>>,
    home: Option<String>,
    home_pending: bool,
    no_folders: bool,
}

impl LocalAccess {
    fn available(&self) -> bool {
        self.access == Access::Ready
    }

    fn read(cx: &App) -> Self {
        use crate::features::cloud::account::{self, Status};
        let status = account::status(cx).unwrap_or(Status::SignedOut);
        let access = if matches!(
            status,
            Status::Restoring | Status::SigningIn | Status::SigningOut
        ) {
            Access::Checking
        } else if computers::read(cx).is_some_and(|c| c.reauth) {
            Access::Revoked
        } else if account::broker_and_binding(cx).is_none() {
            Access::SignedOut
        } else if account::deployment(cx).pending() {
            Access::Checking
        } else if !crate::features::flags::personal_computers_available(cx) {
            Access::Unavailable
        } else {
            Access::Ready
        };
        let available = access == Access::Ready;
        let catalog = computers::read(cx).filter(|_| available);
        let link = computers::read_link(cx);
        let sharing = link.and_then(LocalServerConnection::sharing);
        let this_device = catalog.and_then(|c| c.this_device());
        let mine = catalog.and_then(|c| c.this_registration());
        let rows = available
            .then(|| computers::shared_rows(sharing.as_ref(), mine))
            .flatten();
        let home_access =
            mine.and_then(|device| device.shared_paths().find(|f| f.is_home && f.agent()));
        let name = local_name(cx);
        let no_folders = computers::no_folders(rows.as_deref(), sharing.as_ref(), this_device);
        let pending = catalog.is_some_and(|c| c.pending);
        let restart = catalog.is_some_and(|c| c.restart_required);
        let reconnect = available && link.is_some_and(LocalServerConnection::needs_reconnect);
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
        let reason = match access {
            Access::Checking => Some("common.status.loading"),
            Access::SignedOut => Some("hosts.settings.signInLocal"),
            Access::Revoked => Some("hosts.settings.accessRevoked"),
            Access::Unavailable if account::deployment(cx).snapshot.is_none() => {
                Some("hosts.settings.discoveryFailed")
            }
            Access::Unavailable => Some("hosts.settings.personalUnavailable"),
            Access::Ready if restart => Some("hosts.settings.restart"),
            Access::Ready if reconnect => Some("hosts.settings.reconnectHint"),
            Access::Ready if outdated => Some("hosts.sharing.outdated"),
            Access::Ready if paused => Some("hosts.settings.resumeHint"),
            _ => None,
        };
        let progress = link
            .filter(|_| can_extend && !paused)
            .and_then(|link| link.progress(status));
        let home_pending = can_extend && !paused && status.is_some_and(|s| s.home_pending);

        Self {
            access,
            sharing,
            name,
            registered: this_device.is_some(),
            can_pause,
            pending,
            reconnect: reconnect && !restart,
            progress,
            reason,
            rows,
            home: home_access.map(|f| f.id.clone()),
            home_pending,
            no_folders,
        }
    }
}

fn local_name(cx: &App) -> String {
    computers::current(cx)
        .filter(|c| !c.reauth)
        .and_then(|c| c.this_registration())
        .map(|d| d.name.clone())
        .or_else(|| computers::read_link(cx).map(|l| l.name.clone()))
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| tr("hosts.settings.thisComputer").to_owned())
}

fn access_content() -> Div {
    v_flex().w_full().min_w_0().flex_shrink_0().px(px(10.))
}

fn commands(
    t: Theme,
    local_name: &str,
    enabled: bool,
    blocked: bool,
    cx: &Context<SettingsWorkspaceSurface>,
) -> Div {
    let surface = cx.weak_entity();
    let toggle = Switch::new("host-device-exec", tr("hosts.settings.commands"))
        .checked(enabled)
        .disabled(!enabled && blocked)
        .on_change(move |on, _, cx| {
            if on {
                let _ = surface.update(cx, |s, cx| s.open_access_dialog(Action::Commands, cx));
            } else {
                computers::local_server(cx).update(cx, |l, cx| l.set_computer_execution(false, cx));
            }
        });
    let description = if enabled {
        tr("hosts.exec.scope").into_any_element()
    } else {
        div()
            .id("access-example")
            .debug_selector(|| "access-example".into())
            .cursor(theme::clickable_cursor())
            .on_click(cx.listener(move |s, _, _, cx| {
                s.open_access_dialog(
                    if blocked {
                        Action::Examples
                    } else {
                        Action::Commands
                    },
                    cx,
                )
            }))
            .child(mention_text(t, "hosts.settings.mention", local_name))
            .into_any_element()
    };
    access_row(
        t,
        "terminal",
        "hosts.settings.commands",
        description,
        toggle,
    )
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
    div().h(px(1.)).flex_shrink_0().bg(t.divider)
}

fn access_note(key: &'static str) -> Div {
    div()
        .px(px(8.))
        .pb(px(8.))
        .child(SettingsNote::new(tr(key)))
}

fn access_link(
    id: &'static str,
    label: &'static str,
    target: AccessPage,
    cx: &Context<SettingsWorkspaceSurface>,
) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .variant(ButtonVariant::Ghost)
        .label(tr(label))
        .on_click(cx.listener(move |s, _, _, cx| s.show_access_page(target, cx)))
}

fn folder_summary(rows: Option<&[computers::SharedRow]>) -> String {
    match rows {
        None => tr("hosts.settings.foldersHint").to_owned(),
        Some([]) => tr("hosts.paths.none").to_owned(),
        Some([row]) => tf(
            if row.access.execution.agent && row.access.write {
                "hosts.settings.agentFolder"
            } else if row.access.write {
                "hosts.settings.editFolder"
            } else {
                "hosts.settings.viewFolder"
            },
            &[("folder", bidi_isolate(&row.name).into())],
        ),
        Some(rows) => tf(
            "hosts.paths.many",
            &[("count", rows.len().to_string().into())],
        ),
    }
}

fn screen_selector(
    mode: &str,
    blocked: bool,
    cx: &Context<SettingsWorkspaceSurface>,
) -> SegmentedControl {
    let options = [
        ("off", "hosts.settings.off"),
        ("view", "hosts.settings.view"),
        ("control", "hosts.settings.control"),
    ];
    SegmentedControl::new("host-screen-mode")
        .layout(SegmentLayout::Hug)
        .segments(options.into_iter().map(|(target, key)| {
            let surface = cx.weak_entity();
            let selected = mode == target;
            Segment::new(tr(key))
                .selector(format!("host-screen-{target}"))
                .selected(selected)
                .disabled(blocked && target != "off")
                .on_select(move |_, cx| {
                    if selected && target != "off" {
                        return;
                    }
                    if target == "control" {
                        let _ =
                            surface.update(cx, |s, cx| s.open_access_dialog(Action::Control, cx));
                    } else {
                        computers::local_server(cx)
                            .update(cx, |l, cx| l.set_screen_access(target, cx));
                    }
                })
        }))
}

fn access_description(t: Theme, text: impl IntoElement) -> Div {
    div()
        .min_w_0()
        .text_size(px(theme::ty().ui.meta))
        .line_height(relative(1.45))
        .text_color(t.muted)
        .child(text)
}

fn access_row(
    t: Theme,
    icon: &'static str,
    title: &'static str,
    detail: impl IntoElement,
    control: impl IntoElement,
) -> Div {
    let ty = theme::ty().ui;
    h_flex()
        .w_full()
        .min_w_0()
        .min_h(px(80.))
        .py(px(16.))
        .px(px(4.))
        .gap(px(14.))
        .flex_wrap()
        .justify_between()
        .child(
            h_flex()
                .flex_1()
                .min_w(px(190.))
                .items_start()
                .gap(px(12.))
                .child(
                    div()
                        .pt(px(1.))
                        .child(Icon::new(icon).with_size(px(18.)).color(t.muted)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(ty.body))
                                .line_height(relative(1.4))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.text)
                                .child(tr(title)),
                        )
                        .child(access_description(t, detail)),
                ),
        )
        .child(control)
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
    let local = id == "this-computer";
    let status = h_flex()
        .gap(px(5.))
        .flex_shrink_0()
        .when(!local, |d| {
            d.px(px(8.))
                .py(px(2.))
                .rounded_full()
                .bg(theme::fade(ink, if t.dark { 0.16 } else { 0.085 }))
        })
        .child(div().size(px(6.)).rounded_full().bg(ink))
        .child(
            div()
                .text_size(px(if local { ty.meta } else { ty.meta - 1. }))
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
                        .text_size(px(if local { ty.body } else { ty.body + 1. }))
                        .text_color(t.text)
                        .font_weight(if local {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .child(name),
                )
                .when(local, |d| {
                    d.child(
                        div()
                            .text_size(px(ty.meta))
                            .text_color(t.muted)
                            .child(computers::this_machine_label()),
                    )
                })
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

#[cfg(test)]
#[path = "../../../../../../tests/regression/settings/integration/po_app/settings/main/other_computers_settings_view.rs"]
mod integration_tests;
