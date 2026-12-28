//! Read-only account menu. Checkout and subscription changes remain native.
use po_client::cloud_access::{
    billing::{Access, Catalog, Summary, Usage},
    pricing::{self, PlanId},
};
use serde_json::json;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn billing_owner(user: &str, org: &str, raw: &str) -> bool {
    serde_json::from_str(raw)
        .ok()
        .and_then(|value| Access::from_response(org, value).ok())
        .is_some_and(|access| access.user_id == user && access.can_manage_billing)
}

#[wasm_bindgen]
pub fn billing_overview(org: &str, summary: &str, usage: &str, catalog: &str) -> Option<String> {
    let summary = Summary::from_response(org, serde_json::from_str(summary).ok()?).ok()?;
    let catalog = serde_json::from_str(catalog)
        .ok()
        .and_then(|value| Catalog::from_response(value).ok());
    let holding = pricing::resolve_holding(Some(&summary), catalog.as_ref());
    let plan = holding.plan()?;
    let offer = catalog.as_ref().and_then(|catalog| {
        let view = pricing::resolve_catalog(Some(catalog));
        let pro = view.plan(PlanId::Pro)?;
        (plan == PlanId::Free && view.authoritative && pro.purchasable && !pro.per_person)
            .then(|| json!({"cents": pro.price_cents, "currency": pro.currency, "hours": pro.agent_hours}))
    });
    let hours = serde_json::from_str(usage)
        .ok()
        .and_then(|value| Usage::from_response(value).ok())
        .filter(|u| u.runtime.org_id == org)
        .and_then(|u| {
            let hours = pricing::resolve_agent_hours(Some(&u));
            let total = hours.total.filter(|n| *n > 0.)?;
            let remaining = hours.remaining?.clamp(0., total);
            let reset = u.runtime.allowance.and_then(|a| a.resets_at);
            Some(json!({"remaining": remaining, "total": total, "reset": reset}))
        });
    Some(
        json!({
            "plan": plan.key(), "paymentFailed": holding.status.as_deref() == Some("past_due"),
            "offer": offer, "hours": hours,
        })
        .to_string(),
    )
}
