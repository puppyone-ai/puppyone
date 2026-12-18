//! Contextual prompts share Plan's scoped controller and the personal wallet.
//! No parallel checkout client, URL parsing, or local charge calculation.
#[cfg(feature = "dev-capture")]
mod lab;
#[cfg(test)]
#[path = "../../../../../../../tests/regression/settings/unit/po_app/settings/main/plan/prompt.rs"]
mod unit_tests;
mod views;
use super::{SettingsWorkspaceSurface as Surface, Target, format as f};
use crate::features::{
    cloud::{self, PlanSnapshot},
    flags, model_connections as models,
    settings::{Page, SettingsEvent},
};
use crate::workspace::{
    cloud::{
        billing::{self, Operation, Quote},
        pricing::{self, AddOnKind, AddOnOffer, PlanId},
    },
    machine::ConnectionTarget,
};
use gpui::*;
use std::rc::Rc;

pub(crate) enum BillingIntent {
    Screen {
        target: ConnectionTarget,
        name: String,
    },
    Hours(String),
    Unresolved,
    Seats {
        operation: String,
        seats: u64,
    },
    Stop,
    Credit,
}
use BillingIntent::*;
pub(crate) type Resume = Rc<dyn Fn(&mut App)>;

pub(crate) struct Prompt {
    intent: BillingIntent,
    namespace: String,
    org: Option<String>,
    resume: Option<Resume>,
    focus: FocusHandle,
    seeded: bool,
    submitted: bool,
    complete: bool,
    pack: Option<String>,
    refresh: Option<Task<()>>,
}

impl Prompt {
    pub(super) fn submission(&self) -> Option<FocusHandle> {
        (self.submitted && self.org.is_some()).then(|| self.focus.clone())
    }
    pub(super) fn seat_operation(&self) -> Option<String> {
        match &self.intent {
            Seats { operation, .. } => Some(operation.clone()),
            _ => None,
        }
    }
}

/// A browser return or an unrelated operation ending is not proof of payment.
pub(super) enum Receipt {
    Plan { id: String, quote: Box<Quote> },
    Pack { id: String, quantity: u64 },
}
#[derive(PartialEq, Debug)]
enum Outcome {
    Waiting,
    Applied,
    Failed,
}
impl Receipt {
    fn outcome(&self, snapshot: &PlanSnapshot, operations: &[Operation]) -> Outcome {
        if let Self::Plan { id, quote } = self {
            let Some(op) = operations.iter().find(|op| &op.id == id && op.terminal) else {
                return Outcome::Waiting;
            };
            if op.state != "succeeded"
                || !billing::operation_matches(op, quote, &quote.org_id, Some(id))
            {
                return Outcome::Failed;
            }
        }
        let Some(summary) = snapshot.summary.as_ref().filter(|s| {
            !snapshot.loading
                && !snapshot.error
                && snapshot.can_manage_billing == Some(true)
                && Some(&s.org_id) == snapshot.organization.as_ref()
        }) else {
            return Outcome::Waiting;
        };
        let applied = match self {
            Self::Plan { quote, .. } => {
                summary.org_id == quote.org_id
                    && summary.plan_id == quote.target_plan_id
                    && summary.seat_quantity == quote.target_seats
                    && matches!(
                        summary.status.as_str(),
                        "active" | "change_pending" | "cancel_scheduled"
                    )
            }
            Self::Pack { id, quantity } => summary
                .add_ons
                .iter()
                .flatten()
                .any(|p| &p.add_on_id == id && p.quantity == *quantity && p.status == "active"),
        };
        if applied {
            Outcome::Applied
        } else {
            Outcome::Waiting
        }
    }
}

