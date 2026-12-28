//! The picker lists the local computer, all peers (even hidden ones), and
//! only the active workspace's visible cloud computers. Selecting is passive.
use super::*;
use crate::features::settings::ComputerAction;
use po_client::{
    application::computers::{Availability, Operation},
    cloud_access::catalog::CloudEntry,
};
use std::collections::HashMap;

impl SettingsWorkspaceSurface {
    pub(super) fn computer_shelf(
        &self,
        state: &LocalAccess,
        entries: &[CloudEntry],
        identities: &HashMap<String, ComputerIdentity>,
        t: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let mut shelf = div()
            .debug_selector(|| "computers-shelf".into())
            .grid()
            .grid_cols(4)
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .gap(px(4.))
            .p(px(4.))
            .rounded(px(13.))
            .border_1()
            .border_color(t.divider)
            .bg(theme::fade(t.text, if t.dark { 0.04 } else { 0.045 }));
        let on = state
            .sharing
            .as_ref()
            .is_some_and(|s| s.state == "online" && !s.paused);
        shelf = shelf.child(
            self.device_tile(
                Tile {
                    id: "this-computer".into(),
                    name: state.name.clone(),
                    identity: identities
                        .get("local")
                        .cloned()
                        .unwrap_or_else(ComputerIdentity::local_default),
                    status: computers::this_machine_label(),
                    online: on,
                    page: AccessPage::Overview,
                },
                t,
                cx,
            ),
        );
        if let Some(directory) = computers::current(cx).filter(|_| state.available()) {
            for d in directory.others() {
                let name = directory.device_label(d);
                let online = !directory.error() && !d.paused() && directory.reachable(d, cx);
                let status = if directory.error() {
                    "hosts.agent.state.unknown"
                } else if d.paused() {
                    "hosts.sharing.paused"
                } else if online {
                    "hosts.catalog.online"
                } else {
                    "hosts.catalog.offline"
                };
                shelf = shelf.child(self.device_tile(
                    Tile {
                        id: d.id.clone(),
                        identity: peer_identity(&d.platform, &name),
                        name,
                        status: tr(status),
                        online,
                        page: AccessPage::Peer(d.id.clone()),
                    },
                    t,
                    cx,
                ));
            }
        }
        for entry in entries {
            let Some(identity) = identities.get(&entry.id) else {
                continue;
            };
            let (status, online) = self.cloud_status(&entry.id, cx);
            shelf = shelf.child(self.device_tile(
                Tile {
                    id: format!("cloud-{}", entry.id),
                    identity: identity.clone(),
                    name: entry.name.clone(),
                    status,
                    online,
                    page: AccessPage::Cloud(entry.id.clone()),
                },
                t,
                cx,
            ));
        }
        shelf.child(self.add_computer_tile(t, cx))
    }

    fn device_tile(&self, tile: Tile, t: Theme, cx: &Context<Self>) -> impl IntoElement {
        let Tile {
            id,
            name,
            identity,
            status,
            online,
            page,
        } = tile;
        let active = self.access_page == page
            || (page == AccessPage::Overview && self.access_page == AccessPage::Folders);
        let id = format!("computer-{id}");
        let label = format!("{name} · {status}");
        gpui_kit::base::Button::new(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .accessibility_label(label.clone())
            .tooltip(tooltip(label))
            .flex()
            .flex_col()
            .min_w_0()
            .h(px(116.))
            .pt(px(4.))
            .px(px(8.))
            .items_center()
            .justify_center()
            .rounded(px(9.))
            .cursor(theme::clickable_cursor())
            .when(active, |d| {
                d.bg(if t.dark { t.selected } else { t.panel_raised })
                    .when(!t.dark, |d| {
                        d.border_1().border_color(t.divider).shadow_sm()
                    })
            })
            .when(!active, |d| d.hover(move |s| s.bg(t.hover)))
            .child(
                div()
                    .mb(px(9.))
                    .size(px(36.))
                    .child(ComputerMark::from_identity(&identity).size(36.).still(true)),
            )
            .child(
                div()
                    .max_w_full()
                    .min_w_0()
                    .truncate()
                    .text_color(t.text)
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(px(20.))
                    .child(name),
            )
            .child(
                h_flex()
                    .gap(px(6.))
                    .max_w_full()
                    .h(px(18.))
                    .min_w_0()
                    .when(online, |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .size(px(6.))
                                .rounded_full()
                                .bg(t.success),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(theme::ty().ui.meta))
                            .line_height(px(18.))
                            .text_color(t.muted)
                            .child(status),
                    ),
            )
            .on_click(cx.listener(move |s, _, _, cx| s.show_access_page(page.clone(), cx)))
    }

