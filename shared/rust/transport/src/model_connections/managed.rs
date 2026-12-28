//! Pure-Rust managed compute state machine (`managed-connection.mjs`):
//! concurrent `/ai/catalog` (60s TTL on success only) + `/ai/balance`,
//! idempotent one-time `/ai/trial` claim, 30s deadline with late-answer drop,
//! session-generation isolation, async `/ai/usage/{reservation}` receipts,
//! and Polar-origin-checked `/ai/checkouts`.
use super::configuration::{self, ModelConnection};
use super::snapshot::{ManagedComputeSnapshot, TopUp};
use super::wallet::{
    Balance, Catalog, ErrorCode, Reason, Usage, checkout_url, data, parse_balance, parse_catalog,
    parse_usage,
};
use crate::auth::{
    Broker,
    model::{ApiRequest, Binding},
};
use reqwest::Method;
use serde_json::{Value, json};
use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};

/// `refreshTimeoutMs`: a refresh that has not ended by then fails.
pub const DEADLINE: Duration = Duration::from_secs(30);
/// `catalogTtlMs`: a valid public directory is reused this long.
pub const CATALOG_TTL: Duration = Duration::from_secs(60);
/// Without `force`, the wallet is read at most this often.
pub const REFRESH_INTERVAL: Duration = Duration::from_secs(15);
/// After a checkout opens, the purchase is read this often at first
/// (four times slower after the first eighth of [`TOP_UP_WAIT`]).
pub const TOP_UP_POLL: Duration = Duration::from_secs(3);
/// How long a top-up is watched before it is shown as not paid yet.
pub const TOP_UP_WAIT: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failed;

pub type Answer = Pin<Box<dyn Future<Output = Result<Value, Failed>> + Send>>;

/// Account session identity used to fence wallet answers and reservations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagedSession {
    pub key: String,
    pub user: String,
    pub binding: Option<Binding>,
}
impl ManagedSession {
    pub fn of(binding: Binding) -> Self {
        let key = crate::auth::reservation::key(&binding);
        let user = binding.user.clone();
        Self {
            key,
            user,
            binding: Some(binding),
        }
    }
}

/// Abstract managed compute gateway (`Broker` in production, scripted double in tests).
pub trait ManagedGateway: Send + Sync {
    fn public(&self, path: &str) -> Answer;
    fn request(
        &self,
        binding: Option<Binding>,
        method: Method,
        path: &str,
        body: Option<Value>,
        idempotency_key: Option<String>,
    ) -> Answer;
}

/// Production gateway backed by `cloud::auth::Broker` (runs blocking Broker
/// calls on tokio's blocking pool so async tasks never stall worker threads).
pub struct BrokerManagedGateway {
    broker: Arc<Broker>,
}
impl BrokerManagedGateway {
    pub fn new(broker: Arc<Broker>) -> Self {
        Self { broker }
    }
}
impl ManagedGateway for BrokerManagedGateway {
    fn public(&self, path: &str) -> Answer {
        let broker = self.broker.clone();
        let path = path.to_owned();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || broker.public(&path).map(data).map_err(|_| Failed))
                .await
                .unwrap_or(Err(Failed))
        })
    }
    fn request(
        &self,
        binding: Option<Binding>,
        method: Method,
        path: &str,
        body: Option<Value>,
        idempotency_key: Option<String>,
    ) -> Answer {
        let broker = self.broker.clone();
        let request = ApiRequest {
            idempotency_key,
            method,
            path: path.to_owned(),
            query: vec![],
            body,
        };
        Box::pin(async move {
            let binding = binding.ok_or(Failed)?;
            tokio::task::spawn_blocking(move || {
                broker
                    .request(&binding, &request)
                    .map(data)
                    .map_err(|_| Failed)
            })
            .await
            .unwrap_or(Err(Failed))
        })
    }
}

