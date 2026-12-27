//! A PuppyOne Server's managed compute (ADR-025, decision C): the Server never
//! holds a person's credential. It spends a short-lived model token the
//! Cloud issued for whoever it bills (the person signed in on this
//! computer's App asks for it on the Server's behalf; a cloud computer asks
//! itself, signed with its device key), on the token routes
//! `/ai/host/chat/completions` and `/ai/host/balance`, and asks for a new
//! one shortly before it expires or once the Cloud refuses it.
//!
//! [`ServerModelAccess`] keeps whom the Server bills and its current token;
//! [`ServerManagedGateway`] is the wallet's gateway over the token routes; the
//! Built-in Agent's model client streams completions with the same token
//! (`model_client::complete_with_model_token`).
use super::managed::{Answer, Failed, ManagedGateway};
use super::wallet::data;
use crate::auth::model::{Binding, Environment};
use reqwest::Method;
use serde_json::Value;
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

/// A token this close to expiring is replaced before it is sent.
pub const RENEW_BEFORE_SECS: u64 = 60;
/// How long one wallet read may take.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Whom this Server's PuppyOne compute bills now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerModelSession {
    /// The account billed, on the Cloud the Server belongs to.
    pub binding: Binding,
    /// Whether that account lets PuppyOne compute bill it here.
    pub payments: bool,
}

/// A model token the Cloud issued (`{token, expires_at}`).
#[derive(Clone, PartialEq, Eq)]
pub struct ModelToken {
    pub token: String,
    /// Unix seconds.
    pub expires_at: u64,
}
impl ModelToken {
    /// The Cloud's answer (bare or in its `{code, data}` envelope).
    pub fn from_answer(value: Value) -> Option<Self> {
        let value = data(value);
        let token = value["token"].as_str().filter(|t| !t.trim().is_empty())?;
        Some(Self {
            token: token.to_owned(),
            expires_at: value["expires_at"].as_u64()?,
        })
    }
}
impl std::fmt::Debug for ModelToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelToken")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// A token being issued.
pub type Issuing = Pin<Box<dyn Future<Output = Result<ModelToken, String>> + Send>>;

/// Where a Server's model tokens come from.
pub trait ModelTokenSource: Send + Sync {
    /// Whom the Server bills now, if anyone (blocking: it may ask the App).
    fn session(&self) -> Option<ServerModelSession>;
    /// A new model token for `session`'s account.
    fn issue(&self, session: &ServerModelSession) -> Issuing;
}

/// The binding a Server bills under: `user` on the Cloud at `api`
/// (`https://…/api/v1`). `instance` and `epoch` name the sign-in it came
/// from, so a new one rotates the Server's managed connections.
pub fn server_binding(api: &str, user: &str, instance: uuid::Uuid, epoch: u64) -> Option<Binding> {
    let url = url::Url::parse(api).ok()?;
    let web = format!("{}/", url.origin().ascii_serialization());
    Some(Binding {
        environment: Environment::new(api, &web).ok()?,
        user: user.to_owned(),
        instance,
        epoch,
    })
}

type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Whom a Server bills and the token it spends.
pub struct ServerModelAccess {
    source: Arc<dyn ModelTokenSource>,
    session: Mutex<Option<ServerModelSession>>,
    /// The token and the wallet (`reservation::key`) it was issued for.
    /// Held while one is issued, so concurrent turns share it.
    token: tokio::sync::Mutex<Option<(String, ModelToken)>>,
    client: reqwest::Client,
    now: Clock,
}

impl ServerModelAccess {
    pub fn new(source: Arc<dyn ModelTokenSource>) -> Arc<Self> {
        Self::with_clock(source, Arc::new(unix_now))
    }

