//! Settings › Plan (`SeatsSettingsView`, `CloudPlans`, `useAccountPlan`,
//! `useCloudBillingController`): what the Settings space is on, what it has
//! used, and what else it could be on. The readings are Settings' own
//! (`features::cloud::billing`); the controller quotes, confirms and watches
//! changes. Desktop never computes a charge: every change is quoted by the
//! server, confirmed by the person, and finished in the browser, and the
//! plan changes when the server says so, never when the browser comes back.
//! One change is confirmed at a time, where it was asked for (`Target`).
mod format;
mod hours;
pub(crate) mod prompt;
mod view;

use super::super::settings_workspace_surface::SettingsWorkspaceSurface;
use crate::features::cloud::{
    PlanSnapshot, billing_namespace, cached_billing, fetch_billing, settle_billing,
};
use po_client::cloud_access::{
    billing::{self, Keys, Operation, Plan, Quote},
    pricing::{self, PlanId},
    services::Error,
};
use gpui::{prelude::*, *};

/// `useCloudBillingController`'s state for one space: operations seen,
/// the quote on the page and the action under way.
#[derive(Default)]
struct Controller {
    operations: Vec<Operation>,
    operations_loaded: Option<bool>,
    operations_loading: bool,
    operations_read: u64,
    receipt: Option<prompt::Receipt>,
    quote: Option<Quote>,
    /// The member change a seat quote settles.
    quoted_operation: Option<String>,
    /// The people the Team stepper reads; a quote always asks for this.
    seats: u64,
    /// What `seats` was last seeded from (`onTeam`, seats held, minimum).
    seeded_for: Option<(bool, u64, u64)>,
    acting: bool,
    error: Option<&'static str>,
    /// Hosted subscriptions answered as switched off: nothing sells.
    disabled: bool,
    polling: Option<String>,
    poll_epoch: u64,
    /// Window activation wakes the same sequential watcher; it never starts
    /// a second request while the first one is still being answered.
    poll_wake: Option<async_channel::Sender<()>>,
    keys: Keys,
    /// The change being confirmed, and so where its confirmation shows.
    target: Option<Target>,
    /// The people changed while a quote was being asked for: ask again
    /// once that reply lands.
    requote: bool,
    /// The checkout opened for the change under way, to open it again.
    checkout_url: Option<String>,
    /// Customer Portal was opened in the browser: force a fresh read when the
    /// window regains focus so card/cancellation changes bypass the 30 s cache.
    portal_opened: bool,
    confirming_stop: bool,
    stop_requested: bool,
    resume_requested: bool,
    confirming_legacy: Option<&'static str>,
}
/// Where a change is confirmed: in the row of the plan it moves to, in the
/// current plan's people panel, or beside the scheduled change it keeps
/// from happening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Plan(PlanId),
    People,
    Keep,
}
#[derive(Default)]
pub(in crate::features::settings) struct PlanPage {
    /// The session namespace and the space the readings belong to.
    context: Option<(String, String)>,
    snapshot: PlanSnapshot,
    /// Read freshness changes on every refresh; action ownership changes only
    /// when the account/space is replaced or Payments is disabled.
    epoch: u64,
    scope_epoch: u64,
    controller: Controller,
    /// Captures: `#cloud-plans-visual-smoke`'s space, signed in, with its
    /// fixed readings; nothing is read.
    #[cfg(feature = "dev-capture")]
    lab: Option<po_client::cloud_access::organizations::OrganizationMembership>,
}