/// Outcome of one managed refresh cycle.
pub struct RefreshOutcome {
    pub catalog: Catalog,
    pub fresh_catalog: bool,
    pub balance: Option<Balance>,
    pub claimed: bool,
}

/// What a finished refresh asks to read next: the receipt's generation,
/// user, binding and wait.
pub type ReceiptRead = (u64, String, Option<Binding>, Duration);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PendingRequest {
    Refresh,
    Checkout,
}

/// Pure-Rust managed wallet state machine (held under a Mutex inside
/// [`super::service::ModelConnectionService`]).
pub struct ManagedCore {
    pub session: Option<ManagedSession>,
    pub catalog: Option<Catalog>,
    pub catalog_at: Option<Instant>,
    pub balance: Option<Balance>,
    pub error: Option<ErrorCode>,
    pub pending: Option<PendingRequest>,
    pub trial_claimed_for: Option<String>,
    pub last_refresh: Option<Instant>,
    pub generation: u64,
    pub last_reservation: Option<String>,
    pub last_usage: Option<Usage>,
    pub receipt_pending: bool,
    pub checkout_failed: bool,
    pub top_up: TopUp,
    /// Validated handoff, kept only in memory for this account. Never in snapshots.
    pub open_checkout: Option<Checkout>,
    /// Bumped by every checkout and session change: a watch whose number is
    /// no longer current stops.
    pub top_up_seq: u64,
    pub top_up_poll: Duration,
    pub top_up_wait: Duration,
    pub deadline: Duration,
}

impl Default for ManagedCore {
    fn default() -> Self {
        Self {
            session: None,
            catalog: None,
            catalog_at: None,
            balance: None,
            error: None,
            pending: None,
            trial_claimed_for: None,
            last_refresh: None,
            generation: 0,
            last_reservation: None,
            last_usage: None,
            receipt_pending: false,
            checkout_failed: false,
            top_up: TopUp::Idle,
            open_checkout: None,
            top_up_seq: 0,
            top_up_poll: TOP_UP_POLL,
            top_up_wait: TOP_UP_WAIT,
            deadline: DEADLINE,
        }
    }
}

impl ManagedCore {
    pub fn reason(&self) -> Reason {
        if self.session.is_none() {
            return Reason::SignInRequired;
        }
        match (&self.catalog, &self.balance) {
            (Some(_), Some(b)) if self.error.is_none() => {
                if b.available_micro_usd > 0 {
                    Reason::Ready
                } else {
                    Reason::InsufficientCredit
                }
            }
            _ if self.pending.is_some() || self.error.is_none() => Reason::Loading,
            _ => Reason::GatewayUnavailable,
        }
    }

    pub fn error_code(&self) -> Option<ErrorCode> {
        self.error.filter(|_| self.pending.is_none())
    }

    pub fn snapshot(&self) -> ManagedComputeSnapshot {
        let reason = self.reason();
        ManagedComputeSnapshot {
            signed_in: self.session.is_some(),
            available: reason == Reason::Ready,
            reason,
            error_code: self.error_code(),
            catalog: self.catalog.clone(),
            balance: self.balance,
            last_usage: self.last_usage.clone(),
            pending: self.pending.is_some(),
            trial_credit_micro_usd: self
                .catalog
                .as_ref()
                .map_or(0, |c| c.trial_credit_micro_usd),
            session_key: self.session.as_ref().map(|s| s.key.clone()),
            checkout_failed: self.checkout_failed,
            top_up: self.top_up,
        }
    }

    /// Projects ready managed `ModelConnection` entries with real catalog
    /// `context_window` values (or empty if signed out / unavailable).
    pub fn connections(&self) -> Vec<ModelConnection> {
        let available = self.reason() == Reason::Ready;
        let (Some(session), Some(catalog)) = (self.session.as_ref(), self.catalog.as_ref()) else {
            return vec![];
        };
        let Some(binding) = session.binding.as_ref() else {
            return vec![];
        };
        configuration::managed_connections_for(binding, catalog, available)
    }

