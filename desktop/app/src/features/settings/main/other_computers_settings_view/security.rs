//! Device security in Account and the login preference in General.
use super::*;

impl SettingsWorkspaceSurface {
    pub(in crate::features::settings::main) fn start_at_login(
        &self,
        cx: &Context<Self>,
    ) -> Option<SettingRow> {
        if !flags::personal_computers_available(cx) {
            return None;
        }
        let state = LocalAccess::read(cx);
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
            let label = tr("settings.computers.startAtLogin");
            return Some(
                SettingRow::new(label).control(
                    Switch::new("start-at-login", label)
                        .tooltip(tr("hosts.settings.loginHint"))
                        .checked(on)
                        .disabled(pending)
                        .on_change(move |enabled, _, cx| {
                            if let Some(failure) = computers::start_at_login(&autostart, enabled) {
                                computers::global(cx).update(cx, |c, cx| {
                                    c.action_error = Some(failure);
                                    cx.notify();
                                });
                            }
                            crate::app::background::login_changed(cx);
                            let _ = surface.update(cx, |_, cx| cx.notify());
                        }),
                ),
            );
        }
        None
    }

    pub(in crate::features::settings::main) fn device_security(
        &self,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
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
            self.security_device_list(t, cx)
                .child(SettingsNote::new(tr("hosts.settings.securityHint")))
        };
        Some(access_group(t, "hosts.settings.securityDevices", panel))
    }

    fn security_device_list(&self, t: Theme, cx: &mut Context<Self>) -> Div {
        let catalog = computers::read(cx);
        let failed = catalog.is_some_and(|c| c.error());
        let pending = catalog.is_some_and(|c| c.pending);
        let mut list = access_panel(t);
        let failure = "hosts.settings.revokeFailed";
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
            if catalog.can_revoke(&id, cx) {
                row = row.child(
                    Button::new(SharedString::from(format!("revoke-access-{id}")))
                        .label(tr("hosts.settings.revoke"))
                        .disabled(pending)
                        .on_click(cx.listener(move |s, _, window, cx| {
                            s.confirm_revoke(id.clone(), &name, window, cx);
                        })),
                );
            }
            if index > 0 {
                list = list.child(rule(t));
            }
            list = list.child(row);
        }
        list
    }
    pub(super) fn confirm_revoke(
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