pub(crate) fn usage_summary(snapshot: &PlanSnapshot) -> Vec<(&'static str, String, f64, f64)> {
    let mut rows = Vec::new();
    if snapshot.can_manage_billing != Some(true) || snapshot.error {
        return rows;
    }
    let hours = pricing::resolve_agent_hours(snapshot.usage.as_ref());
    if let (Some(used), Some(total)) = (hours.used, hours.total.filter(|n| *n > 0.)) {
        rows.push((
            "native.plan.computerHours",
            format!("{} / {} h", f::hours(used), f::hours(total)),
            used,
            total,
        ));
    }
    if let Some(storage) = snapshot.usage.as_ref().map(|u| &u.storage)
        && let Some(total) = storage.limit_bytes.filter(|n| *n > 0)
    {
        rows.push((
            "settings.plan.storageLabel",
            format!(
                "{} / {}",
                f::storage(storage.logical_bytes),
                f::storage(total)
            ),
            storage.logical_bytes as f64,
            total as f64,
        ));
    }
    rows
}

fn hour_pack(snapshot: &PlanSnapshot) -> Option<(AddOnOffer, u64)> {
    let summary = snapshot.summary.as_ref().filter(|s| {
        s.status == "active"
            && !s.cancel_at_period_end
            && s.pending_plan_id.is_none()
            && s.pending_seat_quantity.is_none()
    })?;
    let view = pricing::resolve_catalog(snapshot.catalog.as_ref());
    let pack = view.add_ons.into_iter().find(|p| {
        p.kind == AddOnKind::Hours
            && p.catalog_add_on.is_some()
            && p.available_on.contains(&summary.plan_id)
            && p.hours > 0.
            && p.price_cents > 0
    })?;
    let mut held = 0;
    for item in summary
        .add_ons
        .iter()
        .flatten()
        .filter(|p| p.add_on_id == pack.id && p.quantity > 0)
    {
        if held != 0 || item.status != "active" || item.cancel_at_period_end {
            return None;
        }
        held = item.quantity;
    }
    (held < pack.max_quantity.max(0) as u64).then_some((pack, held))
}