    /// [`ServerModelAccess::new`] with the time (unix seconds) told by `now`.
    pub fn with_clock(source: Arc<dyn ModelTokenSource>, now: Clock) -> Arc<Self> {
        let client = crate::platform::proxy::system(reqwest::Client::builder())
            .redirect_policy(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_default();
        Arc::new(Self {
            source,
            session: Mutex::new(None),
            token: tokio::sync::Mutex::new(None),
            client,
            now,
        })
    }

    /// Reads whom the Server bills again (blocking) and keeps it.
    pub fn reload(&self) -> Option<ServerModelSession> {
        let session = self.source.session();
        *self.session.lock().unwrap() = session.clone();
        session
    }

    /// Whom the Server bills, as last read.
    pub fn current(&self) -> Option<ServerModelSession> {
        self.session.lock().unwrap().clone()
    }

    /// A token for `binding`'s account: the current one until it is about
    /// to expire, else a new one.
    pub async fn token(&self, binding: &Binding) -> Result<String, String> {
        let wallet = crate::auth::reservation::key(binding);
        let mut held = self.token.lock().await;
        if let Some((key, token)) = held.as_ref()
            && *key == wallet
            && token.expires_at > (self.now)() + RENEW_BEFORE_SECS
        {
            return Ok(token.token.clone());
        }
        *held = None;
        let session = self
            .current()
            .filter(|s| s.binding == *binding && s.payments)
            .ok_or_else(|| {
                "This computer's Server has no one to bill for PuppyOne compute.".to_owned()
            })?;
        let issued = self.source.issue(&session).await?;
        if issued.expires_at <= (self.now)() {
            return Err("PuppyOne compute issued an expired model token.".into());
        }
        let token = issued.token.clone();
        *held = Some((wallet, issued));
        Ok(token)
    }

    /// The Cloud refused `token`: the next ask gets a new one.
    pub async fn forget(&self, token: &str) {
        let mut held = self.token.lock().await;
        if held.as_ref().is_some_and(|(_, t)| t.token == token) {
            *held = None;
        }
    }

    /// The HTTP client the token routes are called with.
    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }
}

/// The wallet's gateway for a Server: the public directory, and the balance
/// its token spends. A Server never claims a trial or buys credit for its
/// account (the person does that in the App); it only reads what is left.
pub struct ServerManagedGateway {
    access: Arc<ServerModelAccess>,
}
impl ServerManagedGateway {
    pub fn new(access: Arc<ServerModelAccess>) -> Self {
        Self { access }
    }
}
impl ManagedGateway for ServerManagedGateway {
    fn public(&self, path: &str) -> Answer {
        let access = self.access.clone();
        let path = path.to_owned();
        Box::pin(async move {
            let api = access
                .current()
                .ok_or(Failed)?
                .binding
                .environment
                .api()
                .to_owned();
            let response = access
                .client()
                .get(format!("{api}{path}"))
                .timeout(READ_TIMEOUT)
                .send()
                .await
                .map_err(|_| Failed)?;
            if !response.status().is_success() {
                return Err(Failed);
            }
            response.json::<Value>().await.map(data).map_err(|_| Failed)
        })
    }

    fn request(
        &self,
        binding: Option<Binding>,
        method: Method,
        path: &str,
        _body: Option<Value>,
        _idempotency_key: Option<String>,
    ) -> Answer {
        // `/ai/trial` is the person's to claim: the Server reads the balance instead.
        let readable = matches!(
            (method.as_str(), path),
            ("GET", "/ai/balance") | ("POST", "/ai/trial")
        );
        let access = self.access.clone();
        Box::pin(async move {
            if !readable {
                return Err(Failed);
            }
            let binding = binding.ok_or(Failed)?;
            let url = format!("{}/ai/host/balance", binding.environment.api());
            for _ in 0..2 {
                let token = access.token(&binding).await.map_err(|_| Failed)?;
                let response = access
                    .client()
                    .get(&url)
                    .bearer_auth(&token)
                    .header("Cache-Control", "no-store")
                    .timeout(READ_TIMEOUT)
                    .send()
                    .await
                    .map_err(|_| Failed)?;
                if response.status() == reqwest::StatusCode::UNAUTHORIZED {
                    access.forget(&token).await;
                    continue;
                }
                if !response.status().is_success() {
                    return Err(Failed);
                }
                return response.json::<Value>().await.map(data).map_err(|_| Failed);
            }
            Err(Failed)
        })
    }
}