    /// Adopts `session`. Returns `true` when the session changed (meaning
    /// account/generation rotated and active managed leases must be revoked).
    pub fn adopt(&mut self, session: Option<ManagedSession>) -> bool {
        let same = match (&self.session, &session) {
            (None, None) => true,
            (Some(a), Some(b)) => a.key == b.key && a.user == b.user,
            _ => false,
        };
        if same {
            return false;
        }
        self.session = session;
        self.generation += 1;
        // A refresh restarts itself on generation mismatch. A checkout is
        // scoped to its buyer and its stale completion is discarded instead.
        if self.pending == Some(PendingRequest::Checkout) {
            self.pending = None;
        }
        self.balance = None;
        self.error = None;
        self.trial_claimed_for = None;
        self.last_refresh = None;
        self.last_reservation = None;
        self.last_usage = None;
        self.receipt_pending = false;
        self.checkout_failed = false;
        self.top_up = TopUp::Idle;
        self.open_checkout = None;
        self.top_up_seq += 1;
        true
    }

    /// Notes a reservation emitted by `model_client` for the current session.
    pub fn note_reservation(
        &mut self,
        session_key: &str,
        reservation_id: &str,
        model_id: &str,
    ) -> bool {
        if !crate::auth::reservation::valid(reservation_id) {
            return false;
        }
        if self.session.as_ref().map(|s| s.key.as_str()) != Some(session_key) {
            return false;
        }
        if self.last_reservation.as_deref() == Some(reservation_id) {
            return false;
        }
        self.last_reservation = Some(reservation_id.to_owned());
        self.last_usage = Some(Usage::pending(reservation_id, model_id));
        true
    }

    /// Prepares an async refresh if allowed by `force` / throttle / pending.
    pub fn begin_refresh(&mut self, force: bool) -> Option<RefreshPlan> {
        if self.pending.is_some()
            || (!force
                && self
                    .last_refresh
                    .is_some_and(|t| t.elapsed() < REFRESH_INTERVAL))
        {
            return None;
        }
        if let Some(session) = self.session.as_ref()
            && let Some((id, model)) = crate::auth::reservation::take(&session.key)
            && self.last_reservation.as_deref() != Some(id.as_str())
        {
            self.last_usage = Some(Usage::pending(&id, &model));
            self.last_reservation = Some(id);
        }
        self.pending = Some(PendingRequest::Refresh);
        let user = self.session.as_ref().map(|s| s.user.clone());
        let claim = user
            .clone()
            .filter(|u| self.trial_claimed_for.as_ref() != Some(u));
        let cached_catalog = self
            .catalog
            .clone()
            .filter(|_| self.catalog_at.is_some_and(|t| t.elapsed() < CATALOG_TTL));
        Some(RefreshPlan {
            generation: self.generation,
            user,
            binding: self.session.as_ref().and_then(|s| s.binding.clone()),
            claim_trial: claim.is_some(),
            cached_catalog,
            deadline: self.deadline,
        })
    }

    /// Applies the completed refresh result. Returns `(session_changed_mid_flight, should_read_receipt)`.
    pub fn finish_refresh(
        &mut self,
        generation: u64,
        user: Option<String>,
        ended: Result<RefreshOutcome, ErrorCode>,
    ) -> (bool, Option<ReceiptRead>) {
        self.pending = None;
        if generation != self.generation {
            return (true, None);
        }
        self.last_refresh = Some(Instant::now());
        match ended {
            Ok(outcome) => {
                if outcome.fresh_catalog {
                    self.catalog_at = Some(Instant::now());
                }
                self.catalog = Some(outcome.catalog);
                self.balance = outcome.balance;
                self.error = None;
                if outcome.claimed {
                    self.trial_claimed_for = user;
                }
                let receipt = self.begin_receipt();
                (false, receipt)
            }
            Err(code) => {
                self.error = Some(code);
                self.balance = None;
                (false, None)
            }
        }
    }

