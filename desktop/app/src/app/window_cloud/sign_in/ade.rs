//! Continuation intents and post-sign-in sheets for ADE sign-in flows.
//!
//! All signed-out pre-sign-in prompts route to the single unified Scheme A
//! dialog in [`super`]. This module retains only:
//! - [`Reason`]: what happens in this window after sign-in succeeds,
//! - the post-sign-in `AddComputer` pairing instructions (`computer_guide`),
//! - the pending deployment check after a new-computer login,
//! - the already-signed-in `VerifyAccess` session re-verification sheet.
use super::*;
use crate::{features::billing_ui::*, ui::components::Icon};
use gpui_kit::component::{Disableable as _, Sizable as _};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum Reason {
    Account,
    VerifyAccess,
    Model,
    AddComputer,
    NewCloud,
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
            if let Some(slide) = case.strip_prefix("sign-in-")
                && let Ok(index) = slide.parse::<usize>()
            {
                state.set_slide(index);
            }
        }
    }

    /// Opens the unified sign-in dialog with a post-sign-in continuation
    /// (`Reason`), or immediately opens the post-sign-in sheet when the user
    /// is already signed in (`AddComputer` guide or `VerifyAccess` re-auth).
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
        let primary = state.primary_focus.clone();
        self.sign_in = Some(state);
        self.open_dialog(DialogKey::SignIn, cx);
        self.dialog_focus.focus(window, cx);
        if !account::has_account(cx) {
            primary.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn ade_post_sign_in(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let state = self.sign_in.as_ref().unwrap();
        let weak = cx.weak_entity();
        let close = weak.clone();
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
            let _ = close.update(cx, |s, cx| s.close_sign_in(w, cx));
        });
        if state.waiting_for.is_some() {
            let label = tr("common.status.loading");
            return d
                .child(h_flex().debug_selector(|| "cloud-deployment-check".into())
                    .gap(px(8.))
                    .child(LoadingMark::new("check-deployment")
                        .size(LoaderSize::Xs)
                        .tone(Tone::Neutral)
                        .beside(label))
                    .child(label))
                .footer(secondary("close-deployment-check", "common.action.cancel")
                    .on_click(cx.listener(|s, _, w, cx| s.close_sign_in(w, cx))))
                .into_any_element();
        }
        if showing {
            let email = super::super::super::user_account::email(cx).unwrap_or_default();
            #[cfg(feature = "dev-capture")]
            let email = if state.lab {
                "alex@example.com".to_owned()
            } else {
                email
            };
            return crate::app::computer_guide::render(
                d,
                email,
                secondary("ade-add-done", "common.action.close")
                    .on_click(cx.listener(|s, _, w, cx| s.close_sign_in(w, cx))),
                state.copied,
                move |cx| {
                    let _ = weak.update(cx, |s, cx| {
                        if let Some(state) = &mut s.sign_in {
                            state.copied = true;
                            cx.notify();
                        }
                    });
                },
                cx,
            );
        }

        // `Reason::VerifyAccess` (already signed in; session needs re-verification).
        let snapshot = account::snapshot(cx);
        let waiting = snapshot
            .as_ref()
            .is_some_and(|s| s.status == Status::SigningIn);
        if waiting {
            return d
                .child(heads(
                    tr("native.billing.signWait"),
                    tr("native.billing.signWaitBody"),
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
        d.child(heads(
            tr("hosts.settings.verify"),
            tr("hosts.settings.sessionEnded"),
            t,
        ))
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
        .into_any_element()
    }
}