impl SettingsWorkspaceSurface {
    /// The billing client and the space Plan reads: payments on, signed in,
    /// a space chosen.
    fn plan_scope(&self, cx: &App) -> Option<(billing::Client, String, String)> {
        if !crate::features::flags::payments_enabled(&self.preferences, cx) {
            return None;
        }
        let (_, binding) = crate::features::cloud::account::broker_and_binding(cx)?;
        let org = self.settings_organization(cx)?.id;
        Some((
            crate::features::cloud::billing_client(cx)?,
            billing_namespace(&binding),
            org,
        ))
    }
    pub(in crate::features::settings) fn plan_scope_context(
        &self,
        cx: &App,
    ) -> Option<(String, String)> {
        self.plan_scope(cx).map(|(_, ns, org)| (ns, org))
    }
    pub(in crate::features::settings) fn plan_context(&self) -> Option<&(String, String)> {
        #[cfg(feature = "dev-capture")]
        if self.plan_page.lab.is_some() {
            return None;
        }
        self.plan_page.context.as_ref()
    }
    /// Whether this page's scope and the auth broker's live signed-in binding
    /// still match `scope_epoch` and `namespace`. Reading the broker's live
    /// binding prevents stale async replies from taking effect if they wake
    /// before `CloudAccount`'s async observer has processed an account swap.
    fn plan_scope_current(&self, scope_epoch: u64, namespace: &str, cx: &App) -> bool {
        if self.plan_page.scope_epoch != scope_epoch
            || self.plan_scope_context(cx).as_ref() != self.plan_context()
        {
            return false;
        }
        let Some((broker, _)) = crate::features::cloud::account::broker_and_binding(cx) else {
            return false;
        };
        broker
            .signed_in_binding()
            .is_some_and(|live| billing_namespace(&live) == namespace)
    }
    pub(in crate::features::settings) fn reset_plan(&mut self) {
        #[cfg(feature = "dev-capture")]
        if self.plan_page.lab.is_some() {
            return;
        }
        let epoch = self.plan_page.epoch + 1;
        let scope_epoch = self.plan_page.scope_epoch + 1;
        self.plan_page = PlanPage {
            epoch,
            scope_epoch,
            ..Default::default()
        };
    }
    /// Whether someone is signed in, and the space Plan is on.
    pub(super) fn plan_reader(
        &self,
        cx: &App,
    ) -> (
        bool,
        Option<po_client::cloud_access::organizations::OrganizationMembership>,
    ) {
        #[cfg(feature = "dev-capture")]
        if let Some(space) = &self.plan_page.lab {
            return (true, Some(space.clone()));
        }
        (
            crate::features::cloud::account::broker_and_binding(cx).is_some(),
            self.settings_organization(cx),
        )
    }
    /// Captures: `#cloud-plans-visual-smoke?state=<state>` (`free`, `team`,
    /// `enterprise`, `scheduled`, and `choose` or `waiting` for Team from
    /// Free), its readings as the harness fixes them over the published
    /// V4 catalog.
    #[cfg(feature = "dev-capture")]
    pub fn install_plan_lab(&mut self, state: &str, cx: &mut Context<Self>) {
        use serde_json::json;
        const GB: u64 = 1_000_000_000;
        let usage = |used: u64, granted: u64, bytes: u64, limit: u64| {
            // Agents hold a tenth of what is left while they run.
            let running = (granted - used) / 10;
            json!({
                "runtime": {"org_id": "o1", "available_units": granted - used - running,
                    "reserved_units": running, "granted_units": granted, "consumed_units": used,
                    "allowance": {"granted_units": granted, "consumed_units": used,
                        "reserved_units": running, "resets_at": "2027-01-01T00:00:00Z",
                        "unit_seconds": 60}},
                "storage": {"logical_bytes": bytes, "limit_bytes": limit, "percent": null,
                    "threshold_percent": 0},
            })
        };
        let plan = |id: &str, name: &str, cents: u64, history: u64, gb: u64| {
            json!({"id": id, "aliases": [], "name": name, "public": true, "purchasable": true,
                "currency": "USD", "price_per_seat_cents": cents,
                "seats": {"minimum": 1, "maximum": (cents == 2000).then_some(1)},
                "features": {"team.member_roles": true, "billing.consolidated": true},
                "runtime": {"fixed_units": 0, "units_per_seat": if cents == 2000 {2400} else {6000}},
                "fixed_limits": {"history.retention_days": history, "upload.max_single_file_bytes": GB},
                "per_seat_limits": {"projects.max": if cents == 2000 {5} else {20}, "storage.max_bytes": gb * GB}})
        };
        let catalog = json!({"schema_version": "1.2", "runtime": {"unit_seconds": 60},
            "plans": [
                {"id": "free", "aliases": [], "name": "Free", "public": true, "purchasable": false,
                    "currency": "USD", "price_per_seat_cents": 0,
                    "seats": {"minimum": 1, "maximum": 1},
                    "runtime": {"fixed_units": 300, "units_per_seat": 0}, "per_seat_limits": {},
                    "fixed_limits": {"projects.max": 1, "storage.max_bytes": GB, "upload.max_single_file_bytes": 100_000_000,
                        "history.retention_days": 30}},
                plan("team_v2", "Pro", 2000, 30, 10),
                plan("enterprise_v2", "Team", 4000, 365, 20)],
            "add_ons": []});
        let (summary, usage) = match state {
            "pro" => (
                json!({"org_id":"o1","plan_id":"team_v2","status":"active","seat_quantity":1,"portal_available":true,"seat_changes_available":true,"current_period_end":"2027-01-08T00:00:00Z","cancel_at_period_end":false}),
                usage(38 * 60, 40 * 60, 64 * GB / 10, 10 * GB),
            ),
            "team" | "people" | "enterprise" => (
                json!({"org_id":"o1","plan_id":"enterprise_v2","status":"active","seat_quantity":3,"portal_available":true,"seat_changes_available":true,"current_period_end":"2027-01-08T00:00:00Z","cancel_at_period_end":false}),
                usage(38 * 60, 300 * 60, 12 * GB, 60 * GB),
            ),
            "scheduled" => (
                json!({"org_id": "o1", "plan_id": "enterprise_v2", "status": "active", "seat_quantity": 3,
                    "portal_available": true,
                    "current_period_end": "2027-01-08T12:00:00Z", "pending_plan_id": "team_v2",
                    "pending_seat_quantity": 1, "pending_effective_at": "2027-01-08T12:00:00Z",
                    "cancel_at_period_end": false, "add_ons": []}),
                usage(30 * 60, 300 * 60, 12 * GB, 60 * GB),
            ),
            _ => (
                json!({"org_id": "o1", "plan_id": "free", "status": "free", "seat_quantity": 1}),
                usage(3 * 60, 5 * 60, 93 * GB / 100, GB),
            ),
        };
        self.plan_page = PlanPage {
            context: Some(("lab".into(), "o1".into())),
            snapshot: PlanSnapshot {
                catalog: serde_json::from_value(catalog).ok(),
                summary: serde_json::from_value(summary).ok(),
                usage: serde_json::from_value(usage).ok(),
                organization: Some("o1".into()),
                can_manage_billing: Some(true),
                ..Default::default()
            },
            lab: Some(
                po_client::cloud_access::organizations::OrganizationMembership {
                    id: "o1".into(),
                    name: "Acme Research".into(),
                    role: Some("owner".into()),
                    can_manage_space: true,
                    can_create_projects: true,
                    ..Default::default()
                },
            ),
            ..Default::default()
        };
        self.seed_seats();
        if state == "people" {
            let controller = &mut self.plan_page.controller;
            controller.target = Some(Target::People);
            controller.seats = 5;
            controller.quote = serde_json::from_value(json!({"quote_id": "lab", "org_id": "o1",
                "target_plan_id": "enterprise_v2", "target_seats": 5, "currency": "USD",
                "delta_amount_cents": 8000, "target_amount_cents": 20000,
                "application_mode": "seat_change", "effective": "now",
                "expires_at": "2099-01-01T00:00:00Z"}))
            .ok();
        }
        if matches!(state, "choose" | "waiting") {
            let controller = &mut self.plan_page.controller;
            controller.target = Some(Target::Plan(PlanId::Pro));
            controller.seats = 1;
            if state == "waiting" {
                controller.polling = Some("lab".into());
                controller.checkout_url = Some("https://polar.sh/checkout/lab".into());
            } else {
                controller.quote =
                    serde_json::from_value(json!({"quote_id": "lab", "org_id": "o1",
                    "target_plan_id": "team_v2", "target_seats": 1, "currency": "USD",
                    "delta_amount_cents": 2000, "target_amount_cents": 2000,
                    "application_mode": "checkout", "effective": "now",
                    "expires_at": "2099-01-01T00:00:00Z"}))
                    .ok();
            }
        }
        self.page = super::Page::Plan;
        cx.notify();
    }
    /// `useAccountPlan`: the space's readings, cached ones painted at once;
    /// `force` asks the server for all of them. A new space or session
    /// starts the controller over.
    pub(in crate::features::settings) fn load_plan(&mut self, force: bool, cx: &mut Context<Self>) {
        #[cfg(feature = "dev-capture")]
        if self.plan_page.lab.is_some() {
            return;
        }
        let Some((client, namespace, org)) = self.plan_scope(cx) else {
            self.reset_plan();
            self.plan_page.snapshot.loading = crate::features::cloud::current_memberships(cx)
                .is_some_and(|m| m.status() == crate::features::cloud::MachinesStatus::Loading);
            return;
        };
        let context = (namespace.clone(), org.clone());
        let cached = cached_billing(&namespace, &org, cx);
        let changed = self.plan_page.context.as_ref() != Some(&context);
        self.plan_page.epoch += 1;
        if changed {
            self.plan_page.scope_epoch += 1;
            self.plan_page.context = Some(context);
            self.plan_page.controller = Controller::default();
            self.plan_page.snapshot = cached.snapshot(&org);
        } else if self.plan_page.snapshot.summary.is_some() {
            self.plan_page.snapshot.loading = true;
            self.plan_page.snapshot.error = false;
        } else {
            self.plan_page.snapshot = cached.snapshot(&org);
        }
        let epoch = self.plan_page.epoch;
        let scope_epoch = self.plan_page.scope_epoch;
        let task = {
            let (client, org, cached) = (client.clone(), org.clone(), cached.clone());
            cx.background_spawn(async move { fetch_billing(&client, &org, &cached, force) })
        };
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            this.update(cx, |s, cx| {
                if s.plan_page.epoch != epoch || !s.plan_scope_current(scope_epoch, &namespace, cx)
                {
                    return;
                }
                s.plan_page.snapshot = settle_billing(&namespace, &org, cached, loaded, cx);
                if s.plan_page
                    .snapshot
                    .summary
                    .as_ref()
                    .is_some_and(|summary| summary.cancel_at_period_end || !summary.held())
                {
                    s.plan_page.controller.confirming_stop = false;
                    s.plan_page.controller.stop_requested = false;
                }
                if s.plan_page
                    .snapshot
                    .summary
                    .as_ref()
                    .is_some_and(|summary| !summary.cancel_at_period_end || !summary.held())
                {
                    s.plan_page.controller.resume_requested = false;
                }
                s.seed_seats();
                if s.space_prompt_open()
                    && s.plan_page.snapshot.can_manage_billing == Some(true)
                    && s.plan_page.controller.operations_loaded.is_none()
                    && !s.plan_page.controller.operations_loading
                {
                    s.load_operations(cx);
                }
                s.sync_prompt(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        if changed {
            self.load_operations(cx);
        }
        cx.notify();
    }
    /// Starts the Team stepper from what is held, and again whenever that
    /// changes, but never over a number the person is still choosing.
    fn seed_seats(&mut self) {
        let snapshot = &self.plan_page.snapshot;
        let view = pricing::resolve_catalog(snapshot.catalog.as_ref());
        let holding =
            pricing::resolve_holding(snapshot.summary.as_ref(), snapshot.catalog.as_ref());
        let minimum = view.plan(PlanId::Pro).map_or(1, |p| p.minimum_seats);
        let held = (holding.subscribed, holding.seats, minimum);
        let controller = &mut self.plan_page.controller;
        if controller.seeded_for != Some(held) {
            controller.seeded_for = Some(held);
            controller.seats = if holding.subscribed {
                holding.seats
            } else {
                minimum
            };
        }
    }
    pub(in crate::features::settings) fn plan_org(&self) -> Option<String> {
        self.plan_page.context.as_ref().map(|c| c.1.clone())
    }
    /// The operations under way for this space; one still in flight is
    /// watched, never repeated.
    fn load_operations(&mut self, cx: &mut Context<Self>) {
        if self.plan_page.snapshot.can_manage_billing == Some(false) {
            return;
        }
        let (Some(client), Some((namespace, org))) = (
            crate::features::cloud::billing_client(cx),
            self.plan_page.context.clone(),
        ) else {
            return;
        };
        let scope_epoch = self.plan_page.scope_epoch;
        let controller = &mut self.plan_page.controller;
        controller.operations_loading = true;
        controller.operations_read += 1;
        let read = controller.operations_read;
        let task = cx.background_spawn(async move { client.operations(&org) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |s, cx| {
                if !s.plan_scope_current(scope_epoch, &namespace, cx) || s.plan_org().is_none() {
                    return;
                }
                if read != s.plan_page.controller.operations_read {
                    return;
                }
                s.plan_page.controller.operations_loading = false;
                s.plan_page.controller.operations_loaded = Some(result.is_ok());
                if let Ok(incoming) = result {
                    let controller = &mut s.plan_page.controller;
                    // Let the watcher own terminal handling, including the forced reread.
                    let mut merged = billing::keep_ended(&controller.operations, incoming);
                    if let Some(id) = controller.receipt.as_ref().map(|r| &r.id)
                        && !merged.iter().any(|o| &o.id == id)
                        && let Some(op) = controller.operations.iter().find(|o| &o.id == id)
                    {
                        merged.push(op.clone());
                    }
                    controller.operations = merged;
                    let resume = billing::resumable(&controller.operations)
                        .or_else(|| {
                            controller.operations.iter().find(|o| {
                                o.kind == "member_activation"
                                    && o.state == "processing"
                                    && !o.terminal
                                    && o.quote_id.is_some()
                            })
                        })
                        .map(|o| o.id.clone());
                    if let (Some(id), None) = (resume, controller.polling.as_ref()) {
                        s.watch_operation(id, cx);
                    }
                }
                s.sync_prompt(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    /// `refreshAll`: what the server says now, after a change or a retry.
    fn refresh_plan(&mut self, cx: &mut Context<Self>) {
        self.plan_page.controller.error = None;
        self.load_plan(true, cx);
        self.load_operations(cx);
    }
    pub(in crate::features::settings) fn activate_plan(&mut self, cx: &mut Context<Self>) {
        let awaiting_portal = std::mem::take(&mut self.plan_page.controller.portal_opened);
        let force = awaiting_portal || self.space_prompt_open();
        self.load_plan(force, cx);
        if force {
            self.load_operations(cx);
        }
        if let Some(wake) = &self.plan_page.controller.poll_wake {
            let _ = wake.try_send(());
        }
    }
    fn plan_failed(&mut self, error: Error, otherwise: &'static str) {
        let controller = &mut self.plan_page.controller;
        match error {
            Error::BillingDisabled => controller.disabled = true,
            Error::Invalid(billing::FOREIGN | billing::MISMATCH) => {
                controller.error = Some(billing::MISMATCH)
            }
            _ => controller.error = Some(otherwise),
        }
    }
    /// `quotePlan`: asks the server for a quote; Desktop never computes a
    /// price.
    fn quote_plan(&mut self, plan: Plan, seats: u64, cx: &mut Context<Self>) {
        let (Some(client), Some((namespace, org))) = (
            crate::features::cloud::billing_client(cx),
            self.plan_page.context.clone(),
        ) else {
            return;
        };
        let controller = &mut self.plan_page.controller;
        if controller.acting || controller.polling.is_some() || !plan.purchasable {
            return;
        }
        // Grandfathered $20 customers can retain their existing quantity.
        let grandfathered = plan.id == "team_v2"
            && self
                .plan_page
                .snapshot
                .summary
                .as_ref()
                .is_some_and(|s| s.held() && s.plan_id == plan.id && seats <= s.seat_quantity);
        if !grandfathered && billing::clamp_seats(seats, &plan) != seats {
            return;
        }
        let intent = format!("plan-quote:{org}:{}:{seats}", plan.id);
        let key = controller.keys.key(&intent, "plan-quote");
        controller.acting = true;
        controller.error = None;
        controller.quote = None;
        controller.quoted_operation = None;
        let scope_epoch = self.plan_page.scope_epoch;
        let task =
            cx.background_spawn(async move { client.quote_plan(&org, &plan.id, seats, key) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |s, cx| {
                if !s.plan_scope_current(scope_epoch, &namespace, cx) {
                    return;
                }
                s.plan_page.controller.acting = false;
                match result {
                    Ok(quote) => {
                        s.plan_page.controller.keys.forget(&intent);
                        s.plan_page.controller.quote = Some(quote);
                    }
                    Err(error) => s.plan_failed(error, "cloud.billing.quoteFailed"),
                }
                if std::mem::take(&mut s.plan_page.controller.requote) {
                    s.requote(cx);
                }
                s.sync_prompt(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    /// `quoteSeats`: the people on the page for the plan held; a member
    /// change the server holds for that count is settled by it.
    fn quote_seats(&mut self, cx: &mut Context<Self>) {
        let (Some(client), Some((namespace, org))) = (
            crate::features::cloud::billing_client(cx),
            self.plan_page.context.clone(),
        ) else {
            return;
        };
        let available = self
            .plan_page
            .snapshot
            .summary
            .as_ref()
            .is_some_and(|s| s.seat_changes_available);
        let current_plan = self
            .plan_page
            .snapshot
            .summary
            .as_ref()
            .and_then(|s| {
                self.plan_page
                    .snapshot
                    .catalog
                    .as_ref()
                    .and_then(|c| c.plans.iter().find(|p| p.id == s.plan_id))
            })
            .cloned();
        let controller = &mut self.plan_page.controller;
        if controller.acting || controller.polling.is_some() || !available {
            return;
        }
        // A Free space may need two or more seats. Its existing maximum
        // must not shrink the request for a new paid subscription.
        let seats = current_plan
            .as_ref()
            .filter(|p| p.id != "free" && p.id != "team_v2")
            .map(|p| billing::clamp_seats(controller.seats, p))
            .unwrap_or_else(|| controller.seats.max(1));
        let linked = if let Some(prompt) = &self.billing_prompt {
            prompt.seat_operation()
        } else {
            billing::seat_operation(&controller.operations, seats).map(|o| o.id.clone())
        };
        let intent = format!(
            "seat-quote:{org}:{seats}:{}",
            linked.as_deref().unwrap_or("manual")
        );
        let key = controller.keys.key(&intent, "seat-quote");
        controller.acting = true;
        controller.error = None;
        controller.quote = None;
        controller.quoted_operation = linked.clone();
        let scope_epoch = self.plan_page.scope_epoch;
        let task =
            cx.background_spawn(
                async move { client.quote_seats(&org, seats, linked.as_deref(), key) },
            );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |s, cx| {
                if !s.plan_scope_current(scope_epoch, &namespace, cx) {
                    return;
                }
                s.plan_page.controller.acting = false;
                match result {
                    Ok(quote) => {
                        s.plan_page.controller.keys.forget(&intent);
                        s.plan_page.controller.quote = Some(quote);
                    }
                    Err(error) => s.plan_failed(error, "cloud.billing.quoteFailed"),
                }
                if std::mem::take(&mut s.plan_page.controller.requote) {
                    s.requote(cx);
                }
                s.sync_prompt(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    /// `confirmQuote`: the mutation by the quote's mode. A checkout's URL
    /// opens only after the answer matched what was quoted.
    fn confirm_quote(&mut self, cx: &mut Context<Self>) {
        let (Some(client), Some((namespace, org))) = (
            crate::features::cloud::billing_client(cx),
            self.plan_page.context.clone(),
        ) else {
            return;
        };
        let controller = &mut self.plan_page.controller;
        let Some(quote) = controller.quote.clone().filter(|q| {
            !controller.acting
                && controller.polling.is_none()
                && !self.plan_page.snapshot.error
                && self.plan_page.snapshot.can_manage_billing == Some(true)
                && q.org_id == org
                && q.target_seats == controller.seats
        }) else {
            return;
        };
        if !billing::quote_live(&quote, chrono::Utc::now()) {
            controller.quote = None;
            controller.error = Some(billing::EXPIRED);
            cx.notify();
            return;
        }
        let intent = format!(
            "quote-apply:{org}:{}:{}",
            quote.application_mode, quote.quote_id
        );
        let key = controller
            .keys
            .key(&intent, &quote.application_mode.clone());
        let expected = controller.quoted_operation.clone();
        let submitted = quote.clone();
        controller.acting = true;
        controller.error = None;
        let scope_epoch = self.plan_page.scope_epoch;
        let prompt_ticket = self.submitted_prompt();
        let task = cx.background_spawn(async move {
            let (url, returned, operation) = if quote.application_mode == "checkout" {
                let (url, returned, operation) =
                    client.checkout(&org, &quote, expected.as_deref(), key)?;
                (Some(url), returned, operation)
            } else {
                let (returned, operation) = client.apply(&org, &quote, expected.as_deref(), key)?;
                (None, returned, operation)
            };
            if !billing::same_quote(&returned, &quote, &org)
                || !billing::operation_matches(&operation, &quote, &org, expected.as_deref())
            {
                return Err(Error::Invalid(billing::MISMATCH));
            }
            Ok((url, operation))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |s, cx| {
                if !s.plan_scope_current(scope_epoch, &namespace, cx) {
                    return;
                }
                s.plan_page.controller.acting = false;
                match result {
                    Ok((url, operation)) => {
                        let from_prompt = prompt_ticket.is_some()
                            && prompt_ticket == s.submitted_prompt()
                            && s.billing_prompt_current(cx)
                            && s.plan_page.snapshot.can_manage_billing == Some(true);
                        let controller = &mut s.plan_page.controller;
                        if from_prompt {
                            controller.receipt = Some(prompt::Receipt {
                                id: operation.id.clone(),
                                quote: Box::new(submitted),
                            });
                        }
                        controller.keys.forget(&intent);
                        controller.quote = None;
                        if let Some(url) = url {
                            if prompt_ticket.is_none() || from_prompt {
                                cx.open_url(&url);
                            }
                            controller.checkout_url = Some(url);
                        }
                        controller.operations.retain(|o| o.id != operation.id);
                        let (id, ended) = (operation.id.clone(), operation.terminal);
                        controller.operations.push(operation);
                        // What ended is reread, not watched.
                        if ended {
                            let failed = controller
                                .operations
                                .last()
                                .is_some_and(|o| o.state != "succeeded");
                            s.change_ended();
                            s.refresh_plan(cx);
                            if failed {
                                s.plan_page.controller.error = Some("cloud.billing.changeFailed");
                            }
                        } else {
                            s.watch_operation(id, cx);
                        }
                    }
                    // The same intent keeps its key for a retry.
                    Err(error) => s.plan_failed(error, "cloud.billing.changeFailed"),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    /// Polls with backoff until the server says the change ended; only
    /// then is the space reread. Access lost ends the watch.
    fn watch_operation(&mut self, id: String, cx: &mut Context<Self>) {
        let (Some(client), Some((namespace, org))) = (
            crate::features::cloud::billing_client(cx),
            self.plan_page.context.clone(),
        ) else {
            return;
        };
        let controller = &mut self.plan_page.controller;
        if controller.polling.as_deref() == Some(id.as_str()) {
            return;
        }
        controller.polling = Some(id.clone());
        controller.poll_epoch += 1;
        let poll_epoch = controller.poll_epoch;
        let (wake, wakes) = async_channel::bounded(1);
        controller.poll_wake = Some(wake);
        let scope_epoch = self.plan_page.scope_epoch;
        cx.spawn(async move |this, cx| {
            let mut attempt = 0;
            loop {
                let timer = cx.background_executor().timer(billing::poll_delay(attempt));
                let wake = wakes.recv();
                futures_util::pin_mut!(timer, wake);
                if matches!(
                    futures_util::future::select(timer, wake).await,
                    futures_util::future::Either::Right((Err(_), _))
                ) {
                    break;
                }
                // Closing/replacing the page cancels a sleeping watch before
                // it sends anything, as well as rejecting a late reply.
                let current = this
                    .update(cx, |s, cx| {
                        s.plan_scope_current(scope_epoch, &namespace, cx)
                            && s.plan_page.controller.poll_epoch == poll_epoch
                            && s.plan_page.controller.polling.as_deref() == Some(id.as_str())
                    })
                    .unwrap_or(false);
                if !current {
                    break;
                }
                let (client, org, asked) = (client.clone(), org.clone(), id.clone());
                let result = cx
                    .background_spawn(async move { client.operation(&org, &asked) })
                    .await;
                let stop = this
                    .update(cx, |s, cx| {
                        if !s.plan_scope_current(scope_epoch, &namespace, cx)
                            || s.plan_page.controller.poll_epoch != poll_epoch
                            || s.plan_page.controller.polling.as_deref() != Some(id.as_str())
                        {
                            return true;
                        }
                        let stop = match result {
                            Ok(operation) => {
                                let operation = s
                                    .plan_page
                                    .controller
                                    .operations
                                    .iter()
                                    .find(|o| {
                                        o.id == operation.id && o.terminal && !operation.terminal
                                    })
                                    .cloned()
                                    .unwrap_or(operation);
                                let terminal = operation.terminal;
                                let failed = terminal && operation.state != "succeeded";
                                let controller = &mut s.plan_page.controller;
                                controller.operations.retain(|o| o.id != operation.id);
                                controller.operations.push(operation);
                                if terminal {
                                    controller.polling = None;
                                    s.change_ended();
                                    s.refresh_plan(cx);
                                    // What failed stays said through the reread.
                                    if failed {
                                        s.plan_page.controller.error =
                                            Some("cloud.billing.changeFailed");
                                    }
                                }
                                terminal
                            }
                            Err(Error::Invalid(billing::FOREIGN)) => {
                                s.plan_page.controller.polling = None;
                                s.plan_page.controller.error = Some(billing::MISMATCH);
                                true
                            }
                            Err(Error::Status(401 | 403 | 404)) => {
                                s.plan_page.controller.polling = None;
                                s.plan_page.controller.error = Some("cloud.billing.loadFailed");
                                true
                            }
                            Err(_) => false,
                        };
                        if stop {
                            s.plan_page.controller.poll_wake = None;
                        }
                        cx.notify();
                        stop
                    })
                    .unwrap_or(true);
                if stop {
                    break;
                }
                attempt += 1;
            }
        })
        .detach();
    }
    fn stop_renewal(&mut self, cx: &mut Context<Self>) {
        let (Some(client), Some((namespace, org))) = (
            crate::features::cloud::billing_client(cx),
            self.plan_page.context.clone(),
        ) else {
            return;
        };
        let controller = &mut self.plan_page.controller;
        if controller.acting || self.plan_page.snapshot.can_manage_billing != Some(true) {
            return;
        }
        if !controller.confirming_stop {
            controller.confirming_stop = true;
            cx.notify();
            return;
        }
        controller.confirming_stop = false;
        controller.acting = true;
        controller.error = None;
        let intent = format!("stop-renewal:{org}");
        let key = controller.keys.key(&intent, "stop-renewal");
        let scope_epoch = self.plan_page.scope_epoch;
        let task = cx.background_spawn(async move { client.stop_renewal(&org, key) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |s, cx| {
                if !s.plan_scope_current(scope_epoch, &namespace, cx) {
                    return;
                }
                s.plan_page.controller.acting = false;
                if result.is_ok() {
                    s.plan_page.controller.keys.forget(&intent);
                    s.plan_page.controller.stop_requested = true;
                    s.load_plan(true, cx);
                } else {
                    s.plan_page.controller.error = Some("native.plan.stopFailed");
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    /// Resume renewal on an ending paid subscription without leaving the app.
    /// Delinquent, disputed, or paused-sales spaces fail closed.
    fn resume_renewal(&mut self, cx: &mut Context<Self>) {
        let (Some(client), Some((namespace, org))) = (
            crate::features::cloud::billing_client(cx),
            self.plan_page.context.clone(),
        ) else {
            return;
        };
        let page = &mut self.plan_page;
        let controller = &mut page.controller;
        let view = pricing::resolve_catalog(page.snapshot.catalog.as_ref());
        let sellable = !page.snapshot.catalog_unavailable
            && !page.snapshot.error
            && view.authoritative
            && view.plans.iter().any(|p| p.purchasable)
            && !controller.disabled;
        let resumable = page.snapshot.summary.as_ref().is_some_and(|s| {
            s.held()
                && s.cancel_at_period_end
                && !matches!(s.status.as_str(), "past_due" | "disputed")
        });
        if controller.acting
            || controller.polling.is_some()
            || controller.resume_requested
            || page.snapshot.error
            || page.snapshot.loading
            || page.snapshot.can_manage_billing != Some(true)
            || !sellable
            || !resumable
        {
            return;
        }
        controller.acting = true;
        controller.error = None;
        let intent = format!("resume-renewal:{org}");
        let key = controller.keys.key(&intent, "resume-renewal");
        let scope_epoch = page.scope_epoch;
        let task = cx.background_spawn(async move { client.resume_renewal(&org, key) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |s, cx| {
                if !s.plan_scope_current(scope_epoch, &namespace, cx) {
                    return;
                }
                s.plan_page.controller.acting = false;
                if result.is_ok() {
                    s.plan_page.controller.keys.forget(&intent);
                    s.plan_page.controller.resume_requested = true;
                    s.load_plan(true, cx);
                } else {
                    s.plan_page.controller.error = Some("native.plan.resumeFailed");
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    /// An old independently renewing subscription must remain cancellable even
    /// when no products are on sale. No quantity selector or checkout URL.
    fn stop_legacy(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let (Some(client), Some((namespace, org))) = (
            crate::features::cloud::billing_client(cx),
            self.plan_page.context.clone(),
        ) else {
            return;
        };
        let page = &mut self.plan_page;
        let controller = &mut page.controller;
        if controller.acting
            || controller.polling.is_some()
            || page.snapshot.error
            || page.snapshot.loading
            || page.snapshot.can_manage_billing != Some(true)
            || !page.snapshot.summary.as_ref().is_some_and(|s| {
                s.org_id == org
                    && s.add_ons.iter().flatten().any(|a| {
                        a.add_on_id == id
                            && !a.cancel_at_period_end
                            && a.quantity > 0
                            && matches!(a.status.as_str(), "active" | "past_due")
                    })
            })
        {
            return;
        }
        if controller.confirming_legacy != Some(id) {
            controller.confirming_legacy = Some(id);
            cx.notify();
            return;
        }
        controller.confirming_legacy = None;
        controller.acting = true;
        controller.error = None;
        let intent = format!("retired-stop:{org}:{id}");
        let key = controller.keys.key(&intent, "retired-stop");
        let epoch = page.scope_epoch;
        let task = cx.background_spawn(async move { client.change_add_on(&org, id, 0, key) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |s, cx| {
                if !s.plan_scope_current(epoch, &namespace, cx) {
                    return;
                }
                s.plan_page.controller.acting = false;
                if result.is_err() {
                    s.plan_page.controller.error = Some("native.plan.stopFailed");
                }
                // Keep the same key until the provider confirms the scheduled end.
                s.load_plan(true, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    /// `openPortal`: invoices and payment methods live with the payment provider.
    fn open_portal(&mut self, cx: &mut Context<Self>) {
        let (Some(client), Some((namespace, org))) = (
            crate::features::cloud::billing_client(cx),
            self.plan_page.context.clone(),
        ) else {
            return;
        };
        let controller = &mut self.plan_page.controller;
        if controller.acting {
            return;
        }
        let intent = format!("portal:{org}");
        let key = controller.keys.key(&intent, "portal");
        controller.acting = true;
        controller.error = None;
        let scope_epoch = self.plan_page.scope_epoch;
        let task = cx.background_spawn(async move { client.portal(&org, key) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |s, cx| {
                if !s.plan_scope_current(scope_epoch, &namespace, cx) {
                    return;
                }
                s.plan_page.controller.acting = false;
                match result {
                    Ok(url) => {
                        s.plan_page.controller.keys.forget(&intent);
                        s.plan_page.controller.portal_opened = true;
                        cx.open_url(&url);
                    }
                    Err(error) => s.plan_failed(error, "cloud.billing.portalFailed"),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
    fn set_plan_seats(&mut self, seats: u64, cx: &mut Context<Self>) {
        let controller = &mut self.plan_page.controller;
        controller.seats = seats;
        controller.quote = None;
        self.requote(cx);
        cx.notify();
    }
    /// `Upgrade` / `Switch`: the plan's row opens and its price is asked
    /// for, for the people held (or the plan's fewest on Free).
    fn choose_plan(&mut self, id: PlanId, cx: &mut Context<Self>) {
        let snapshot = &self.plan_page.snapshot;
        let view = pricing::resolve_catalog(snapshot.catalog.as_ref());
        let holding =
            pricing::resolve_holding(snapshot.summary.as_ref(), snapshot.catalog.as_ref());
        let Some(offer) = view.plan(id) else { return };
        let seats = if !offer.per_person {
            1
        } else if holding.subscribed {
            holding.seats
        } else {
            offer.minimum_seats.max(1)
        };
        let controller = &mut self.plan_page.controller;
        if controller.acting || controller.polling.is_some() {
            return;
        }
        controller.target = Some(Target::Plan(id));
        controller.seats = seats;
        controller.quote = None;
        controller.error = None;
        self.requote(cx);
        cx.notify();
    }
    /// `Change people`: the panel opens at the people held; a price is
    /// asked for once the number differs.
    fn change_people(&mut self, cx: &mut Context<Self>) {
        let held = pricing::resolve_holding(
            self.plan_page.snapshot.summary.as_ref(),
            self.plan_page.snapshot.catalog.as_ref(),
        )
        .seats;
        let controller = &mut self.plan_page.controller;
        if controller.acting || controller.polling.is_some() {
            return;
        }
        controller.target = Some(Target::People);
        controller.seats = held;
        controller.quote = None;
        controller.error = None;
        cx.notify();
    }
    /// `Keep current plan`: the plan held, quoted again for the people held,
    /// withdraws the change scheduled for renewal.
    fn keep_plan(&mut self, plan: Plan, seats: u64, cx: &mut Context<Self>) {
        let controller = &mut self.plan_page.controller;
        if controller.acting || controller.polling.is_some() {
            return;
        }
        controller.target = Some(Target::Keep);
        controller.seats = seats;
        self.quote_plan(plan, seats, cx);
    }
    /// Cancel: nothing was confirmed, so nothing changes.
    fn close_change(&mut self, cx: &mut Context<Self>) {
        let controller = &mut self.plan_page.controller;
        if controller.acting {
            return;
        }
        controller.target = None;
        controller.quote = None;
        controller.requote = false;
        controller.error = None;
        controller.seeded_for = None;
        self.seed_seats();
        cx.notify();
    }
    /// The change under way ended (or its watch did): its confirmation and
    /// checkout go with it.
    fn change_ended(&mut self) {
        let controller = &mut self.plan_page.controller;
        controller.target = None;
        controller.quote = None;
        controller.requote = false;
        controller.checkout_url = None;
    }
    /// One quote at a time for what the target asks now: the plan chosen at
    /// the people chosen, or a different number of people on the plan held.
    fn requote(&mut self, cx: &mut Context<Self>) {
        let controller = &self.plan_page.controller;
        let Some(target) = controller.target else {
            return;
        };
        if controller.acting {
            self.plan_page.controller.requote = true;
            return;
        }
        let seats = controller.seats;
        if controller
            .quote
            .as_ref()
            .is_some_and(|q| q.target_seats == seats)
        {
            return;
        }
        let snapshot = &self.plan_page.snapshot;
        match target {
            Target::Plan(id) => {
                let view = pricing::resolve_catalog(snapshot.catalog.as_ref());
                if let Some(plan) = view.plan(id).and_then(|p| p.catalog_plan.clone()) {
                    self.quote_plan(plan, seats, cx);
                }
            }
            Target::People => {
                let held =
                    pricing::resolve_holding(snapshot.summary.as_ref(), snapshot.catalog.as_ref());
                if seats != held.seats {
                    self.quote_seats(cx);
                }
            }
            Target::Keep => {}
        }
    }
    /// `Reopen payment page`: the checkout opened for the change under way.
    fn reopen_checkout(&mut self, cx: &mut Context<Self>) {
        if let Some(url) = &self.plan_page.controller.checkout_url {
            cx.open_url(url);
        }
    }
    #[cfg(test)]
    pub fn plan_snapshot(&self) -> &PlanSnapshot {
        &self.plan_page.snapshot
    }
    /// Retry, as the page's button asks for it.
    #[cfg(test)]
    pub fn refresh_plan_for_test(&mut self, cx: &mut Context<Self>) {
        self.refresh_plan(cx);
    }
}