fn seat_offer(snapshot: &PlanSnapshot) -> Option<pricing::PlanOffer> {
    let summary = snapshot.summary.as_ref()?;
    if !summary.seat_changes_available
        || summary.status != "active"
        || summary.cancel_at_period_end
        || summary.pending_plan_id.is_some()
        || summary.pending_seat_quantity.is_some()
    {
        return None;
    }
    pricing::resolve_catalog(snapshot.catalog.as_ref())
        .plans
        .into_iter()
        .find(|p| {
            p.purchasable
                && p.price_cents > 0
                && p.agent_hours > 0.
                && p.catalog_plan.as_ref().is_some_and(|offer| {
                    offer.id == summary.plan_id
                        && offer
                            .seats
                            .maximum
                            .is_none_or(|n| summary.seat_quantity < n)
                })
        })
}
fn pending_activation(operations: &[Operation], id: &str, seats: u64) -> bool {
    operations.iter().any(|o| {
        o.id == id
            && o.kind == "member_activation"
            && !o.terminal
            && o.action_required
            && o.target_seat_quantity == Some(seats)
    })
}
fn namespace(cx: &App) -> Option<String> {
    let (broker, _) = cloud::account::broker_and_binding(cx)?;
    broker
        .signed_in_binding()
        .as_ref()
        .map(cloud::billing_namespace)
}
impl Surface {
    pub(in crate::features::settings) fn space_prompt_open(&self) -> bool {
        self.billing_prompt
            .as_ref()
            .is_some_and(|p| p.org.is_some())
    }
    pub(in crate::features::settings) fn billing_prompt_current(&self, cx: &App) -> bool {
        let Some(p) = self.billing_prompt.as_ref() else {
            return false;
        };
        #[cfg(feature = "dev-capture")]
        if self.plan_page.lab.is_some() {
            return true;
        }
        flags::payments_enabled(&self.preferences, cx)
            && Some(&p.namespace) == namespace(cx).as_ref()
            && p.org.as_ref().is_none_or(|id| {
                self.settings_machine(cx).is_some_and(|m| &m.id == id)
                    && self.plan_org().as_ref() == Some(id)
                    && match &p.intent {
                        Hours(project)
                        | Screen {
                            target: ConnectionTarget::Cloud(project),
                            ..
                        } => cloud::owner_of(project, cx).as_ref() == Some(id),
                        Screen {
                            target: ConnectionTarget::Remote(_),
                            ..
                        } => self.personal_space(cx).as_ref() == Some(id),
                        _ => true,
                    }
            })
    }
    pub(crate) fn open_billing(
        &mut self,
        intent: BillingIntent,
        resume: Option<Resume>,
        cx: &mut Context<Self>,
    ) {
        if self.billing_prompt.is_some() || !flags::payments_enabled(&self.preferences, cx) {
            return;
        }
        let Some(ns) = namespace(cx) else { return };
        let org = match &intent {
            Credit | Unresolved => None,
            Screen {
                target: ConnectionTarget::Local,
                ..
            } => return,
            Hours(project)
            | Screen {
                target: ConnectionTarget::Cloud(project),
                ..
            } => {
                // Never fall back to a different (e.g. personal) space for a Cloud resource.
                let Some(org) = cloud::owner_of(project, cx) else {
                    self.show_unresolved(cx);
                    return;
                };
                Some(org)
            }
            Screen {
                target: ConnectionTarget::Remote(_),
                ..
            } => {
                let Some(org) = self.personal_space(cx) else {
                    self.show_unresolved(cx);
                    return;
                };
                Some(org)
            }
            Seats { .. } | Stop => self.plan_org(),
        };
        if !matches!(intent, Credit) {
            let Some(id) = org.as_ref() else { return };
            if self
                .settings_machine(cx)
                .as_ref()
                .is_none_or(|m| &m.id != id)
            {
                self.requested_space = Some(id.clone());
                self.follow_space(cx);
            }
            if self.plan_scope_context(cx) != Some((ns.clone(), id.clone())) {
                self.show_unresolved(cx);
                return;
            }
        }
        self.install_prompt(intent, ns, org, resume, cx);
        match &self.billing_prompt.as_ref().unwrap().intent {
            Credit => {
                let wallet = models::global_compute(cx);
                if matches!(
                    wallet.read(cx).top_up,
                    models::ComputeTopUp::Waiting | models::ComputeTopUp::NotYet
                ) && wallet.read(cx).matches_account(cx)
                {
                    self.billing_prompt.as_mut().unwrap().submitted = true;
                }
                self.refresh_compute_now(true, cx);
            }
            Stop => self.plan_page.controller.confirming_stop = true,
            Seats { .. } => self.sync_prompt(cx),
            _ => {
                let changed = self.plan_page.context != self.plan_scope_context(cx);
                self.plan_page.controller.operations_loaded = None;
                self.load_plan(true, cx);
                if !changed {
                    self.load_operations(cx);
                }
            }
        }
    }
    fn show_unresolved(&mut self, cx: &mut Context<Self>) {
        let Some(ns) = namespace(cx) else { return };
        self.install_prompt(Unresolved, ns, None, None, cx);
    }
    fn install_prompt(
        &mut self,
        intent: BillingIntent,
        namespace: String,
        org: Option<String>,
        resume: Option<Resume>,
        cx: &mut Context<Self>,
    ) {
        self.billing_prompt = Some(Prompt {
            intent,
            namespace,
            org,
            resume,
            focus: cx.focus_handle(),
            seeded: false,
            submitted: false,
            complete: false,
            pack: None,
            refresh: None,
        });
        cx.emit(SettingsEvent::Billing(true));
        cx.notify();
    }
    /// Each rendering of a prompt has its own focus handle. A late response
    /// can still settle the operation, but can never take over another task.
    pub(super) fn submitted_prompt(&self) -> Option<FocusHandle> {
        self.billing_prompt.as_ref().and_then(Prompt::submission)
    }
    pub(crate) fn dismiss_billing(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.billing_prompt.take() {
            if p.org.is_some() {
                self.plan_page.controller.confirming_stop = false;
                self.plan_page.controller.receipt = None;
                if p.seeded && !p.complete && self.plan_page.controller.polling.is_none() {
                    self.close_change(cx);
                }
            }
            cx.emit(SettingsEvent::Billing(false));
            cx.notify();
        }
    }
    fn compare_plans(&mut self, cx: &mut Context<Self>) {
        if !self.billing_prompt_current(cx) {
            return;
        }
        self.dismiss_billing(cx);
        self.select_page(Page::Plan, cx);
        cx.emit(SettingsEvent::ComparePlans);
    }
    fn continue_task(&mut self, cx: &mut Context<Self>) {
        if !self.billing_prompt_current(cx) {
            return;
        }
        if self.plan_page.snapshot.error || self.plan_page.snapshot.can_manage_billing != Some(true)
        {
            self.dismiss_billing(cx);
            return;
        }
        let resume = self
            .billing_prompt
            .as_ref()
            .filter(|p| p.complete)
            .and_then(|p| p.resume.clone());
        self.dismiss_billing(cx);
        if let Some(run) = resume {
            run(cx);
        }
    }
    fn pick_seat(&mut self, seats: u64, cx: &mut Context<Self>) {
        let c = &mut self.plan_page.controller;
        if c.acting || c.polling.is_some() || c.add_on.pending {
            return;
        }
        c.target = Some(Target::People);
        c.seats = seats;
        c.quote = None;
        c.error = None;
        self.quote_seats(cx);
        cx.notify();
    }
    /// Called after either half of the initial read, and on every settlement.
    pub(super) fn sync_prompt(&mut self, cx: &mut Context<Self>) {
        if !self.space_prompt_open() || !self.billing_prompt_current(cx) {
            return;
        }
        let page = &mut self.plan_page;
        let c = &mut page.controller;
        let p = self.billing_prompt.as_mut().unwrap();
        if matches!(p.intent, Stop) || p.complete {
            return;
        }
        if let Some(receipt) = &c.receipt {
            match receipt.outcome(&page.snapshot, &c.operations) {
                Outcome::Failed => {
                    c.error = Some("cloud.billing.changeFailed");
                    c.receipt = None;
                    c.checkout_url = None;
                    p.submitted = false;
                    p.refresh = None;
                }
                Outcome::Applied => {
                    c.receipt = None;
                    c.checkout_url = None;
                    p.refresh = None;
                    p.complete = true;
                    // Only an explicitly requested personal-device stream may auto-resume.
                    if p.submitted
                        && matches!(
                            &p.intent,
                            Screen {
                                target: ConnectionTarget::Remote(_),
                                ..
                            }
                        )
                        && p.resume.is_some()
                    {
                        p.refresh = Some(cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(3))
                                .await;
                            let _ = this.update(cx, |s, cx| s.continue_task(cx));
                        }));
                    }
                }
                Outcome::Waiting if c.polling.is_none() && p.refresh.is_none() => {
                    // Add-ons have no Cloud operation; settlement can also lag an operation.
                    p.refresh = Some(cx.spawn(async move |this, cx| {
                        for n in 0..30 {
                            cx.background_executor().timer(billing::poll_delay(n)).await;
                            if !this
                                .update(cx, |s, cx| {
                                    if !s.billing_prompt_current(cx)
                                        || s.plan_page.controller.receipt.is_none()
                                    {
                                        return false;
                                    }
                                    if !s.plan_page.snapshot.loading {
                                        s.load_plan(true, cx);
                                    }
                                    true
                                })
                                .unwrap_or(false)
                            {
                                break;
                            }
                        }
                    }));
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        if p.seeded
            || c.acting
            || c.polling.is_some()
            || c.add_on.pending
            || c.add_on.expected.is_some()
            || c.operations_loaded != Some(true)
            || page.snapshot.loading
            || page.snapshot.error
            || page.snapshot.can_manage_billing != Some(true)
            || page.snapshot.catalog_unavailable
            || c.disabled
        {
            return;
        }
        let Some(summary) = page.snapshot.summary.as_ref() else {
            return;
        };
        p.seeded = true;
        if let Seats {
            ref operation,
            seats,
        } = p.intent
        {
            if pending_activation(&c.operations, operation, seats) {
                self.pick_seat(seats, cx);
            }
            return;
        }
        if matches!(summary.status.as_str(), "free" | "revoked") {
            let view = pricing::resolve_catalog(page.snapshot.catalog.as_ref());
            if let Some(offer) = view.plans.iter().find(|p| {
                p.purchasable
                    && p.price_cents > 0
                    && p.catalog_plan.is_some()
                    && p.id != PlanId::Free
            }) {
                self.choose_plan(offer.id, cx);
            }
        } else if matches!(p.intent, Hours(_))
            && summary.status == "active"
            && !summary.cancel_at_period_end
            && summary.pending_plan_id.is_none()
        {
            c.target = None;
            c.quote = None;
            if hour_pack(&page.snapshot).is_none() && seat_offer(&page.snapshot).is_some() {
                let seats = summary.seat_quantity.saturating_add(1);
                self.pick_seat(seats, cx);
            }
        }
    }
    fn submit_prompt(&mut self, cx: &mut Context<Self>) {
        #[cfg(feature = "dev-capture")]
        if self.plan_page.lab.is_some() {
            return;
        }
        if !self.billing_prompt_current(cx) {
            return;
        }
        let Some(p) = &mut self.billing_prompt else {
            return;
        };
        let page = &self.plan_page;
        let c = &page.controller;
        if c.acting
            || c.polling.is_some()
            || c.receipt.is_some()
            || c.add_on.pending
            || c.add_on.expected.is_some()
            || page.snapshot.loading
            || page.snapshot.error
            || page.snapshot.catalog_unavailable
            || page.snapshot.can_manage_billing != Some(true)
            || c.disabled
            || c.operations_loaded != Some(true)
            || !p.seeded
            || p.complete
        {
            return;
        }
        let Some(summary) = page.snapshot.summary.as_ref() else {
            return;
        };
        if matches!(p.intent, Hours(_))
            && c.target.is_none()
            && summary.status == "active"
            && let Some((pack, held)) = hour_pack(&page.snapshot)
        {
            p.submitted = true;
            self.draft_add_on(pack.id, held + 1, held, cx);
            self.confirm_add_on(cx);
            return;
        }
        let Some(q) = &c.quote else {
            self.requote(cx);
            return;
        };
        if !billing::quote_live(q, chrono::Utc::now()) {
            self.plan_page.controller.quote = None;
            self.requote(cx);
            return;
        }
        let view = pricing::resolve_catalog(page.snapshot.catalog.as_ref());
        let offer = view.plans.iter().find(|o| {
            o.catalog_plan
                .as_ref()
                .is_some_and(|plan| plan.id == q.target_plan_id)
        });
        let valid_offer = offer.is_some_and(|o| {
            o.purchasable
                && o.price_cents > 0
                && o.currency == q.currency
                && q.target_amount_cents > 0
        }) && q.effective.as_deref() != Some("next_period")
            && !q.quote_id.is_empty();
        let checkout = matches!(summary.status.as_str(), "free" | "revoked")
            && q.application_mode == "checkout";
        let seat_change = summary.status == "active"
            && q.target_plan_id == summary.plan_id
            && q.application_mode == "seat_change";
        let ok = valid_offer
            && match c.target {
                Some(Target::Plan(id)) => checkout && offer.is_some_and(|o| o.id == id),
                Some(Target::People) => {
                    summary.seat_changes_available
                        && q.target_seats > summary.seat_quantity
                        && match &p.intent {
                            Seats { operation, seats } => {
                                (checkout || seat_change)
                                    && pending_activation(&c.operations, operation, *seats)
                                    && c.quoted_operation.as_ref() == Some(operation)
                                    && *seats == q.target_seats
                            }
                            Hours(_) => {
                                seat_change
                                    && c.quoted_operation.is_none()
                                    && seat_offer(&page.snapshot).is_some()
                                    && q.target_seats == summary.seat_quantity.saturating_add(1)
                            }
                            _ => false,
                        }
                }
                _ => false,
            };
        if !ok || q.target_seats != c.seats || q.org_id != summary.org_id {
            self.plan_page.controller.error = Some(billing::MISMATCH);
            cx.notify();
            return;
        }
        p.submitted = true;
        self.confirm_quote(cx);
    }
}