    pub fn begin_receipt(&mut self) -> Option<(u64, String, Option<Binding>, Duration)> {
        if self.receipt_pending {
            return None;
        }
        let reservation = self.last_reservation.clone()?;
        let binding = self.session.as_ref().and_then(|s| s.binding.clone());
        self.receipt_pending = true;
        Some((self.generation, reservation, binding, self.deadline))
    }

    pub fn finish_receipt(
        &mut self,
        generation: u64,
        reservation: &str,
        usage: Option<Usage>,
    ) -> bool {
        self.receipt_pending = false;
        if generation == self.generation
            && self.last_reservation.as_deref() == Some(reservation)
            && let Some(usage) = usage
        {
            self.last_usage = Some(usage);
            return true;
        }
        false
    }

    pub fn validate_checkout_pack(&self, pack_id: &str) -> Option<(Option<Binding>, bool)> {
        let session = self.session.as_ref()?;
        let catalog = self.catalog.as_ref()?;
        catalog
            .packs
            .iter()
            .any(|p| p.id == pack_id)
            .then(|| (session.binding.clone(), catalog.sandbox))
    }

    /// Starts a checkout: the previous top-up's watch stops. Returns the
    /// new watch number.
    pub fn begin_top_up(&mut self) -> u64 {
        self.pending = Some(PendingRequest::Checkout);
        self.checkout_failed = false;
        self.top_up = TopUp::Idle;
        self.open_checkout = None;
        self.top_up_seq += 1;
        self.top_up_seq
    }

    /// Records where watch `seq` stands, if it is still the current one.
    pub fn note_top_up(&mut self, seq: u64, top_up: TopUp) -> bool {
        if seq != self.top_up_seq {
            return false;
        }
        self.top_up = top_up;
        if !matches!(top_up, TopUp::Waiting | TopUp::NotYet) {
            self.open_checkout = None;
        }
        true
    }
}

pub struct RefreshPlan {
    pub generation: u64,
    pub user: Option<String>,
    pub binding: Option<Binding>,
    pub claim_trial: bool,
    pub cached_catalog: Option<Catalog>,
    pub deadline: Duration,
}

/// Runs the concurrent catalog + wallet (+ optional idempotent `/ai/trial`)
/// refresh bounded by `plan.deadline`.
pub async fn run_refresh(
    gateway: Arc<dyn ManagedGateway>,
    plan: RefreshPlan,
) -> Result<RefreshOutcome, ErrorCode> {
    match tokio::time::timeout(plan.deadline, fetch_refresh(gateway, plan)).await {
        Ok(Ok(outcome)) => Ok(outcome),
        Ok(Err(Failed)) => Err(ErrorCode::GatewayUnavailable),
        Err(_) => Err(ErrorCode::Timeout),
    }
}

/// Concurrent requests without a timer, for an executor that owns its own
/// deadline. Dropping this future cancels both outstanding reads.
pub async fn fetch_refresh(
    gateway: Arc<dyn ManagedGateway>,
    plan: RefreshPlan,
) -> Result<RefreshOutcome, Failed> {
    let signed_in = plan.user.is_some();
    let gw_dir = gateway.clone();
    let dir_fut = async move {
        match plan.cached_catalog {
            Some(catalog) => Ok::<_, Failed>((catalog, false)),
            None => {
                let value = gw_dir.public("/ai/catalog").await?;
                parse_catalog(&value).map(|c| (c, true)).ok_or(Failed)
            }
        }
    };
    let gw_bal = gateway.clone();
    let binding_bal = plan.binding.clone();
    let bal_fut = async move {
        if !signed_in {
            return Ok::<_, Failed>(None);
        }
        let value = gw_bal
            .request(binding_bal, Method::GET, "/ai/balance", None, None)
            .await?;
        Ok(Some(value))
    };
    let (dir_res, bal_res) = tokio::join!(dir_fut, bal_fut);
    let (catalog, fresh_catalog) = dir_res?;
    let wallet = bal_res?;
    let mut balance = wallet.as_ref().map(parse_balance);
    let mut claimed = false;
    if plan.claim_trial && catalog.trial_credit_micro_usd > 0 {
        if !balance
            .flatten()
            .is_some_and(|b| b.trial_granted_micro_usd > 0)
        {
            let granted = gateway
                .request(
                    plan.binding,
                    Method::POST,
                    "/ai/trial",
                    Some(json!({})),
                    None,
                )
                .await?;
            balance = Some(parse_balance(&granted));
        }
        claimed = true;
    }
    let balance = match balance {
        Some(balance) => Some(balance.ok_or(Failed)?),
        None => None,
    };
    Ok::<_, Failed>(RefreshOutcome {
        catalog,
        fresh_catalog,
        balance,
        claimed,
    })
}

