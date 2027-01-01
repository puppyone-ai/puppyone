//! GPUI global shell for a space's billing read cache, delegating all cache,
//! fetch, and settlement rules to
//! `po_client::application::account::billing_store::BillingReads`.
use gpui::{App, Global};
#[allow(unused_imports)]
pub use po_client::application::account::billing_store::{
    BillingReads, Cached, Loaded, PlanSnapshot, fetch, namespace,
};
use std::time::Instant;

struct Reads(BillingReads);
impl Global for Reads {}

/// Only fresh permission evidence for this exact workspace and login may
/// reveal account-specific recovery text. Never fetch billing during render.
pub(crate) fn can_manage_project_billing(project: &str, cx: &App) -> bool {
    let Some(cache) = cx.try_global::<Reads>() else { return false };
    let Some(org) = super::owner_of(project, cx) else { return false };
    let Some((_, binding)) = super::account::broker_and_binding(cx) else { return false };
    cache.0.can_manage(&namespace(&binding), &org, Instant::now())
}

fn reads(cx: &mut App) -> &mut BillingReads {
    if !cx.has_global::<Reads>() {
        cx.set_global(Reads(BillingReads::new()));
    }
    &mut cx.global_mut::<Reads>().0
}

pub fn cached(namespace: &str, org: &str, cx: &mut App) -> Cached {
    reads(cx).cached(namespace, org, Instant::now())
}

pub fn settle(
    namespace: &str,
    org: &str,
    cached: Cached,
    loaded: Loaded,
    cx: &mut App,
) -> PlanSnapshot {
    reads(cx).settle(namespace, org, cached, loaded, Instant::now())
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/component/po_app/cloud/billing.rs"]
mod component_tests;
