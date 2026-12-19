//! ADE sign-in keeps the requested action in this window. Closing the sheet
//! drops that continuation, not the user's local session or their draft.
use super::*;
use crate::{features::billing_ui::*, localization::tf};
use gpui_kit::component::Disableable as _;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Reason {
    Account,
    VerifyAccess,
    Model,
    AddComputer,
    NewCloud,
}
impl Reason {
    fn title(self) -> &'static str {
        tr(match self {
            Self::Account => "native.billing.signIn",
            Self::VerifyAccess => "hosts.settings.verify",
            Self::Model => "native.billing.signModel",
            Self::AddComputer => "native.billing.signComputer",
            Self::NewCloud => "native.billing.signCloud",
        })
    }
    fn next(self) -> &'static str {
        tr(match self {
            Self::Account => "settings.sidebar.account",
            Self::VerifyAccess => "hosts.settings.thisComputer",
            Self::Model => "native.billing.manualSend",
            Self::AddComputer => "hosts.settings.add",
            Self::NewCloud => "puppytwo.place.newCloudMachine",
        })
    }
}
impl WindowCloud {
    #[cfg(feature = "dev-capture")]
    pub(in crate::app) fn ade_login_lab(
        &mut self,
        case: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_ade_sign_in(Reason::AddComputer, window, cx);
        if let Some(state) = &mut self.sign_in {
            state.lab = true;
            state.instructions = case == "add";
            state.submitted = case == "sign-wait";
        }
    }
    pub(in crate::app) fn open_ade_sign_in(
        &mut self,
        reason: Reason,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if account::has_account(cx) && !matches!(reason, Reason::AddComputer | Reason::VerifyAccess)
        {
            return;
        }
        self.show_popover(None, cx);
        let mut state = SignInDialog::new(cx);
        state.reason = Some(reason);
        state.instructions = reason == Reason::AddComputer && account::has_account(cx);
        self.sign_in = Some(state);
        self.open_dialog(DialogKey::SignIn, cx);
        self.dialog_focus.focus(window, cx);
        cx.notify();
    }
    pub(super) fn ade_sign_in(&self, reason: Reason, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let state = self.sign_in.as_ref().unwrap();
        let weak = cx.weak_entity();
        let showing = state.instructions;
        let d = sheet(
            "ade-account",
            tr(if showing {
                "hosts.settings.add"
            } else {
                "native.billing.account"
            }),
            if showing { "laptop" } else { "user-round" },
            t.accent,
        )
        .focus_handle(self.dialog_focus.clone())
        .on_close(move |w, cx| {
            let _ = weak.update(cx, |s, cx| s.close_sign_in(w, cx));
        });
        let snapshot = account::snapshot(cx);
        if showing {
            let email = super::super::super::user_account::email(cx).unwrap_or_default();
            #[cfg(feature = "dev-capture")]
            let email = if state.lab {
                "alex@example.com".to_owned()
            } else {
                email
            };
            let steps = v_flex().gap(px(10.)).children(
                [
                    "native.billing.install",
                    "native.billing.allow",
                    "native.billing.sidebar",
                ]
                .into_iter()
                .enumerate()
                .map(|(i, key)| {
                    h_flex()
                        .gap(px(10.))
                        .items_start()
                        .child(
                            text((i + 1).to_string(), 11., 18., t.muted)
                                .size(px(20.))
                                .flex_none()
                                .rounded_full()
                                .text_center()
                                .border_1()
                                .border_color(t.border_strong),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(text(tr(key), 13., 20., t.text))
                                .when(i == 0, |d| {
                                    d.child(
                                        fine(
                                            tf(
                                                "native.billing.sameEmail",
                                                &[("email", email.clone().into())],
                                            ),
                                            t,
                                        )
                                        .truncate(),
                                    )
                                }),
                        )
                }),
            );
            let tag = |label: &'static str, ink: Rgba| {
                text(label, 11., 18., ink)
                    .px(px(6.))
                    .rounded(px(4.))
                    .bg(theme::alpha(ink, 0.12))
            };
            return d
                .child(headline(tr("native.billing.addTitle"), t))
                .child(steps)
                .child(
                    box_frame(t)
                        .child(row(tr("native.billing.files"), tag("Free", t.success), t))
                        .child(row(
                            tr("native.billing.screen"),
                            tag("Team / Enterprise", t.purple),
                            t,
                        )),
                )
                .footer(
                    secondary("ade-add-done", "common.action.close")
                        .on_click(cx.listener(|s, _, w, cx| s.close_sign_in(w, cx))),
                )
                .footer(
                    action(
                        "ade-add-copy",
                        tr(if state.copied {
                            "native.billing.copied"
                        } else {
                            "native.billing.copyDownload"
                        }),
                        ButtonVariant::Solid,
                    )
                    .icon(Icon::new("copy").small())
                    .on_click(cx.listener(|s, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            "https://www.puppyone.ai/download".into(),
                        ));
                        if let Some(state) = &mut s.sign_in {
                            state.copied = true;
                        }
                        cx.notify();
                    })),
                )
                .into_any_element();
        }
        let context = h_flex()
            .debug_selector(|| "cloud-sign-in-dialog".into())
            .gap(px(8.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(8.))
            .bg(t.hover)
            .child(Icon::new("log-in").small().color(t.subtle))
            .child(text(
                tf("native.billing.next", &[("action", reason.next().into())]),
                12.,
                18.,
                t.muted,
            ));
        let waiting = snapshot
            .as_ref()
            .is_some_and(|s| s.status == Status::SigningIn);
        #[cfg(feature = "dev-capture")]
        let waiting = waiting || (state.lab && state.submitted);
        if waiting {
            return d
                .child(heads(
                    tr("native.billing.signWait"),
                    tr(if reason == Reason::AddComputer {
                        "native.billing.signBody"
                    } else {
                        "native.billing.signWaitBody"
                    }),
                    t,
                ))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(
                            LoadingMark::new("ade-sign-loading")
                                .size(LoaderSize::Xs)
                                .tone(Tone::Neutral)
                                .beside(tr("cloud.home.waitingForSignIn")),
                        )
                        .child(tr("cloud.home.waitingForSignIn")),
                )
                .child(context)
                .child(value(tr("native.billing.local"), false, t))
                .footer(
                    secondary("ade-sign-cancel", "common.action.close")
                        .on_click(cx.listener(|s, _, w, cx| s.close_sign_in(w, cx))),
                )
                .footer(
                    secondary("ade-sign-reopen", "native.billing.reopenBrowser")
                        .trailing(Icon::new("external-link").small())
                        .disabled(!snapshot.as_ref().is_some_and(|s| s.can_reopen))
                        .on_click(cx.listener(|s, _, w, cx| s.submit_sign_in(w, cx))),
                )
                .into_any_element();
        }
        let error = state
            .submitted
            .then(|| {
                account::unavailable(cx).or_else(|| {
                    snapshot
                        .as_ref()
                        .filter(|s| Some(s.epoch) != state.submitted_epoch)?
                        .error
                })
            })
            .flatten();
        if reason == Reason::VerifyAccess {
            return d
                .child(heads(reason.title(), tr("hosts.settings.sessionEnded"), t))
                .children(error.map(|e| {
                    text(
                        account::error_message(e, snapshot.as_ref().map(|s| s.status)),
                        13.,
                        20.,
                        t.danger,
                    )
                }))
                .footer(
                    action(
                        "ade-sign-primary",
                        tr("native.billing.signBrowser"),
                        ButtonVariant::Brand,
                    )
                    .on_click(cx.listener(|s, _, w, cx| s.submit_sign_in(w, cx))),
                )
                .into_any_element();
        }
        let trial = crate::features::model_connections::global_compute(cx)
            .read(cx)
            .trial_credit_micro_usd();
        d.child(heads(
            reason.title(),
            tr(match reason {
                Reason::Model => "native.billing.creditBody",
                Reason::AddComputer => "native.billing.signBody",
                _ => "native.billing.signOverview",
            }),
            t,
        ))
        .child(
            v_flex()
                .gap(px(6.))
                .child(value(tr("native.billing.local"), false, t))
                .when(reason == Reason::AddComputer, |v| {
                    v.child(value(tr("native.billing.needSeat"), false, t))
                })
                .when(trial > 0 && reason != Reason::AddComputer, |v| {
                    v.child(value(
                        tf(
                            "agent.compute.trialOffer",
                            &[(
                                "amount",
                                crate::features::model_connections::money(trial).into(),
                            )],
                        ),
                        false,
                        t,
                    ))
                }),
        )
        .child(context)
        .children(error.map(|e| {
            text(
                account::error_message(e, snapshot.as_ref().map(|s| s.status)),
                13.,
                20.,
                t.danger,
            )
        }))
        .child(
            v_flex()
                .gap(px(8.))
                .pt(px(4.))
                .child(
                    action(
                        "ade-sign-primary",
                        tr("native.billing.signBrowser"),
                        ButtonVariant::Brand,
                    )
                    .w_full()
                    .trailing(Icon::new("external-link").small().color(theme::on_solid()))
                    .on_click(cx.listener(|s, _, w, cx| s.submit_sign_in(w, cx))),
                )
                .child(
                    action(
                        "ade-sign-create",
                        tr("cloud.auth.signUp"),
                        ButtonVariant::Ghost,
                    )
                    .w_full()
                    .on_click(cx.listener(|s, _, w, cx| s.submit_sign_up(w, cx))),
                ),
        )
        .into_any_element()
    }
}
