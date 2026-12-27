//! `billingReadCache.ts` and `useAccountPlan.ts`: a space's billing
//! readings (catalog, summary, usage, the reader's access), without any UI
//! runtime dependency.
//!
//! Memory only and shared by every surface: one session namespace at a time,
//! fresh for 30 s, and an expired reading may paint while a fresh request
//! runs; it never proves a charge. A failed read keeps what was last read and
//! says so; hosted subscriptions switched off is a state, not a failure.
use crate::cloud_access::account::model::Binding;
use crate::cloud_access::{
    billing::{self, Access, Catalog, Summary, Usage},
    cache::{Cache, TTL},
    services::Error,
};
use std::time::Instant;

/// The readings' bound per kind.
const ENTRIES: usize = 64;
/// The catalog belongs to the account, not to a space.
const ACCOUNT: &str = "account";

/// `AccountPlanSnapshot`: one space's readings as the page shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlanSnapshot {
    pub catalog: Option<Catalog>,
    pub summary: Option<Summary>,
    pub usage: Option<Usage>,
    pub organization: Option<String>,
    /// Whether this person may change the plan; only a space's owner can.
    pub can_manage_billing: Option<bool>,
    pub loading: bool,
    pub error: bool,
    /// Hosted subscriptions are switched off: readings stay, nothing sells.
    pub catalog_unavailable: bool,
}

/// `createCloudBillingContextKey`: the session the readings belong to.
pub fn namespace(binding: &Binding) -> String {
    serde_json::json!([binding.environment.api(), binding.user, binding.epoch]).to_string()
}

/// What the cache holds for `org`, and which of it is still fresh.
#[derive(Clone, Default)]
pub struct Cached {
    pub catalog: Option<(Catalog, bool)>,
    pub summary: Option<(Summary, bool)>,
    pub usage: Option<(Usage, bool)>,
    pub access: Option<(Access, bool)>,
}

impl Cached {
    /// `cachedSnapshot`: the last readings, painted while a load runs.
    pub fn snapshot(&self, org: &str) -> PlanSnapshot {
        PlanSnapshot {
            catalog: self.catalog.clone().map(|c| c.0),
            summary: self.summary.clone().map(|c| c.0),
            usage: self.usage.clone().map(|c| c.0),
            organization: Some(org.to_owned()),
            can_manage_billing: self.access.as_ref().map(|a| a.0.can_manage_billing),
            loading: true,
            error: false,
            catalog_unavailable: false,
        }
    }
}

/// One read's answer: fetched, or the reason it was not.
pub type Fetched<T> = Option<Result<T, Error>>;

/// What a load fetched; `None` where the cache was fresh enough.
#[derive(Default)]
pub struct Loaded {
    pub catalog: Fetched<Catalog>,
    pub summary: Fetched<Summary>,
    pub usage: Fetched<Usage>,
    pub access: Fetched<Access>,
}

/// The reads one load makes, off the main thread: whatever is not fresh,
/// or everything when `force`. Each is held to `org`.
pub fn fetch(client: &billing::Client, org: &str, cached: &Cached, force: bool) -> Loaded {
    let stale = |fresh: Option<bool>| force || fresh != Some(true);
    let access = stale(cached.access.as_ref().map(|c| c.1)).then(|| client.access(org));
    let can_manage = match &access {
        Some(Ok(value)) => Some(value.can_manage_billing),
        Some(Err(_)) | None => cached.access.as_ref().map(|c| c.0.can_manage_billing),
    };
    let owner_reads_allowed = can_manage != Some(false);
    Loaded {
        catalog: stale(cached.catalog.as_ref().map(|c| c.1)).then(|| client.catalog()),
        summary: (owner_reads_allowed && stale(cached.summary.as_ref().map(|c| c.1)))
            .then(|| client.summary(org)),
        usage: (owner_reads_allowed && stale(cached.usage.as_ref().map(|c| c.1))).then(|| {
            client.usage(org).and_then(|usage| {
                if usage.runtime.org_id == org {
                    Ok(usage)
                } else {
                    Err(Error::Invalid(billing::MISMATCH))
                }
            })
        }),
        access,
    }
}

/// In-memory session-scoped billing read cache shared across windows/surfaces.
pub struct BillingReads {
    catalog: Cache<Catalog>,
    summary: Cache<Summary>,
    usage: Cache<Usage>,
    access: Cache<Access>,
}

impl Default for BillingReads {
    fn default() -> Self {
        Self::new()
    }
}

impl BillingReads {
    pub fn new() -> Self {
        Self {
            catalog: Cache::new(ENTRIES, TTL),
            summary: Cache::new(ENTRIES, TTL),
            usage: Cache::new(ENTRIES, TTL),
            access: Cache::new(ENTRIES, TTL),
        }
    }

    fn activate(&mut self, namespace: &str) {
        self.catalog.activate(namespace);
        self.summary.activate(namespace);
        self.usage.activate(namespace);
        self.access.activate(namespace);
    }

    pub fn cached(&mut self, namespace: &str, org: &str, now: Instant) -> Cached {
        self.activate(namespace);
        Cached {
            catalog: self.catalog.read(ACCOUNT, now),
            summary: self.summary.read(org, now),
            usage: self.usage.read(org, now),
            access: self.access.read(org, now),
        }
    }

    /// Keeps what arrived and makes the snapshot: an answer, else the reading
    /// last held. A failed read marks the snapshot failed, and a page without
    /// the space's summary is a failed one (except for non-owner members).
    pub fn settle(
        &mut self,
        namespace: &str,
        org: &str,
        cached: Cached,
        loaded: Loaded,
        now: Instant,
    ) -> PlanSnapshot {
        self.activate(namespace);
        let mut failed = false;
        let mut catalog_unavailable = false;
        let catalog = match loaded.catalog {
            Some(Ok(catalog)) => {
                self.catalog.store(ACCOUNT.into(), catalog.clone(), now);
                Some(catalog)
            }
            Some(Err(Error::BillingDisabled)) => {
                catalog_unavailable = true;
                None
            }
            Some(Err(_)) => {
                failed = true;
                cached.catalog.map(|c| c.0)
            }
            None => cached.catalog.map(|c| c.0),
        };
        macro_rules! settle_one {
            ($field:ident) => {
                match loaded.$field {
                    Some(Ok(value)) => {
                        self.$field.store(org.into(), value.clone(), now);
                        Some(value)
                    }
                    Some(Err(_)) => {
                        failed = true;
                        cached.$field.map(|c| c.0)
                    }
                    None => cached.$field.map(|c| c.0),
                }
            };
        }
        let summary = settle_one!(summary);
        let usage = settle_one!(usage);
        let access = settle_one!(access);
        let can_manage_billing = access.map(|a| a.can_manage_billing);
        PlanSnapshot {
            error: failed || (summary.is_none() && can_manage_billing != Some(false)),
            catalog,
            summary,
            usage,
            organization: Some(org.to_owned()),
            can_manage_billing,
            loading: false,
            catalog_unavailable,
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/unit/po_client/application/account/billing_store.rs"]
mod unit_tests;
