//! P1–P7, P9 and P13–P14. Prices and billing authority come from the
//! selected space. AI credit only ever reads the signed-in personal wallet.
use super::*;
use crate::{
    features::billing_ui::*,
    localization::{t as tr, tf},
    theme::{self, Theme},
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant as V, Dialog, Icon, Spinner, Stepper},
    },
};
use gpui::prelude::*;
use gpui_kit::{
    base::{h_flex, v_flex},
    component::{Disableable as _, Sizable as _},
};

fn plan_name(id: PlanId) -> &'static str {
    match id {
        PlanId::Team => "Team",
        PlanId::Enterprise => "Enterprise",
        PlanId::Free => "Free",
    }
}
fn status(key: &'static str, t: Theme) -> Div {
    h_flex()
        .gap(px(8.))
        .child(Spinner::new("billing-spinner", t.divider, t.text))
        .child(tr(key))
}
fn price(cents: i64, currency: &str, t: Theme) -> Div {
    h_flex()
        .gap(px(4.))
        .child(
            text(f::currency_amount(cents, currency), 15., 20., t.text)
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(fine(tr("native.plan.perMonthUnit"), t))
}
fn more() -> Icon {
    Icon::new("external-link").with_size(px(13.))
}
impl Surface {
    fn cancel_prompt(&self, cx: &Context<Self>) -> Button {
        secondary("billing-cancel", "common.action.close")
            .on_click(cx.listener(|s, _, _, cx| s.dismiss_billing(cx)))
    }
    fn plan_link(&self, cx: &Context<Self>) -> Button {
        action("billing-compare", tr("native.billing.compare"), V::Ghost)
            .h(px(20.))
            .px(px(0.))
            .text_size(px(theme::font_size(13.)))
            .text_color(cx.palette().accent_text)
            .on_click(cx.listener(|s, _, _, cx| s.compare_plans(cx)))
    }
    pub(crate) fn billing_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(p) = self.billing_prompt.as_ref() else {
            return Empty.into_any_element();
        };
        let focus = p.focus.clone();
        if !focus.contains_focused(window, cx) {
            focus.focus(window, cx);
        }
        let t = cx.palette();
        let weak = cx.weak_entity();
        let shell = |d: Dialog| {
            d.focus_handle(focus)
                .on_close(move |_, cx| {
                    let _ = weak.update(cx, |s, cx| s.dismiss_billing(cx));
                })
                .into_any_element()
        };
        if !self.billing_prompt_current(cx) || (p.org.is_none() && !matches!(p.intent, Credit)) {
            return shell(
                sheet(
                    "billing-unresolved",
                    tr("settings.sidebar.seats"),
                    "credit-card",
                    t.purple,
                )
                .child(tr("cloud.billing.loadFailed"))
                .footer(self.cancel_prompt(cx)),
            );
        }
        if matches!(p.intent, Credit) {
            return shell(self.credit_sheet(p, t, cx));
        }
        let name = self
            .plan_reader(cx)
            .1
            .map(|s| cloud::machine_name(&s))
            .unwrap_or_default();
        let (key, icon, ink) = match p.intent {
            Screen { .. } => ("native.billing.screen", "monitor", t.purple),
            Hours(_) => ("native.plan.computerHours", "clock", t.warning),
            Seats { .. } => ("settings.plan.peopleLabel", "users", t.purple),
            Stop => ("settings.sidebar.seats", "calendar", t.muted),
            Credit | Unresolved => unreachable!(),
        };
        let d = sheet(
            "billing-dialog",
            format!("{} · {}", tr(key), name),
            icon,
            ink,
        );
        let page = &self.plan_page;
        let snapshot = &page.snapshot;
        let c = &page.controller;
        if p.complete && !snapshot.error && snapshot.can_manage_billing == Some(true) {
            let held =
                pricing::resolve_holding(snapshot.summary.as_ref(), snapshot.catalog.as_ref());
            let detail = tr(if matches!(p.intent, Seats { .. }) {
                "native.billing.seatDone"
            } else {
                "native.billing.ready"
            });
            let detail = held
                .plan()
                .map(|id| format!("{} · {} · {}", name, plan_name(id), detail))
                .unwrap_or_else(|| detail.to_owned());
            let success = Dialog::new("billing-success")
                .width(420.)
                .wrap_footer()
                .body_padding(0., 18.)
                .accessibility_label(tr("native.billing.confirmed"))
                .child(
                    div()
                        .size(px(40.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(theme::alpha(t.success, 0.12))
                        .child(Icon::new("check").with_size(px(20.)).color(t.success)),
                )
                .child(heads(tr("native.billing.confirmed"), detail, t))
                .when(
                    p.submitted
                        && p.resume.is_some()
                        && matches!(
                            &p.intent,
                            Screen {
                                target: ConnectionTarget::Remote(_),
                                ..
                            }
                        ),
                    |d| d.child(fine(tr("native.billing.autoResume"), t)),
                )
                .footer(self.plan_link(cx))
                .footer(
                    action(
                        "billing-resume",
                        tr(if p.resume.is_some() {
                            "native.billing.resume"
                        } else {
                            "common.action.close"
                        }),
                        V::Solid,
                    )
                    .on_click(cx.listener(|s, _, _, cx| s.continue_task(cx))),
                );
            return shell(success);
        }
        if matches!(p.intent, Stop) {
            return shell(self.stop_sheet(d, t, cx));
        }
        if (c.polling.is_some()
            || c.receipt.is_some()
            || c.add_on.expected.is_some()
            || snapshot
                .summary
                .as_ref()
                .is_some_and(|s| s.status == "checkout_pending"))
            && snapshot.can_manage_billing == Some(true)
            && !snapshot.error
        {
            if c.error.is_some() && c.polling.is_none() {
                return shell(
                    d.child(heads(
                        tr("cloud.billing.loadFailed"),
                        tr("native.billing.noRepeat"),
                        t,
                    ))
                    .footer(self.cancel_prompt(cx))
                    .footer(
                        secondary("billing-check", "native.billing.check")
                            .disabled(snapshot.loading)
                            .on_click(cx.listener(|s, _, _, cx| s.refresh_plan(cx))),
                    ),
                );
            }
            let detail = match &p.intent {
                Screen { name, .. } => tf(
                    "native.billing.openScreen",
                    &[("name", name.clone().into())],
                ),
                Hours(_) => tr("native.billing.hoursBody").to_owned(),
                Seats { .. } => tr("native.billing.seatTitle").to_owned(),
                _ => tr(key).to_owned(),
            };
            let mut d = d.child(heads(
                tr(if c.checkout_url.is_some() {
                    "native.plan.waitingPayment"
                } else {
                    "native.billing.check"
                }),
                detail,
                t,
            ));
            if let Some(Receipt::Plan { quote: q, .. }) = &c.receipt {
                let people = tf(
                    "settings.plan.peopleUnit",
                    &[(
                        "count",
                        crate::localization::Arg::Number(q.target_seats as i64),
                    )],
                );
                let name = pricing::resolve_catalog(snapshot.catalog.as_ref())
                    .plans
                    .into_iter()
                    .find(|o| {
                        o.catalog_plan
                            .as_ref()
                            .is_some_and(|p| p.id == q.target_plan_id)
                    })
                    .map(|o| plan_name(o.id));
                d = d.child(row(
                    name.map_or_else(|| people.clone(), |name| format!("{name} · {people}")),
                    price(q.target_amount_cents, &q.currency, t),
                    t,
                ));
            }
            d = d
                .child(status("native.plan.confirming", t))
                .child(fine(tr("native.billing.noRepeat"), t))
                .footer(self.cancel_prompt(cx));
            if c.checkout_url.is_some() && (c.polling.is_some() || c.add_on.expected.is_some()) {
                d = d.footer(
                    secondary("billing-reopen", "native.plan.reopenPayment")
                        .trailing(more())
                        .on_click(cx.listener(|s, _, _, cx| s.reopen_checkout(cx))),
                );
            } else {
                d = d.footer(
                    secondary("billing-check", "native.billing.check")
                        .disabled(snapshot.loading)
                        .on_click(cx.listener(|s, _, _, cx| s.refresh_plan(cx))),
                );
            }
            return shell(d);
        }
        if snapshot.loading
            || (c.operations_loaded.is_none()
                && !snapshot.error
                && snapshot.can_manage_billing == Some(true))
        {
            return shell(
                d.child(status("native.billing.loading", t))
                    .footer(self.cancel_prompt(cx)),
            );
        }
        if snapshot.can_manage_billing == Some(false) && !snapshot.error {
            let hours = matches!(p.intent, Hours(_));
            // Use only members already loaded for this session and space. Do not
            // fetch the whole directory just to identify the request recipient.
            let owner = self
                .space_page
                .context()
                .filter(|(ns, id)| ns == &p.namespace && Some(id) == p.org.as_ref())
                .and_then(|_| {
                    self.space_page
                        .members
                        .iter()
                        .find(|member| member.role == "owner")
                })
                .map(|member| member.label().to_owned())
                .filter(|label| !label.trim().is_empty());
            let role = tr("native.space.role.owner");
            let (recipient_name, detail) = match owner {
                Some(label) => (label, role.to_owned()),
                None => (role.to_owned(), name.clone()),
            };
            let recipient = h_flex()
                .gap(px(8.))
                .child(
                    div()
                        .size(px(24.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(t.hover)
                        .child(Icon::new("user-round").small().color(t.muted)),
                )
                .child(
                    text(recipient_name, 13., 20., t.text)
                        .truncate()
                        .flex_1()
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(fine(detail, t).max_w(px(150.)).truncate());
            let note = match &p.intent {
                Hours(_) => "native.billing.hoursBody",
                Screen {
                    target: ConnectionTarget::Cloud(_),
                    ..
                } => "native.billing.cloudScreen",
                _ => "native.billing.byod",
            };
            let request = tf(
                if hours {
                    "native.billing.requestHours"
                } else {
                    "native.billing.requestScreen"
                },
                &[("space", name.clone().into())],
            );
            return shell(
                d.child(heads(
                    tr(if hours {
                        "native.billing.out"
                    } else {
                        "native.billing.needSeat"
                    }),
                    tr("settings.plan.space.managedByOwner"),
                    t,
                ))
                .child(
                    box_frame(t)
                        .child(recipient)
                        .child(text(request.clone(), 13., 20., t.text)),
                )
                .child(fine(tr(note), t))
                .footer(self.cancel_prompt(cx))
                .footer(
                    action(
                        "billing-copy",
                        tr(if self.is_copied("billing-request") {
                            "native.billing.copied"
                        } else {
                            "native.billing.copyRequest"
                        }),
                        V::Solid,
                    )
                    .icon(Icon::new("copy").small())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.copy("billing-request".into(), request.clone(), cx)
                    })),
                ),
            );
        }
        let unavailable = snapshot.catalog_unavailable || c.disabled;
        if snapshot.error
            || snapshot.summary.is_none()
            || c.operations_loaded != Some(true)
            || snapshot.can_manage_billing != Some(true)
            || unavailable
            || !pricing::resolve_catalog(snapshot.catalog.as_ref()).authoritative
        {
            return shell(
                d.child(tr(if unavailable {
                    "native.billing.unavailable"
                } else {
                    "cloud.billing.loadFailed"
                }))
                .footer(self.cancel_prompt(cx))
                .footer(
                    secondary("billing-retry", "common.action.retry")
                        .on_click(cx.listener(|s, _, _, cx| s.refresh_plan(cx))),
                ),
            );
        }
        if let Some(error) = c.error
            && c.target.is_none()
        {
            return shell(d.child(tr(error)).footer(self.cancel_prompt(cx)).footer(
                secondary("billing-retry", "common.action.retry").on_click(cx.listener(
                    |s, _, _, cx| {
                        if let Some(p) = &mut s.billing_prompt {
                            p.seeded = false;
                        }
                        s.refresh_plan(cx)
                    },
                )),
            ));
        }
        let summary = snapshot.summary.as_ref().unwrap();
        let d = if matches!(p.intent, Seats { .. }) {
            self.seat_sheet(d, t, cx)
        } else if matches!(summary.status.as_str(), "free" | "revoked")
            && matches!(c.target, Some(Target::Plan(_)))
        {
            self.upgrade_sheet(d, p, t, cx)
        } else if matches!(p.intent, Hours(_))
            && summary.status == "active"
            && !summary.cancel_at_period_end
            && summary.pending_plan_id.is_none()
            && summary.pending_seat_quantity.is_none()
        {
            self.hours_sheet(d, t, cx)
        } else {
            d.child(heads(
                tr(if matches!(p.intent, Hours(_)) {
                    "native.billing.out"
                } else {
                    "native.billing.needSeat"
                }),
                tr(if summary.status == "past_due" {
                    "native.billing.pastDue"
                } else {
                    "native.billing.reviewPlan"
                }),
                t,
            ))
            .footer(self.cancel_prompt(cx))
            .footer(self.plan_link(cx))
        };
        shell(d)
    }
    fn pay_actions(&self, d: Dialog, t: Theme, cx: &Context<Self>) -> Dialog {
        let c = &self.plan_page.controller;
        let pack = c.target.is_none();
        let retry = !pack
            && !c.acting
            && c.quote
                .as_ref()
                .is_none_or(|q| !billing::quote_live(q, chrono::Utc::now()));
        let checkout = c
            .quote
            .as_ref()
            .is_some_and(|q| q.application_mode == "checkout");
        let key = if retry {
            "native.billing.review"
        } else if pack {
            "native.billing.buyPack"
        } else if checkout {
            "native.billing.pay"
        } else {
            "native.billing.confirmSeat"
        };
        d.children(
            c.error
                .or_else(|| c.add_on.message.filter(|m| m.1).map(|m| m.0))
                .map(|e| text(tr(e), 13., 20., t.danger)),
        )
        .footer(self.cancel_prompt(cx))
        .footer(
            action("billing-confirm", tr(key), V::Solid)
                .when(checkout && !retry, |b| b.trailing(more()))
                .disabled(
                    c.acting
                        || c.add_on.pending
                        || c.add_on.expected.is_some()
                        || c.polling.is_some(),
                )
                .on_click(cx.listener(|s, _, _, cx| s.submit_prompt(cx))),
        )
    }
    fn upgrade_sheet(&self, mut d: Dialog, p: &Prompt, t: Theme, cx: &Context<Self>) -> Dialog {
        let page = &self.plan_page;
        let c = &page.controller;
        let view = pricing::resolve_catalog(page.snapshot.catalog.as_ref());
        let Some(Target::Plan(chosen)) = c.target else {
            return d;
        };
        let Some(offer) = view
            .plan(chosen)
            .filter(|o| o.purchasable && o.price_cents > 0)
        else {
            return d
                .child(tr("native.billing.unavailable"))
                .footer(self.cancel_prompt(cx));
        };
        let gain = tf(
            "native.plan.computerHoursPerPerson",
            &[("hours", f::hours(offer.agent_hours).into())],
        );
        if let Screen { name, target } = &p.intent {
            d = d
                .child(heads(
                    tf(
                        "native.billing.openScreen",
                        &[("name", name.clone().into())],
                    ),
                    tr(if matches!(target, ConnectionTarget::Remote(_)) {
                        "native.billing.byod"
                    } else {
                        "native.billing.cloudScreen"
                    }),
                    t,
                ))
                .child(
                    v_flex()
                        .gap(px(6.))
                        .child(value(tr("native.billing.streamGain"), true, t))
                        .child(value(gain, false, t))
                        .children(offer.storage_bytes.zip(offer.projects).map(
                            |(storage, projects)| {
                                value(
                                    tf(
                                        "native.billing.storageGain",
                                        &[
                                            ("storage", f::storage(storage).into()),
                                            ("projects", projects.to_string().into()),
                                        ],
                                    ),
                                    false,
                                    t,
                                )
                            },
                        )),
                );
        } else {
            d = d
                .child(heads(
                    tr("native.billing.out"),
                    format!("{} · {}", plan_name(chosen), gain),
                    t,
                ))
                .children(self.hours_reading(t));
        }
        let mut choices = h_flex().gap(px(8.)).items_stretch();
        for plan in view.plans.iter().filter(|plan| {
            plan.id != PlanId::Free
                && plan.purchasable
                && plan.price_cents > 0
                && plan.catalog_plan.is_some()
        }) {
            let id = plan.id;
            let on = id == chosen;
            choices = choices.child(
                choice(format!("billing-plan-{}", id.key()), plan_name(id), on, t)
                    .flex_1()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(
                                text(plan_name(id), 13., 18., t.text)
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(radio(on, t)),
                    )
                    .child(
                        h_flex()
                            .gap(px(4.))
                            .child(
                                text(
                                    f::currency_amount(plan.price_cents, &plan.currency),
                                    17.,
                                    22.,
                                    t.text,
                                )
                                .font_weight(FontWeight::MEDIUM),
                            )
                            .child(fine(tr("native.plan.perPersonUnit"), t)),
                    )
                    .on_click(cx.listener(move |s, _, _, cx| s.choose_plan(id, cx))),
            );
        }
        d = d.child(
            v_flex()
                .gap(px(8.))
                .child(
                    h_flex()
                        .justify_between()
                        .child(tr("native.billing.choose"))
                        .child(self.plan_link(cx)),
                )
                .child(choices),
        );
        let mut rows = quote(t);
        if matches!(p.intent, Screen { .. }) {
            let max = offer
                .catalog_plan
                .as_ref()
                .and_then(|p| p.seats.maximum)
                .unwrap_or(500)
                .min(500);
            let host = cx.weak_entity();
            let label = tr("settings.plan.peopleLabel");
            rows = rows.child(row(
                label,
                Stepper::new("billing-people", c.seats)
                    .range(offer.minimum_seats, max)
                    .labels(
                        tf("settings.plan.decrease", &[("label", label.into())]),
                        tf("settings.plan.increase", &[("label", label.into())]),
                    )
                    .disabled(c.acting)
                    .on_change(move |n, _, cx| {
                        let _ = host.update(cx, |s, cx| s.set_plan_seats(n, cx));
                    }),
                t,
            ));
        }
        let amount = c
            .quote
            .as_ref()
            .filter(|q| q.target_seats == c.seats)
            .map(|q| price(q.target_amount_cents, &q.currency, t))
            .unwrap_or_else(|| fine(tr("native.plan.quoting"), t));
        d = d
            .child(rows.child(row(tr("native.plan.monthlyTotal"), amount, t)))
            .child(fine(
                tr(if matches!(p.intent, Hours(_)) {
                    "native.billing.hoursFine"
                } else {
                    "native.billing.fine"
                }),
                t,
            ));
        self.pay_actions(d, t, cx)
    }
    fn hours_reading(&self, t: Theme) -> Option<Div> {
        let snapshot = &self.plan_page.snapshot;
        let hours = pricing::resolve_agent_hours(snapshot.usage.as_ref());
        let (used, total) = (hours.used?, hours.total?);
        let reset = snapshot
            .usage
            .as_ref()?
            .runtime
            .allowance
            .as_ref()
            .and_then(|a| a.resets_at.as_deref())
            .map(f::short_date)
            .filter(|s| !s.is_empty());
        Some(
            v_flex()
                .gap(px(6.))
                .child(
                    h_flex()
                        .gap(px(10.))
                        .child(meter(used, total, false, t))
                        .child(
                            text(meter_label(used, total), 12., 16., t.muted)
                                .font_family(theme::mono()),
                        ),
                )
                .children(
                    reset.map(|date| {
                        fine(tf("settings.plan.resetsOn", &[("date", date.into())]), t)
                    }),
                ),
        )
    }
    fn hours_sheet(&self, d: Dialog, t: Theme, cx: &Context<Self>) -> Dialog {
        let page = &self.plan_page;
        let c = &page.controller;
        let snapshot = &page.snapshot;
        let summary = snapshot.summary.as_ref().unwrap();
        let mut options = v_flex().w_full().flex_none().gap(px(8.));
        let pack = hour_pack(snapshot);
        let seat = seat_offer(snapshot);
        let d = d
            .child(heads(
                tr("native.billing.out"),
                tr("native.billing.hoursBody"),
                t,
            ))
            .children(self.hours_reading(t));
        if pack.is_none() && seat.is_none() {
            return d.footer(self.cancel_prompt(cx)).footer(self.plan_link(cx));
        }
        let may_charge_saved_method =
            c.target == Some(Target::People) || pack.as_ref().is_some_and(|(_, held)| *held > 0);
        if let Some((offer, _)) = pack {
            options = options.child(
                option(
                    "billing-hours-pack",
                    tr("native.plan.addOnComputerHours"),
                    tr("native.billing.renews"),
                    offer.hours,
                    offer.price_cents,
                    &offer.currency,
                    c.target.is_none(),
                    t,
                )
                .on_click(cx.listener(|s, _, _, cx| s.close_change(cx))),
            );
        }
        if let Some(offer) = seat {
            let seats = summary.seat_quantity.saturating_add(1);
            options = options.child(
                option(
                    "billing-hours-seat",
                    tr("native.billing.oneSeat"),
                    tr("native.plan.gain.membersAndRoles"),
                    offer.agent_hours,
                    offer.price_cents,
                    &offer.currency,
                    c.target == Some(Target::People),
                    t,
                )
                .on_click(cx.listener(move |s, _, _, cx| s.pick_seat(seats, cx))),
            );
        }
        let d = d
            .child(options)
            .children(c.quote.as_ref().map(|q| self.seat_price(q, t)))
            .when(may_charge_saved_method, |d| {
                d.child(fine(tr("native.billing.seatFine"), t))
            })
            .child(fine(tr("native.billing.hoursFine"), t));
        self.pay_actions(d, t, cx)
    }
    fn seat_price(&self, q: &Quote, t: Theme) -> Div {
        quote(t)
            .child(row(
                tr("native.plan.monthlyTotal"),
                price(q.target_amount_cents, &q.currency, t),
                t,
            ))
            .child(row(
                tr("native.billing.delta"),
                text(
                    f::currency_amount(q.delta_amount_cents, &q.currency),
                    15.,
                    20.,
                    t.text,
                )
                .font_weight(FontWeight::SEMIBOLD),
                t,
            ))
    }
    fn seat_sheet(&self, d: Dialog, t: Theme, cx: &Context<Self>) -> Dialog {
        let page = &self.plan_page;
        let c = &page.controller;
        if c.target != Some(Target::People) {
            return d
                .child(tr("native.billing.reviewPlan"))
                .footer(self.cancel_prompt(cx));
        }
        let offer = c.quote.as_ref().and_then(|q| {
            pricing::resolve_catalog(page.snapshot.catalog.as_ref())
                .plans
                .into_iter()
                .find(|o| {
                    o.catalog_plan
                        .as_ref()
                        .is_some_and(|p| p.id == q.target_plan_id)
                })
        });
        let details = v_flex()
            .gap(px(4.))
            .children(offer.map(|o| {
                row(
                    tr("settings.sidebar.seats"),
                    text(plan_name(o.id), 13., 20., t.text),
                    t,
                )
            }))
            .child(row(
                tr("settings.plan.peopleLabel"),
                text(
                    format!(
                        "{} → {}",
                        page.snapshot.summary.as_ref().unwrap().seat_quantity,
                        c.seats
                    ),
                    13.,
                    20.,
                    t.text,
                ),
                t,
            ))
            .children(c.quote.as_ref().map(|q| self.seat_price(q, t)));
        let d = d
            .child(headline(tr("native.billing.seatTitle"), t))
            .child(details)
            .when(c.acting, |d| d.child(status("native.plan.quoting", t)))
            .child(fine(tr("native.billing.seatFine"), t));
        self.pay_actions(d, t, cx)
    }
    fn stop_sheet(&self, d: Dialog, t: Theme, cx: &Context<Self>) -> Dialog {
        let snapshot = &self.plan_page.snapshot;
        let Some(summary) = snapshot
            .summary
            .as_ref()
            .filter(|s| snapshot.can_manage_billing == Some(true) && !s.cancel_at_period_end)
        else {
            return d.footer(self.cancel_prompt(cx));
        };
        let date = summary
            .current_period_end
            .as_deref()
            .map(f::short_date)
            .filter(|s| !s.is_empty());
        let holding = pricing::resolve_holding(Some(summary), snapshot.catalog.as_ref());
        d.child(heads(
            tr("native.billing.stopTitle"),
            date.map(|date| tf("settings.plan.endsOn", &[("date", date.into())]))
                .unwrap_or_else(|| tr("native.plan.confirmStop").to_owned()),
            t,
        ))
        .children(holding.plan().map(|plan| {
            box_frame(t).child(row(
                plan_name(plan),
                text(
                    tf(
                        "settings.plan.peopleUnit",
                        &[(
                            "count",
                            crate::localization::Arg::Number(summary.seat_quantity as i64),
                        )],
                    ),
                    13.,
                    20.,
                    t.text,
                ),
                t,
            ))
        }))
        .child(v_flex().gap(px(6.)).children(
            ["native.billing.stopScreen", "native.billing.stopQuota"].map(|k| {
                h_flex()
                    .gap(px(8.))
                    .items_start()
                    .child(Icon::new("x").with_size(px(14.)).color(t.subtle))
                    .child(text(tr(k), 13., 20., t.muted).flex_1())
            }),
        ))
        .child(fine(tr("native.billing.stopPacks"), t))
        .footer(
            action(
                "billing-stop",
                tr("native.plan.stopRenewal"),
                V::OutlineDanger,
            )
            .disabled(self.plan_page.controller.acting || snapshot.loading)
            .on_click(cx.listener(|s, _, _, cx| {
                if s.billing_prompt_current(cx) && s.plan_page.controller.confirming_stop {
                    s.stop_renewal(cx);
                }
                s.dismiss_billing(cx);
            })),
        )
        .footer(
            action("billing-keep", tr("native.billing.keep"), V::Solid)
                .on_click(cx.listener(|s, _, _, cx| s.dismiss_billing(cx))),
        )
    }
    fn credit_sheet(&self, p: &Prompt, t: Theme, cx: &mut Context<Self>) -> Dialog {
        use models::{ComputeTopUp as TopUp, money};
        let wallet = models::global_compute(cx);
        let w = wallet.read(cx);
        let d = sheet(
            "billing-credit",
            tr("native.billing.personal"),
            "wallet",
            t.info,
        );
        let bound = w.matches_account(cx);
        #[cfg(feature = "dev-capture")]
        let bound = bound || self.plan_page.lab.is_some();
        if !bound {
            return d
                .child(tr("agent.compute.paymentUnavailable"))
                .footer(self.cancel_prompt(cx))
                .footer(
                    secondary("billing-wallet-refresh", "agent.compute.refreshBalance")
                        .on_click(cx.listener(|s, _, _, cx| s.refresh_compute_now(true, cx))),
                );
        }
        if matches!(w.top_up, TopUp::Waiting | TopUp::NotYet) {
            let resume = |reopen| {
                cx.listener(move |s, _, _, cx| {
                    if !s.billing_prompt_current(cx) {
                        return;
                    }
                    if let Some(p) = s.billing_prompt.as_mut() {
                        p.submitted = true;
                    }
                    models::global_compute(cx).update(cx, |w, cx| w.resume_top_up(reopen, cx));
                })
            };
            return d
                .when(w.top_up == TopUp::Waiting, |d| {
                    d.child(status("agent.compute.topUpWaiting", t))
                })
                .when(w.top_up == TopUp::NotYet, |d| {
                    d.child(text(tr("agent.compute.topUpNotYet"), 13., 20., t.warning))
                        .child(
                            action(
                                "billing-wallet-recheck",
                                tr("native.billing.check"),
                                V::Ghost,
                            )
                            .on_click(resume(false)),
                        )
                })
                .child(fine(tr("native.billing.noRepeat"), t))
                .footer(self.cancel_prompt(cx))
                .footer(
                    secondary("billing-wallet-reopen", "native.plan.reopenPayment")
                        .trailing(more())
                        .on_click(resume(true)),
                );
        }
        if p.submitted && w.pending && !w.checkout_failed && !matches!(w.top_up, TopUp::Credited(_))
        {
            return d
                .child(status("agent.compute.topUpWaiting", t))
                .footer(self.cancel_prompt(cx));
        }
        if p.submitted
            && let TopUp::Credited(credited) = w.top_up
        {
            return d
                .child(heads(
                    tf(
                        "agent.compute.topUpCredited",
                        &[("amount", money(credited).into())],
                    ),
                    tr("native.billing.manualSend"),
                    t,
                ))
                .footer(self.cancel_prompt(cx));
        }
        let balance = w
            .balance
            .map(|b| money(b.available_micro_usd))
            .unwrap_or_else(|| "—".into());
        #[cfg(feature = "dev-capture")]
        let balance = if self.plan_page.lab.is_some() {
            money(420_000)
        } else {
            balance
        };
        let mut d = d
            .child(heads(
                tr("native.billing.creditTitle"),
                tr("native.billing.creditBody"),
                t,
            ))
            .child(row(
                tr("agent.compute.availableBalance"),
                text(balance, 13., 20., t.text),
                t,
            ));
        let packs: Vec<_> = w
            .catalog
            .iter()
            .flat_map(|c| &c.packs)
            .filter(|p| p.price_cents > 0)
            .collect();
        #[cfg(feature = "dev-capture")]
        let lab_pack = crate::workspace::model_connections::wallet::Pack {
            id: "fixture".into(),
            price_cents: 500,
        };
        #[cfg(feature = "dev-capture")]
        let packs = if self.plan_page.lab.is_some() {
            vec![&lab_pack]
        } else {
            packs
        };
        let selected = packs
            .iter()
            .find(|a| Some(&a.id) == p.pack.as_ref())
            .or_else(|| packs.first());
        let mut cards = div()
            .grid()
            .grid_cols(packs.len().clamp(1, 3) as u16)
            .gap(px(8.));
        for (index, pack) in packs.iter().enumerate() {
            let id = pack.id.clone();
            let amount = f::currency_amount(pack.price_cents, "USD");
            cards = cards.child(
                choice(
                    format!("credit-pack-{index}"),
                    amount.clone(),
                    selected.is_some_and(|a| a.id == id),
                    t,
                )
                .items_center()
                .child(text(amount, 17., 22., t.text).font_weight(FontWeight::MEDIUM))
                .child(text(tr("native.billing.once"), 12., 16., t.subtle))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(p) = &mut s.billing_prompt {
                        p.pack = Some(id.clone());
                        cx.notify();
                    }
                })),
            );
        }
        d = d
            .child(cards)
            .child(fine(tr("native.billing.creditFine"), t))
            .footer(self.cancel_prompt(cx));
        if w.checkout_failed {
            d = d.child(text(
                tr("agent.compute.checkoutUnavailable"),
                13.,
                20.,
                t.danger,
            ));
        }
        let ready = w.signed_in() && w.balance.is_some() && w.error_code().is_none();
        #[cfg(feature = "dev-capture")]
        let ready = ready || self.plan_page.lab.is_some();
        if let Some(pack) = selected.filter(|_| ready) {
            let id = pack.id.clone();
            let amount = pack.price_cents;
            d.footer(
                action(
                    "billing-top-up",
                    tf(
                        "agent.compute.topUp",
                        &[("amount", f::currency_amount(amount, "USD").into())],
                    ),
                    V::Solid,
                )
                .trailing(more())
                .disabled(w.pending)
                .on_click(cx.listener(move |s, _, _, cx| {
                    if !s.billing_prompt_current(cx) {
                        return;
                    }
                    models::global_compute(cx).update(cx, |w, cx| {
                        if !w.pending
                            && w.matches_account(cx)
                            && w.error_code().is_none()
                            && !matches!(w.top_up, TopUp::Waiting | TopUp::NotYet)
                            && w.catalog
                                .iter()
                                .flat_map(|c| &c.packs)
                                .any(|pack| pack.id == id && pack.price_cents == amount)
                        {
                            if let Some(p) = &mut s.billing_prompt {
                                p.submitted = true;
                            }
                            w.checkout(id.clone(), cx);
                        }
                    });
                })),
            )
        } else {
            d.child(if w.pending {
                tr("native.billing.loading")
            } else {
                tr("agent.compute.paymentUnavailable")
            })
            .footer(
                secondary("billing-wallet-refresh", "agent.compute.refreshBalance")
                    .disabled(w.pending)
                    .on_click(cx.listener(|s, _, _, cx| s.refresh_compute_now(true, cx))),
            )
        }
    }
}
fn meter_label(used: f64, total: f64) -> String {
    format!("{}/{} h", f::hours(used), f::hours(total))
}
#[allow(clippy::too_many_arguments)]
fn option(
    id: &'static str,
    title: &str,
    note: &'static str,
    hours: f64,
    cents: i64,
    currency: &str,
    on: bool,
    t: Theme,
) -> gpui_kit::base::Button {
    let title = format!("{title} · {} h", f::hours(hours));
    choice(id, title.clone(), on, t).w_full().flex_none().child(
        h_flex()
            .w_full()
            .min_w_0()
            .items_start()
            .gap(px(10.))
            .child(div().pt(px(2.)).child(radio(on, t)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(text(title, 13., 20., t.text).font_weight(FontWeight::MEDIUM))
                    .child(fine(note, t)),
            )
            .child(
                text(
                    format!(
                        "{} {}",
                        f::currency_amount(cents, currency),
                        tr("native.plan.perMonthUnit")
                    ),
                    13.,
                    20.,
                    t.text,
                )
                .font_weight(FontWeight::MEDIUM),
            ),
    )
}