/// Reads an account receipt with a Tokio deadline.
pub async fn run_receipt(
    gateway: Arc<dyn ManagedGateway>,
    binding: Option<Binding>,
    reservation: String,
    deadline: Duration,
) -> Option<Usage> {
    tokio::time::timeout(deadline, fetch_receipt(gateway, binding, &reservation))
        .await
        .ok()
        .flatten()
}

/// The executor supplies the deadline for this read.
pub async fn fetch_receipt(
    gateway: Arc<dyn ManagedGateway>,
    binding: Option<Binding>,
    reservation: &str,
) -> Option<Usage> {
    let path = format!("/ai/usage/{reservation}");
    let value = gateway
        .request(binding, Method::GET, &path, None, None)
        .await
        .ok()?;
    parse_usage(&value, reservation)
}

/// What `POST /ai/checkouts` opened: the checkout page, and the purchase to
/// watch (absent from servers that do not report it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    pub url: String,
    pub purchase_id: Option<String>,
}

/// Calls `POST /ai/checkouts` with an idempotency key and validates the
/// returned Polar checkout URL origin.
pub async fn run_checkout(
    gateway: Arc<dyn ManagedGateway>,
    binding: Option<Binding>,
    pack_id: String,
    sandbox: bool,
) -> Option<Checkout> {
    let value = gateway
        .request(
            binding,
            Method::POST,
            "/ai/checkouts",
            Some(json!({ "pack_id": pack_id })),
            Some(uuid::Uuid::new_v4().to_string()),
        )
        .await
        .ok()?;
    let url = checkout_url(value["checkout_url"].as_str()?, sandbox)?;
    let purchase_id = value["purchase_id"]
        .as_str()
        .and_then(|id| uuid::Uuid::parse_str(id).ok())
        .map(|id| id.to_string());
    Some(Checkout { url, purchase_id })
}

/// Where one purchase stands on the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purchase {
    Pending,
    /// Paid; this much credit is in the wallet.
    Paid(i64),
    Refunded,
}

/// Reads `GET /ai/purchases/{purchase_id}` bounded by `deadline`; `None`
/// when it could not be read.
pub async fn run_purchase(
    gateway: Arc<dyn ManagedGateway>,
    binding: Option<Binding>,
    purchase_id: &str,
    deadline: Duration,
) -> Option<Purchase> {
    let path = format!("/ai/purchases/{purchase_id}");
    let value = tokio::time::timeout(
        deadline,
        gateway.request(binding, Method::GET, &path, None, None),
    )
    .await
    .ok()?
    .ok()?;
    if value["purchase_id"].as_str() != Some(purchase_id) {
        return None;
    }
    match value["status"].as_str()? {
        "paid" => value["credited_micro_usd"]
            .as_i64()
            .filter(|amount| *amount > 0)
            .map(Purchase::Paid),
        "refunded" => Some(Purchase::Refunded),
        "pending" => Some(Purchase::Pending),
        _ => None,
    }
}