    fn add_computer_tile(&self, t: Theme, cx: &Context<Self>) -> PopoverMenu {
        let label = tr("settings.computers.add");
        let trigger = gpui_kit::base::Button::new("computers-add")
            .debug_selector(|| "computers-add".into())
            .accessibility_label(label)
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .h(px(116.))
            .rounded(px(9.))
            .pt(px(4.))
            .px(px(8.))
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor())
            .hover(move |d| d.bg(t.hover))
            .child(
                div()
                    .mt(px(8.))
                    .mb(px(17.))
                    .size(px(20.))
                    .child(Icon::new("plus").with_size(px(20.)).color(t.muted)),
            )
            .child(
                div()
                    .max_w_full()
                    .truncate()
                    .mb(px(18.))
                    .text_size(px(theme::ty().ui.meta))
                    .text_color(t.muted)
                    .child(label),
            );
        let personal = flags::account_available(cx) && po_client::server_access::AVAILABLE;
        let hosted = flags::cloud_setup_visible(cx);
        let entity = cx.weak_entity();
        PopoverMenu::new("computers-add-options")
            .w_full()
            .anchor(Anchor::TopRight)
            .trigger(trigger)
            .menu(move |mut menu, _, _| {
                let action = |key, icon: &'static str, action: ComputerAction| {
                    let host = entity.clone();
                    MenuItem::new(tr(key)).icon(icon).on_click(move |_, cx| {
                        let _ = host
                            .update(cx, |_, cx| cx.emit(SettingsEvent::Computer(action.clone())));
                    })
                };
                if personal {
                    menu = menu.item(action(
                        "settings.computers.other",
                        "laptop",
                        ComputerAction::AddPersonal,
                    ));
                }
                if hosted {
                    menu = menu.item(action(
                        "puppytwo.place.newCloudMachine",
                        "plus",
                        ComputerAction::AddCloud,
                    ));
                }
                if personal || hosted {
                    menu = menu.separator();
                }
                menu.radius(10.).item(
                    MenuItem::new(tr("hosts.settings.how"))
                        .selector("access-help")
                        .icon("circle-help")
                        .on_click(move |_, cx| {
                            let _ = entity
                                .update(cx, |s, cx| s.open_access_dialog(Action::Examples, cx));
                        }),
                )
            })
    }

    pub(super) fn peer_panel(&self, id: &str, t: Theme, cx: &Context<Self>) -> Div {
        let Some(directory) = computers::current(cx) else {
            return panel();
        };
        let Some(device) = directory.others().find(|d| d.id == id) else {
            return panel();
        };
        let name = directory.device_label(device);
        let host = bidi_isolate(&name);
        let title = tf(
            "settings.computers.fromHere",
            &[
                ("host", host.clone().into()),
                ("local", computers::this_machine_label().into()),
            ],
        );
        let detail = tf("settings.computers.changeOn", &[("host", host.into())]);
        let online = !directory.error() && directory.reachable(device, cx) && !device.paused();
        let folders = if online {
            folder_names(device.shared_paths().map(|p| device.path_label(p)))
        } else {
            tr("hosts.agent.state.unknown").to_owned()
        };
        let commands = match device.availability(Operation::ExecuteOnComputer) {
            Availability::Ready if online => "settings.computers.anyCommand",
            Availability::NotGranted | Availability::Disabled if online => "hosts.settings.off",
            _ => "hosts.agent.state.unknown",
        };
        // GET /hosts does not disclose a screen grant. Never imply control
        // from online status, or probe another machine to populate Settings.
        let screen = if self.personal_upgrade(cx) {
            self.upgrade_link(t, cx).into_any_element()
        } else {
            fixed(
                t,
                tr(
                    if device.availability(Operation::View) == Availability::Disabled {
                        "hosts.settings.off"
                    } else {
                        "hosts.agent.state.unknown"
                    },
                ),
            )
            .into_any_element()
        };
        let mut details = panel()
            .child(heading(t, title, detail))
            .child(line(t, Some("folder"), "settings.computers.files").child(fixed(t, folders)))
            .child(line(t, Some("monitor"), "settings.computers.screen").child(screen))
            .child(
                line(t, Some("terminal"), "settings.computers.commands")
                    .child(fixed(t, tr(commands))),
            );
        if !online && !directory.error() && !device.paused() {
            let last = computers::presence(
                false,
                device.last_seen_at.as_deref(),
                chrono::Utc::now().timestamp(),
            );
            if last != tr("hosts.catalog.offline") {
                details = details.child(access_description(t, last));
            }
        }
        let mut actions = panel().pt(px(10.));
        let key = id.to_owned();
        let visible = !directory.sidebar_hidden(id);
        if device.managed_by.is_none() {
            actions = actions.child(
                line(t, None, "settings.computers.sidebar").child(
                    Switch::new(
                        SharedString::from(format!("computer-visibility-{id}")),
                        tr("settings.computers.sidebar"),
                    )
                    .checked(visible)
                    .tooltip(tr("hosts.settings.hideHint"))
                    .on_change(move |shown, _, cx| {
                        computers::global(cx)
                            .update(cx, |c, cx| c.set_sidebar_hidden(&key, !shown, cx));
                    }),
                ),
            );
        }
        if directory.can_revoke(id, cx) {
            let target = id.to_owned();
            actions = actions.child(
                line(t, None, "settings.computers.removeFromList").child(
                    Button::new(SharedString::from(format!("revoke-access-{id}")))
                        .debug_selector(|| "computers-remove-peer".into())
                        .variant(ButtonVariant::OutlineDanger)
                        .label(tr("settings.computers.remove"))
                        .disabled(directory.pending)
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.confirm_revoke(target.clone(), &name, window, cx)
                        })),
                ),
            );
        }
        v_flex()
            .w_full()
            .child(details)
            .child(rule(t))
            .child(actions)
    }
}

struct Tile {
    id: String,
    name: String,
    identity: ComputerIdentity,
    status: &'static str,
    online: bool,
    page: AccessPage,
}
