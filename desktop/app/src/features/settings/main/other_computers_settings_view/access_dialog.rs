//! The illustration and the grant use the same computer as the chat picker.
//! Nothing is granted until the local user explicitly confirms.
use super::{SettingsEvent, SettingsWorkspaceSurface, access_description, rule};
use crate::{
    features::{cloud::account, computers},
    localization::{bidi_isolate, t as tr, tf},
    theme::{self, Theme},
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, Dialog, Icon},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{Disableable as _, h_flex, v_flex},
    component::Sizable as _,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Examples,
    Commands,
    Control,
}

#[derive(PartialEq)]
struct Grant {
    binding: po_client::cloud_access::account::model::Binding,
    device: String,
    previous_screen: Option<String>,
}

impl Grant {
    // Never carry a pending confirmation across sign-ins, re-registration,
    // a pause, or a change to the permission the user was looking at.
    fn current(action: Action, cx: &App) -> Option<Self> {
        if action == Action::Examples || account::status(cx) != Some(account::Status::Authenticated)
        {
            return None;
        }
        let (_, binding) = account::broker_and_binding(cx)?;
        let catalog = computers::current(cx)?;
        let device = catalog.this_device()?;
        let link = computers::read_link(cx)?;
        let status = link.status.as_ref()?;
        if catalog.reauth
            || catalog.restart_required
            || link.needs_reconnect()
            || status.paused
            || status.state == "outdated"
            || status.device_id.as_deref().is_some_and(|id| id != device)
        {
            return None;
        }
        let previous_screen = match action {
            Action::Commands if status.device_exec == Some(false) => None,
            Action::Control if matches!(status.screen_mode.as_deref(), Some("off" | "view")) => {
                status.screen_mode.clone()
            }
            _ => return None,
        };
        Some(Self {
            binding,
            device: device.to_owned(),
            previous_screen,
        })
    }
}

pub(in crate::features::settings) struct AccessDialog {
    action: Action,
    name: String,
    grant: Option<Grant>,
    focus: FocusHandle,
}

pub(super) fn mention_text(t: Theme, key: &'static str, name: &str) -> StyledText {
    let tag = format!("@{}", computers::mention_alias(name));
    let text = tf(key, &[("mention", bidi_isolate(&tag).into())]);
    let ranges = text.find(&tag).map(|start| {
        (
            start..start + tag.len(),
            HighlightStyle {
                color: Some(t.accent_text.into()),
                background_color: Some(theme::fade(t.accent_text, 0.10).into()),
                ..Default::default()
            },
        )
    });
    StyledText::new(text).with_highlights(ranges)
}

impl SettingsWorkspaceSurface {
    pub(super) fn open_access_dialog(&mut self, action: Action, cx: &mut Context<Self>) {
        let grant = Grant::current(action, cx);
        let name = super::local_name(cx);
        self.access_dialog = Some(AccessDialog {
            action,
            name,
            grant,
            focus: cx.focus_handle(),
        });
        cx.emit(SettingsEvent::AccessDialog(true));
        cx.notify();
    }

    pub(crate) fn dismiss_access_dialog(&mut self, cx: &mut Context<Self>) {
        if self.access_dialog.take().is_some() {
            cx.emit(SettingsEvent::AccessDialog(false));
            cx.notify();
        }
    }

    fn confirm_access(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &self.access_dialog else {
            return;
        };
        let action = dialog.action;
        let allow = dialog.grant.is_some() && dialog.grant == Grant::current(action, cx);
        self.dismiss_access_dialog(cx);
        if allow {
            computers::local_server(cx).update(cx, |link, cx| match action {
                Action::Commands => link.set_computer_execution(true, cx),
                Action::Control => link.set_screen_access("control", cx),
                Action::Examples => {}
            });
        }
    }

