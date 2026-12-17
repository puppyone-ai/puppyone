//! Account is a projection of the app-owned native broker, never a credential
//! or browser protocol owner. It is Personal's first page and the person's
//! own, drawn as every Settings page is: who is signed in and the service,
//! one row each, then their AI balance with its top-ups. A space's plan is
//! on Plan, beside it.
use super::super::settings_workspace_surface::SettingsWorkspaceSurface;
use super::Page;
use crate::{
    localization::{t as tr, tf},
    theme::{self, Theme},
    ui::components::{
        Button, ButtonVariant, PersonMark, SettingRow, SettingsList, SettingsNote, SettingsSection,
        SettingsSubsection, Switch,
    },
    workspace::cloud::machines::{mark_initial, mark_tone},
};
use gpui::{prelude::*, *};
use gpui_kit::base::{Disableable as _, h_flex, v_flex};

impl SettingsWorkspaceSurface {
    pub(super) fn account(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        use crate::features::cloud::account::Status;
        let model = self.cloud.as_ref().map(|c| c.read(cx));
        let snapshot = model.and_then(|m| m.snapshot.clone());
        let unavailable = model.and_then(|m| m.unavailable);
        let closing = model.is_some_and(|m| m.closing);
        let status = snapshot.as_ref().map_or(Status::SignedOut, |s| s.status);
        let account = snapshot.as_ref().and_then(|s| s.account.as_ref());
        let title = account.map_or_else(
            || tr("settings.account.notSignedIn").to_owned(),
            |a| a.email.clone(),
        );
        let detail = tr(match status {
            Status::SignedOut | Status::StorageBlocked => "settings.account.signedOutDetail",
            Status::Restoring => "settings.account.status.restoring",
            Status::SigningIn => "settings.account.message.finishInBrowser",
            Status::Authenticated => "settings.account.status.signedIn",
            Status::Offline => "settings.account.status.offline",
            Status::Refreshing => "settings.account.status.refreshing",
            Status::SigningOut => "settings.account.status.signingOut",
        });
        // The person: their circle and email, and where the session stands
        // when that is more than signed in.
        let identity = h_flex()
            .gap(px(10.))
            .min_w_0()
            .children(account.map(|account| {
                PersonMark::new(
                    mark_tone(&account.email) as usize,
                    mark_initial(&account.email),
                )
                .side(20.)
            }))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(if account.is_some() { t.text } else { t.subtle })
                    .child(title),
            )
            .when(status != Status::Authenticated, |d| {
                d.child(div().text_color(t.subtle).whitespace_nowrap().child(detail))
            });
        let busy = closing
            || matches!(
                status,
                Status::Restoring | Status::Refreshing | Status::SigningOut
            );
        let mut sign_in = h_flex().gap(px(8.));
        if status == Status::SigningIn {
            // `startWebSignIn` while the browser is out: the same button
            // sends it to the sign-in page again, and the page says where
            // to finish. There is no separate reopen or cancel.
            sign_in = sign_in.child(
                Button::new("sign-in")
                    .variant(ButtonVariant::OutlinePrimary)
                    .label(tr("settings.account.signInWithBrowser"))
                    .disabled(closing || !snapshot.as_ref().is_some_and(|s| s.can_reopen))
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(cloud) = &s.cloud {
                            cloud.read(cx).reopen();
                        }
                    })),
            );
        } else if account.is_some() || status == Status::StorageBlocked {
            sign_in = sign_in.child(
                Button::new("sign-out")
                    .label(tr("settings.account.signOut"))
                    .disabled(busy)
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(cloud) = &s.cloud {
                            cloud.read(cx).sign_out();
                        }
                    })),
            );
            if status == Status::Offline {
                sign_in = sign_in.child(
                    Button::new("restore-sign-in")
                        .label(tr("common.action.retry"))
                        .disabled(closing)
                        .on_click(cx.listener(|s, _, _, cx| {
                            if let Some(cloud) = &s.cloud {
                                cloud.read(cx).retry();
                            }
                        })),
                );
            }
        } else {
            sign_in = sign_in.child(
                Button::new("sign-in")
                    .variant(ButtonVariant::OutlinePrimary)
                    .label(tr("settings.account.signInWithBrowser"))
                    .disabled(busy || unavailable.is_some() || self.cloud.is_none())
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(cloud) = &s.cloud {
                            cloud.read(cx).sign_in();
                        }
                    })),
            );
        }
        let service = snapshot.as_ref().map(|snapshot| {
            let (label, service) = account.map_or(
                (
                    "settings.account.desktopService",
                    snapshot.environment.api(),
                ),
                |a| {
                    (
                        "settings.account.sessionService",
                        a.binding.environment.api(),
                    )
                },
            );
            SettingRow::new(tr(label)).control(
                div()
                    .font_family(theme::mono())
                    .text_size(px(theme::ty().ui.meta))
                    .text_color(t.subtle)
                    .child(service.to_string()),
            )
        });
        let error = unavailable
            .or_else(|| snapshot.as_ref().and_then(|s| s.error))
            .map(|error| {
                let message = crate::features::cloud::account::error_message(error, Some(status));
                SettingsNote::new(message).danger()
            });
        // ADE has no Experimental page. Computer Mode already requires Cloud,
        // so don't offer an off switch that cannot turn it off.
        let prefs = &self.preferences.read(cx).state;
        let cloud = (prefs.workspace_view == crate::features::settings::WorkspaceView::Agent
            && !prefs.experimental.computer_mode)
            .then(|| {
                let label = tr("settings.experimental.cloudWorkspace.title");
                let store = self.preferences.clone();
                SettingRow::new(label).control(
                    div()
                        .debug_selector(|| "account-cloud-workspace".into())
                        .child(
                            Switch::new("account-cloud-workspace", label)
                                .checked(prefs.experimental.cloud_workspace)
                                .on_change(move |on, _, cx| {
                                    store.update(cx, |p, cx| {
                                        p.change(|p| p.experimental.cloud_workspace = on, cx)
                                    });
                                }),
                        ),
                )
            });
        let payments = crate::features::flags::payments_enabled(&self.preferences, cx);
        // The balance belongs to the account, so it is topped up here, the
        // page the account entry in every Header opens.
        let credits = (payments && account.is_some() && status == Status::Authenticated)
            .then(|| self.compute_credits(true, t, cx));
        SettingsSection::new(tr(Page::Account.title()))
            .child(
                v_flex()
                    .gap(px(6.))
                    .child(
                        div().id("account-identity").child(
                            SettingsList::new()
                                .lead(true)
                                .child(
                                    SettingRow::new(tr(if account.is_some() {
                                        "native.account.signedInAs"
                                    } else {
                                        "settings.account.statusLabel"
                                    }))
                                    .control(
                                        h_flex()
                                            .gap(px(8.))
                                            .min_w_0()
                                            .child(identity)
                                            .child(sign_in),
                                    ),
                                )
                                .children(service)
                                .children(cloud),
                        ),
                    )
                    .children(error),
            )
            .children(credits)
            .children(self.device_security(t, cx))
            .into_any_element()
    }
    /// `AccountAICredits`: the available balance and the top-up packs.
    fn compute_credits(&self, top_up: bool, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        use crate::features::model_connections::{
            ComputeReason as Reason, ComputeTopUp as TopUp, global_compute, money,
        };
        let compute = global_compute(cx);
        let state = compute.read(cx);
        let reason = state.reason();
        let value = match reason {
            Reason::Loading | Reason::GatewayUnavailable => "—".to_owned(),
            _ => money(state.balance.map_or(0, |b| b.available_micro_usd)),
        };
        let pending = state.pending;
        let packs = state
            .catalog
            .as_ref()
            .map(|c| c.packs.clone())
            .unwrap_or_default();
        let failed = state.failed().then(|| {
            tr(if state.checkout_failed {
                "agent.compute.checkoutUnavailable"
            } else {
                "agent.compute.paymentUnavailable"
            })
        });
        let top_up_note = match state.top_up {
            TopUp::Idle => None,
            TopUp::Waiting => Some(SettingsNote::new(tr("agent.compute.topUpWaiting"))),
            TopUp::Credited(credited) => Some(SettingsNote::new(tf(
                "agent.compute.topUpCredited",
                &[("amount", money(credited).into())],
            ))),
            TopUp::NotYet => Some(SettingsNote::new(tr("agent.compute.topUpNotYet"))),
        }
        .filter(|_| top_up && failed.is_none());
        let mut actions = h_flex().gap(px(8.));
        if top_up {
            for (index, pack) in packs.into_iter().enumerate() {
                let id = pack.id.clone();
                actions = actions.child(
                    Button::new(("compute-top-up", index))
                        .label(tf(
                            "agent.compute.topUp",
                            &[("amount", money(pack.price_cents * 10_000).into())],
                        ))
                        .disabled(pending)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            let id = id.clone();
                            global_compute(cx).update(cx, |c, cx| c.checkout(id, cx));
                        })),
                );
            }
            actions = actions.child(
                Button::new("compute-refresh")
                    .label(tr("agent.compute.refreshBalance"))
                    .disabled(pending)
                    .on_click(cx.listener(|_, _, _, cx| {
                        global_compute(cx).update(cx, |c, cx| c.refresh(true, cx));
                    })),
            );
        }
        v_flex()
            .id("account-balance")
            .gap(px(6.))
            .child(
                SettingsSubsection::new()
                    .title(tr("settings.account.balanceTitle"))
                    .child(
                        SettingRow::new(tr("agent.compute.availableBalance")).control(
                            h_flex()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .font_family(theme::mono())
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.text)
                                        .child(value),
                                )
                                .when(top_up, |d| d.child(actions)),
                        ),
                    ),
            )
            .children(top_up_note)
            .children(failed.map(|text| SettingsNote::new(text).danger()))
            .into_any_element()
    }
}
