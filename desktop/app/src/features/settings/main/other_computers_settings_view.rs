//! A single computer selection drives the shelf and its detail panel. Only
//! the local server may grant personal access. Peer settings are read-only.
use super::super::settings_workspace_surface::{SettingsEvent, SettingsWorkspaceSurface};
use super::Page;
use crate::{
    features::{
        cloud,
        computers::{self, LocalServerConnection},
        flags,
    },
    localization::{bidi_isolate, t as tr, tf},
    theme::{self, Theme},
    ui::components::{
        Button, ButtonVariant, ComputerIdentity, ComputerMark, FolderIcon, Icon, MenuItem,
        MenuVariant, MutedRow, PopoverMenu, SettingRow, SettingsNote, Switch, peer_identity,
        tooltip,
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Disableable as _, h_flex, v_flex},
    component::Sizable as _,
};
use po_client::application::computers::presence::ConnectionProgress;

mod access_dialog;
mod app_access;
mod hosted;
mod local;
mod security;
mod shelf;
pub(in crate::features::settings) use access_dialog::AccessDialog;
use access_dialog::Action;
pub(in crate::features::settings) use hosted::CloudDetails;

#[derive(Default, Clone, PartialEq, Eq)]
pub(in crate::features::settings) enum AccessPage {
    #[default]
    Overview,
    Folders,
    Peer(String),
    Cloud(String),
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
        let cloud = cloud::global_catalog(cx);
        if self.page == Page::OtherComputers && flags::cloud_enabled(&self.preferences, cx) {
            cloud.update(cx, |c, cx| c.ensure(true, false, cx));
        }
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
            cx.observe(&cloud, |s, _, cx| {
                s.follow_shelf_catalog(cx);
                cx.notify();
            }),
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
        let catalog = cloud::global_catalog(cx);
        let peers = computers::current(cx).filter(|_| state.available());
        let entries = if flags::cloud_enabled(&self.preferences, cx) {
            catalog.read(cx).visible_projects(cx)
        } else {
            vec![]
        };
        let identities = self.computer_identities(&entries, cx);
        // A removed device or a workspace change cannot leave stale actions behind.
        let selected = match &self.access_page {
            AccessPage::Overview => true,
            AccessPage::Folders => state.available() && state.enabled(self, cx),
            AccessPage::Peer(id) => peers.is_some_and(|c| c.others().any(|d| &d.id == id)),
            AccessPage::Cloud(id) => entries.iter().any(|e| &e.id == id),
        };
        if !selected {
            self.clear_cloud_details(cx);
            self.access_page = AccessPage::Overview;
        }
        let mut content = v_flex()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .px(px(10.))
            .text_size(px(theme::ty().ui.body))
            .line_height(px(20.))
            .child(
                div()
                    .debug_selector(|| "computers-title".into())
                    .text_size(px(theme::ty().ui.page_title))
                    .line_height(px(30.))
                    .font_weight(FontWeight::MEDIUM)
                    .mb(px(20.))
                    .child(tr("settings.nav.computers")),
            )
            .child(self.computer_shelf(&state, &entries, &identities, t, cx));
        let panel = match &self.access_page {
            AccessPage::Peer(id) => self.peer_panel(id, t, cx),
            AccessPage::Cloud(id) => {
                self.hosted_panel(id, &entries, &identities, catalog.read(cx), t, cx)
            }
            AccessPage::Overview | AccessPage::Folders => self.local_panel(&state, t, cx),
        };
        content = content.child(panel);
        if state.available()
            && state.enabled(self, cx)
            && matches!(self.access_page, AccessPage::Overview | AccessPage::Peer(_))
            && computers::current(cx)
                .and_then(|d| d.this_device())
                .is_some()
        {
            let link = computers::local_server(cx);
            cx.defer(move |cx| link.update(cx, |l, cx| l.refresh_access(cx)));
            content = content.child(self.app_access_panel(t, cx));
        }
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
        if let Some(key) = computers::read(cx).and_then(|c| c.action_error) {
            content = content.child(SettingsNote::new(tr(key)).danger());
        }
        if state.available() && computers::read(cx).is_some_and(|c| c.error()) {
            content = content.child(retry_row(
                "computers-retry",
                "hosts.catalog.unavailable",
                cx,
                |_, _, _, cx| computers::refresh_computers(true, cx),
            ));
        }
        if flags::cloud_enabled(&self.preferences, cx) && catalog.read(cx).refresh_failed {
            content = content.child(retry_row(
                "cloud-catalog-retry",
                "cloud.catalog.loadFailed",
                cx,
                |_, _, _, cx| {
                    cloud::global_catalog(cx).update(cx, |c, cx| c.ensure(true, true, cx))
                },
            ));
        }
        content.into_any_element()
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

fn rule(t: Theme) -> Div {
    div().h(px(1.)).flex_shrink_0().bg(t.divider)
}

fn access_description(t: Theme, text: impl IntoElement) -> Div {
    div()
        .min_w_0()
        .text_size(px(theme::ty().ui.meta))
        .line_height(relative(1.45))
        .text_color(t.muted)
        .child(text)
}

fn retry_row(
    id: &'static str,
    key: &'static str,
    cx: &Context<SettingsWorkspaceSurface>,
    retry: impl Fn(
        &mut SettingsWorkspaceSurface,
        &ClickEvent,
        &mut Window,
        &mut Context<SettingsWorkspaceSurface>,
    ) + 'static,
) -> Div {
    h_flex()
        .w_full()
        .gap(px(12.))
        .justify_between()
        .child(SettingsNote::new(tr(key)).danger())
        .child(
            Button::new(id)
                .debug_selector(move || id.to_owned())
                .label(tr("common.action.retry"))
                .on_click(cx.listener(retry)),
        )
}

fn panel() -> Div {
    v_flex()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .pt(px(16.))
        .pb(px(10.))
}

fn heading(t: Theme, title: impl Into<SharedString>, detail: impl Into<SharedString>) -> Div {
    h_flex().w_full().gap(px(16.)).pt(px(4.)).pb(px(8.)).child(
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(1.))
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text)
                    .child(title.into()),
            )
            .child(
                div()
                    .text_size(px(theme::ty().ui.meta))
                    .line_height(px(18.))
                    .text_color(t.muted)
                    .child(detail.into()),
            ),
    )
}