    pub(crate) fn render_access_dialog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = &self.access_dialog else {
            return Empty.into_any_element();
        };
        if !state.focus.contains_focused(window, cx) {
            state.focus.focus(window, cx);
        }
        let t = cx.palette();
        let ty = theme::ty().ui;
        let action = state.action;
        let host = bidi_isolate(&state.name);
        let title = match action {
            Action::Examples => tr("hosts.settings.how").to_owned(),
            Action::Commands => tf(
                "hosts.settings.allowTitle",
                &[("host", host.clone().into())],
            ),
            Action::Control => tf(
                "hosts.settings.controlTitle",
                &[("host", host.clone().into())],
            ),
        };
        let surface = cx.weak_entity();
        let mut dialog = Dialog::new("access-dialog")
            .title(title)
            .focus_handle(state.focus.clone())
            .on_close(move |_, cx| {
                let _ = surface.update(cx, |s, cx| s.dismiss_access_dialog(cx));
            });
        let mut body = v_flex()
            .gap(px(14.))
            .text_size(px(ty.body))
            .line_height(relative(1.45))
            .text_color(t.text);
        if action == Action::Control {
            body = body.child(tr("hosts.settings.controlBody"));
        } else {
            if action == Action::Examples {
                body = body
                    .child(explanation(
                        t,
                        "folder",
                        "hosts.settings.folders",
                        "hosts.settings.folderExample",
                    ))
                    .child(rule(t));
            }
            let endpoint = |icon, label: String| {
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .child(Icon::new(icon).with_size(px(19.)).color(t.muted))
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(ty.meta))
                            .child(label),
                    )
            };
            body = body
                .child(
                    h_flex()
                        .w_full()
                        .gap(px(12.))
                        .p(px(12.))
                        .rounded(px(9.))
                        .bg(t.control)
                        .child(endpoint("bot", tr("hosts.settings.remoteAgent").to_owned()))
                        .child(Icon::new("arrow-right").with_size(px(18.)).color(t.muted))
                        .child(endpoint(
                            "terminal",
                            tf("hosts.settings.terminal", &[("host", host.into())]),
                        )),
                )
                .child(
                    div()
                        .rounded(px(8.))
                        .p(px(10.))
                        .bg(t.control)
                        .child(mention_text(t, "hosts.settings.sample", &state.name)),
                )
                .child(access_description(t, tr("hosts.settings.commandExample")))
                .child(rule(t))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(tr("hosts.settings.beyond")),
                )
                .child(access_description(t, tr("hosts.settings.consequence")));
            if action == Action::Examples {
                body = body.child(rule(t)).child(explanation(
                    t,
                    "monitor",
                    "hosts.settings.screen",
                    "hosts.settings.screenExample",
                ));
            }
        }
        let examples = action == Action::Examples;
        let stale =
            !examples && (state.grant.is_none() || state.grant != Grant::current(action, cx));
        if stale {
            body = body.child(access_description(t, tr("hosts.access.session")));
        }
        dialog = dialog.child(body).footer(
            Button::new("access-cancel")
                .debug_selector(|| "access-cancel".into())
                .label(tr(if examples {
                    "common.action.close"
                } else {
                    "common.action.cancel"
                }))
                .on_click(cx.listener(|s, _, _, cx| s.dismiss_access_dialog(cx))),
        );
        if !examples {
            dialog = dialog.footer(
                Button::new("access-confirm")
                    .debug_selector(|| "access-confirm".into())
                    .variant(ButtonVariant::Solid)
                    .label(tr(if action == Action::Commands {
                        "hosts.exec.allow"
                    } else {
                        "hosts.settings.allowControl"
                    }))
                    .disabled(stale)
                    .on_click(cx.listener(|s, _, _, cx| s.confirm_access(cx))),
            );
        }
        dialog.into_any_element()
    }
}

fn explanation(t: Theme, icon: &'static str, title: &'static str, detail: &'static str) -> Div {
    v_flex()
        .gap(px(5.))
        .child(
            h_flex()
                .gap(px(8.))
                .font_weight(FontWeight::MEDIUM)
                .child(Icon::new(icon).with_size(px(16.)).color(t.muted))
                .child(tr(title)),
        )
        .child(access_description(t, tr(detail)))
}