fn line(t: Theme, icon: Option<&'static str>, key: &'static str) -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .min_h(px(44.))
        .gap(px(11.))
        .flex_shrink_0()
        .children(icon.map(|name| Icon::new(name).with_size(px(17.)).color(t.muted)))
        .child(div().flex_1().min_w_0().text_color(t.muted).child(tr(key)))
}

fn fixed(t: Theme, value: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .max_w(relative(0.6))
        .text_right()
        .text_color(t.muted)
        .child(value.into())
}

fn value_menu(
    id: impl Into<SharedString>,
    label: &'static str,
    value: impl Into<SharedString>,
    items: Vec<MenuItem>,
    t: Theme,
) -> impl IntoElement {
    let id = id.into();
    let value = value.into();
    let menu_id = SharedString::from(format!("{id}-choices"));
    let trigger = gpui_kit::base::Button::new(id.clone())
        .accessibility_label(format!("{label} · {value}"))
        .debug_selector(move || id.to_string())
        .flex()
        .items_center()
        .h(px(28.))
        .pl(px(9.))
        .pr(px(7.))
        .gap(px(6.))
        .rounded(px(6.))
        .text_color(t.text)
        .cursor(theme::clickable_cursor())
        .hover(move |d| d.bg(t.hover))
        .child(div().min_w_0().truncate().child(value))
        .child(Icon::new("chevron-down").with_size(px(13.)).color(t.muted));
    div().mr(px(-7.)).min_w_0().max_w(relative(0.65)).child(
        PopoverMenu::new(menu_id)
            .trigger(trigger)
            .anchor(Anchor::TopRight)
            .offset(px(4.))
            .menu(move |menu, _, _| {
                menu.variant(MenuVariant::SidebarAction)
                    .min_w(px(188.))
                    .radius(10.)
                    .items(items)
            }),
    )
}

fn choice(id: impl Into<SharedString>, label: &'static str, selected: bool) -> MenuItem {
    let id = id.into();
    let item = MenuItem::new(tr(label))
        .selector(id.to_string())
        .id(id)
        .selected(selected);
    if selected {
        item.trailing(Icon::new("check").with_size(px(14.)))
    } else {
        item
    }
}

fn screen_label(mode: &str) -> &'static str {
    match mode {
        "view" => "hosts.settings.view",
        "control" => "settings.computers.control",
        "off" => "hosts.settings.off",
        _ => "hosts.agent.state.unknown",
    }
}

fn folder_names(names: impl Iterator<Item = String>) -> String {
    let names: Vec<_> = names.collect();
    match names.as_slice() {
        [] => tr("hosts.paths.none").to_owned(),
        [one] => one.clone(),
        [first, second] => tf(
            "settings.computers.twoFolders",
            &[
                ("first", bidi_isolate(first).into()),
                ("second", bidi_isolate(second).into()),
            ],
        ),
        _ => tf(
            "hosts.paths.many",
            &[("count", names.len().to_string().into())],
        ),
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/settings/component/po_app/settings/main/other_computers_settings_view.rs"]
mod component_tests;

#[cfg(test)]
#[path = "../../../../../../tests/regression/settings/integration/po_app/settings/main/other_computers_settings_view.rs"]
mod integration_tests;
