use serde::{Deserialize, Serialize};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use url::Url;
use zeroize::Zeroize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Configuration,
    SecureStorage,
    Unavailable,
    Timeout,
    InvalidResponse,
    InvalidCredentials,
    SessionChanged,
    Cancelled,
    Expired,
    Unsupported,
    NoProviders,
    RemoteLogoutUnavailable,
    Http(u16),
    Service(u16, super::transport::ServiceCode),
    /// A server failure (5xx, 408, 429) or an allowlisted reason code
    /// (`cloudOpeningFailure` reasons); never free-form server prose. The
    /// diagnostic keeps the server's retry decision and request id.
    Response(u16, Option<&'static str>, Diagnostic),
    OutcomeUnknown,
}
pub type Result<T> = std::result::Result<T, Error>;

/// What a refusal carries beyond its status and reason (`data.retryable`,
/// `data.stage`, `X-Request-Id`): whether the same request can later succeed,
/// which backend lifecycle stage refused it, and how a report is found in logs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Diagnostic {
    pub retryable: Option<bool>,
    pub request_id: Option<RequestId>,
    pub stage: Option<DiagnosticStage>,
}
impl Diagnostic {
    /// `getCloudApiRetryable`, `stage`, and `getCloudApiRequestId`.
    pub fn read(body: &serde_json::Value, request_id: Option<&str>) -> Self {
        let body_request_id = body
            .pointer("/data/request_id")
            .or_else(|| body.pointer("/detail/request_id"))
            .and_then(serde_json::Value::as_str);
        Self {
            retryable: body
                .pointer("/data/retryable")
                .or_else(|| body.pointer("/detail/retryable"))
                .and_then(serde_json::Value::as_bool),
            request_id: request_id.or(body_request_id).and_then(RequestId::parse),
            stage: body
                .pointer("/data/stage")
                .or_else(|| body.pointer("/detail/stage"))
                .and_then(serde_json::Value::as_str)
                .and_then(DiagnosticStage::parse),
        }
    }
}
/// A reviewed backend stage token (`[a-z0-9_]{1,48}`), interned so diagnostics
/// stay `Copy` and bounded while rejecting arbitrary server prose.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DiagnosticStage(&'static str);
impl DiagnosticStage {
    pub const KEPT: usize = 256;
    pub fn parse(value: &str) -> Option<Self> {
        let valid = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_';
        if value.is_empty() || value.len() > 48 || !value.bytes().all(|b| valid(&b)) {
            return None;
        }
        static KEPT: std::sync::Mutex<Option<std::collections::HashSet<&'static str>>> =
            std::sync::Mutex::new(None);
        let mut kept = KEPT.lock().ok()?;
        let kept = kept.get_or_insert_with(Default::default);
        if let Some(known) = kept.get(value) {
            return Some(Self(known));
        }
        if kept.len() >= Self::KEPT {
            return None;
        }
        let interned: &'static str = Box::leak(value.to_owned().into_boxed_str());
        kept.insert(interned);
        Some(Self(interned))
    }
    pub fn as_str(&self) -> &'static str {
        self.0
    }
}
impl std::fmt::Debug for DiagnosticStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DiagnosticStage")
            .field(&self.as_str())
            .finish()
    }
}
/// A request id accepted only as a plain token (`[A-Za-z0-9._:-]{1,128}`).
/// Ids are interned so that an error stays `Copy` and small; a process
/// keeps at most [`RequestId::KEPT`] of them, and one past that is not shown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RequestId(&'static str);
impl RequestId {
    pub const KEPT: usize = 4096;
    pub fn parse(value: &str) -> Option<Self> {
        let plain = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-');
        if value.is_empty() || value.len() > 128 || !value.bytes().all(|b| plain(&b)) {
            return None;
        }
        static KEPT: std::sync::Mutex<Option<std::collections::HashSet<&'static str>>> =
            std::sync::Mutex::new(None);
        let mut kept = KEPT.lock().ok()?;
        let kept = kept.get_or_insert_with(Default::default);
        if let Some(known) = kept.get(value) {
            return Some(Self(known));
        }
        if kept.len() >= Self::KEPT {
            return None;
        }
        let interned: &'static str = Box::leak(value.to_owned().into_boxed_str());
        kept.insert(interned);
        Some(Self(interned))
    }
    pub fn as_str(&self) -> &str {
        self.0
    }
}
impl std::fmt::Debug for RequestId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("RequestId").field(&self.as_str()).finish()
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Configuration => "Cloud endpoints are missing or invalid. Configure this native build's API and Web origins.",
            Self::SecureStorage => "Secure credential storage failed. A saved sign-in may remain; retry sign-out before leaving this device.",
            Self::Unavailable => "Cloud authentication is temporarily unavailable. Your saved sign-in has not been discarded.",
            Self::Timeout => "The Cloud request timed out.",
            Self::InvalidResponse => "The authentication response could not be verified.",
            Self::InvalidCredentials => "Sign-in credentials expired or were revoked. Sign in again.",
            Self::SessionChanged => "The account or service changed; this operation is no longer authorized.",
            Self::Cancelled => "Sign-in was cancelled.",
            Self::Expired => "Sign-in expired. Start again from the application.",
            Self::Unsupported => "Secure native sign-in is unavailable on this platform.",
            Self::NoProviders => "No sign-in method is enabled for this service.",
            Self::RemoteLogoutUnavailable => "Signed out on this device. Remote session revocation could not be confirmed.",
            Self::Http(_) | Self::Service(_, _) => "The service rejected this request.",
            Self::Response(..) => "The Cloud service could not complete this request.",
            Self::OutcomeUnknown => "The operation may have completed. Verify its outcome before trying again.",
        })
    }
}
impl std::error::Error for Error {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Environment {
    pub(super) api: String,
    pub(super) web: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) self_hosted: bool,
}
impl<'de> Deserialize<'de> for Environment {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            api: String,
            web: String,
            #[serde(default)]
            self_hosted: bool,
        }
        let raw = Raw::deserialize(deserializer)?;
        Self::checked(&raw.api, &raw.web, raw.self_hosted).map_err(serde::de::Error::custom)
    }
}
impl Environment {
    /// The Web origin hosted resource links use (`workspaceResourceUrl`).
    pub fn web(&self) -> &str {
        &self.web
    }
    pub fn api(&self) -> &str {
        &self.api
    }
    pub fn new(api: &str, web: &str) -> Result<Self> {
        Self::checked(api, web, false)
    }
    fn checked(api: &str, web: &str, self_hosted: bool) -> Result<Self> {
        let api = endpoint(api, !self_hosted)?;
        let web = endpoint(web, !self_hosted)?;
        if self_hosted
            && (api.host_str() != web.host_str()
                || api.scheme() != web.scheme()
                || api.path().trim_end_matches('/') != "/api/v1"
                || api
                    .host_str()
                    .is_some_and(|h| h == "puppyone.ai" || h.ends_with(".puppyone.ai")))
        {
            return Err(Error::Configuration);
        }
        if !api.path().trim_end_matches('/').ends_with("/api/v1") || web.path() != "/" {
            return Err(Error::Configuration);
        }
        Ok(Self {
            api: api.as_str().trim_end_matches('/').into(),
            web: web.origin().ascii_serialization(),
            self_hosted,
        })
    }
    /// `loadDesktopCloudConfiguration`: a local deployment file takes
    /// precedence. Otherwise a packaged app reads only its public
    /// `desktop-cloud.json` (`schemaVersion: 1`) from its platform bundle
    /// layout; a development build reads only `VITE_DESKTOP_CLOUD_API_URL` /
    /// `VITE_DESKTOP_CLOUD_WEB_URL`. Missing or invalid configuration fails
    /// closed — there is no production fallback.
    pub fn configured() -> Result<Self> {
        let exe = std::env::current_exe().map_err(|_| Error::Configuration)?;
        let dir = exe.parent().ok_or(Error::Configuration)?;
        let packaged = Self::packaged_configuration_path(dir);
        Self::from_sources(packaged.as_deref(), |name| std::env::var(name).ok())
    }
    fn packaged_configuration_path(exe_dir: &std::path::Path) -> Option<std::path::PathBuf> {
        [
            exe_dir.join("../Resources/desktop-cloud.json"),
            exe_dir.join("resources/desktop-cloud.json"),
            exe_dir.join("../share/puppyone/desktop-cloud.json"),
            exe_dir.join("desktop-cloud.json"),
        ]
        .into_iter()
        .find(|path| path.is_file())
    }
    fn from_sources(
        packaged: Option<&std::path::Path>,
        env: impl Fn(&str) -> Option<String>,
    ) -> Result<Self> {
        if let Some(file) = env("PUPPYONE_DEPLOYMENT_FILE") {
            let path = std::path::Path::new(&file);
            if !path.is_absolute() || !path.is_file() {
                return Err(Error::Configuration);
            }
            let bytes = std::fs::read(path).map_err(|_| Error::Configuration)?;
            return Self::from_config(&bytes, true);
        }
        match packaged {
            Some(path) => std::fs::read(path)
                .map_err(|_| Error::Configuration)
                .and_then(|bytes| Self::from_packaged(&bytes)),
            None => Self::new(
                &env("VITE_DESKTOP_CLOUD_API_URL").ok_or(Error::Configuration)?,
                &env("VITE_DESKTOP_CLOUD_WEB_URL").ok_or(Error::Configuration)?,
            ),
        }
    }
    /// `dist/desktop-cloud.json`: `{schemaVersion: 1, apiBase, webOrigin}`.
    pub fn from_packaged(bytes: &[u8]) -> Result<Self> {
        Self::from_config(bytes, false)
    }
    fn from_config(bytes: &[u8], self_hosted: bool) -> Result<Self> {
        let value: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|_| Error::Configuration)?;
        if value["schemaVersion"] != 1 {
            return Err(Error::Configuration);
        }
        Self::checked(
            value["apiBase"].as_str().ok_or(Error::Configuration)?,
            value["webOrigin"].as_str().ok_or(Error::Configuration)?,
            self_hosted,
        )
    }
    /// `VITE_DESKTOP_CLOUD_GIT_ORIGIN`: the hosted Git origin a loopback
    /// development API may trust; never consulted for a non-loopback API.
    pub fn hosted_git_origin(&self) -> Option<String> {
        if self.self_hosted {
            return None;
        }
        let api = Url::parse(&self.api).ok()?;
        if !matches!(
            api.host_str(),
            Some("localhost" | "127.0.0.1" | "::1" | "[::1]")
        ) {
            return None;
        }
        std::env::var("VITE_DESKTOP_CLOUD_GIT_ORIGIN")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    }
    pub fn api_url(&self, path: &str, query: &[(String, String)]) -> Result<Url> {
        if !path.starts_with('/')
            || path.starts_with("//")
            || path.contains(['\\', '?', '#', '%'])
            || path.split('/').any(|s| s == "." || s == "..")
            || path.chars().any(char::is_control)
        {
            return Err(Error::Configuration);
        }
        let mut url =
            Url::parse(&format!("{}{path}", self.api)).map_err(|_| Error::Configuration)?;
        if !query.is_empty() {
            url.query_pairs_mut()
                .extend_pairs(query.iter().map(|(k, v)| (k, v)));
        }
        Ok(url)
    }
}
pub(super) fn endpoint(value: &str, official: bool) -> Result<Url> {
    let url = Url::parse(value).map_err(|_| Error::Configuration)?;
    let host = url.host_str().ok_or(Error::Configuration)?;
    // `normalizeCloudApiBaseUrl`: the PuppyOne host family over HTTPS, or
    // explicit loopback development (`localhost`, `127.0.0.1`).
    let local = matches!(host, "localhost" | "127.0.0.1");
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !(url.scheme() == "https" || (local && url.scheme() == "http"))
        || (official && !(host == "puppyone.ai" || host.ends_with(".puppyone.ai") || local))
    {
        return Err(Error::Configuration);
    }
    Ok(url)
}

// Deliberately no Debug/Display/Serialize on access credentials or wire replies.
#[derive(Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Secret(pub String);
impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}
impl Secret {
    pub fn valid(&self) -> bool {
        !self.0.is_empty()
            && self.0.len() <= 8192
            && self.0.bytes().all(|b| (33..=126).contains(&b))
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Credential {
    pub version: u8,
    pub environment: Environment,
    pub user: String,
    pub email: String,
    pub refresh: Secret,
}
impl Credential {
    pub fn valid(&self) -> bool {
        self.version == 1
            && Environment::checked(
                &self.environment.api,
                &self.environment.web,
                self.environment.self_hosted,
            )
            .as_ref()
                == Ok(&self.environment)
            && valid_identity(&self.user, 512)
            && valid_identity(&self.email, 320)
            && self.email.contains('@')
            && self.refresh.valid()
    }
}
fn valid_identity(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}
/// `buildSessionFromAuth`: every field but the access token may be missing
/// from a reply, and falls back as the product's does.
#[derive(Deserialize)]
pub(super) struct AuthReply {
    pub access_token: Secret,
    #[serde(default)]
    pub refresh_token: Option<Secret>,
    #[serde(default)]
    pub expires_in: Option<f64>,
    #[serde(default)]
    pub user: Option<AuthUser>,
    #[serde(default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub user_email: Option<String>,
}
#[derive(Default, Deserialize)]
pub(super) struct AuthUser {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
}
/// The JWT's `sub`, read without trusting it for anything but a name.
fn jwt_subject(token: &str) -> Option<String> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut parts = token.split('.');
    let (_, payload, _) = (parts.next()?, parts.next()?, parts.next()?);
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    value["sub"]
        .as_str()
        .map(str::to_owned)
        .filter(|s| !s.trim().is_empty())
}
/// `createLegacyUserId`: an account known only by its email on this API.
fn legacy_user(api: &str, email: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{api}\n{email}").as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("legacy:{}", &hex[..32])
}
#[derive(Clone)]
pub(super) struct Session {
    pub credential: Credential,
    pub access: Secret,
    pub until: Instant,
}
impl Session {
    /// A sign-in's session: the reply alone must name the account.
    pub fn from_reply(environment: Environment, value: AuthReply) -> Result<Self> {
        Self::from_reply_or(environment, value, None)
    }
    /// A refresh's session: what the reply leaves out comes from the
    /// credential it renewed (`fallbackEmail`, `fallbackRefreshToken`,
    /// `fallbackUserId`). No `expires_in` means no expiry.
    pub fn from_reply_or(
        environment: Environment,
        value: AuthReply,
        fallback: Option<&Credential>,
    ) -> Result<Self> {
        let text = |s: Option<String>| s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        let user = value.user.unwrap_or_default();
        let email = text(value.user_email)
            .or_else(|| text(user.email))
            .or_else(|| fallback.map(|c| c.email.clone()))
            .map(|e| e.to_lowercase())
            .ok_or(Error::InvalidResponse)?;
        let id = text(value.user_id)
            .or_else(|| text(user.id))
            .or_else(|| jwt_subject(&value.access_token.0))
            .or_else(|| fallback.map(|c| c.user.clone()))
            .unwrap_or_else(|| legacy_user(&environment.api, &email));
        let refresh = value
            .refresh_token
            .or_else(|| fallback.map(|c| c.refresh.clone()))
            .ok_or(Error::InvalidResponse)?;
        let credential = Credential {
            version: 1,
            environment,
            user: id,
            email,
            refresh,
        };
        if !credential.valid() || !value.access_token.valid() {
            return Err(Error::InvalidResponse);
        }
        let lifetime = value
            .expires_in
            .filter(|s| s.is_finite() && *s > 0.)
            .map_or(
                Duration::from_secs(10 * 365 * 24 * 3600),
                Duration::from_secs_f64,
            );
        Ok(Self {
            credential,
            access: value.access_token,
            until: Instant::now() + lifetime,
        })
    }
    pub fn fresh(&self) -> bool {
        self.until > Instant::now() + Duration::from_secs(60)
    }
}
/// Which page of the web sign-in the browser opens; the attempt is the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Entry {
    /// "Sign in to puppyone", which links to sign-up.
    #[default]
    SignIn,
    /// "Create your account" (`/login?mode=signup`), Cursor's App "Sign Up".
    SignUp,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    SignedOut,
    Restoring,
    SigningIn,
    Authenticated,
    Offline,
    Refreshing,
    SigningOut,
    StorageBlocked,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub environment: Environment,
    pub user: String,
    pub instance: uuid::Uuid,
    pub epoch: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub email: String,
    pub binding: Binding,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub epoch: u64,
    pub environment: Environment,
    pub status: Status,
    pub account: Option<Account>,
    pub error: Option<Error>,
    pub can_reopen: bool,
}
pub(super) struct Control {
    pub epoch: AtomicU64,
    closed: AtomicBool,
    pub changes: tokio::sync::watch::Sender<()>,
}
impl Control {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            epoch: AtomicU64::new(1),
            closed: AtomicBool::new(false),
            changes: tokio::sync::watch::channel(()).0,
        })
    }
    pub fn advance(&self) -> u64 {
        let next = self.epoch.fetch_add(1, Ordering::SeqCst) + 1;
        self.changes.send_replace(());
        next
    }
    pub fn fence(self: &Arc<Self>) -> Fence {
        Fence {
            control: self.clone(),
            epoch: self.epoch.load(Ordering::SeqCst),
            deadline: None,
            cancel: None,
        }
    }
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.advance();
    }
}
#[derive(Clone)]
pub(super) struct Fence {
    pub control: Arc<Control>,
    pub epoch: u64,
    pub deadline: Option<Instant>,
    pub cancel: Option<super::transport::Cancellation>,
}
impl Fence {
    pub fn check(&self) -> Result<()> {
        if let Some(cancel) = &self.cancel {
            cancel.check()?;
        }
        if self.control.closed.load(Ordering::SeqCst)
            || self.epoch != self.control.epoch.load(Ordering::SeqCst)
        {
            Err(Error::SessionChanged)
        } else if self.deadline.is_some_and(|d| Instant::now() >= d) {
            Err(Error::Expired)
        } else {
            Ok(())
        }
    }
}

pub struct ApiRequest {
    pub method: reqwest::Method,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub body: Option<serde_json::Value>,
    /// `Idempotency-Key` of a retried creation (`requestIdempotent`).
    pub idempotency_key: Option<String>,
}
impl ApiRequest {
    fn project_tail(&self) -> Option<&str> {
        self.path
            .strip_prefix("/projects/")
            .and_then(|p| p.split_once('/'))
            .and_then(|(project, tail)| (!project.is_empty()).then_some(tail))
    }
    fn project_endpoint(&self, endpoint: &str) -> bool {
        self.project_tail() == Some(endpoint)
    }
    /// `isSafeSessionRetry`: what may be sent once more under a newer
    /// session of the same account. Reads and the read-only context lookup;
    /// and the publication's own creations, which carry a UUIDv4
    /// idempotency key and a body fixed before the first attempt.
    pub fn safe_session_retry(&self) -> bool {
        use reqwest::Method;
        if matches!(self.method, Method::GET | Method::HEAD | Method::OPTIONS) {
            return true;
        }
        if self.method == Method::POST && self.project_endpoint("repository-context") {
            return true;
        }
        let keyed = self
            .idempotency_key
            .as_deref()
            .and_then(|k| uuid::Uuid::parse_str(k.trim()).ok())
            .is_some_and(|k| k.get_version_num() == 4);
        if !keyed {
            return false;
        }
        let segments: Vec<&str> = self.path.trim_end_matches('/').split('/').collect();
        let project = |i: usize| segments.get(i).is_some_and(|s| !s.is_empty());
        match (&self.method, segments.as_slice()) {
            (&Method::POST, _) if self.path == "/projects/" => true,
            (&Method::POST, ["", "projects", _, "git-credentials"]) => project(2),
            (&Method::POST, ["", "projects", _, "initialization", "abandon"]) => project(2),
            (&Method::DELETE, ["", "projects", _, "git-credentials", credential]) => {
                project(2) && !credential.is_empty()
            }
            _ => false,
        }
    }
    pub fn read_only(&self) -> bool {
        self.method == reqwest::Method::GET
            || self.method == reqwest::Method::HEAD
            || (self.method == reqwest::Method::POST && self.project_endpoint("repository-context"))
    }
    /// Whether a transport, timeout, cancellation or 5xx failure carries its
    /// own meaning instead of collapsing into `OutcomeUnknown`. Reads, keyed
    /// idempotent creations, and explicit workbench opening admission (`POST
    /// /projects/{id}/workbench`, whose server intent is idempotent and whose
    /// 5xx/503 body carries the structured `cloudOpeningFailure` code) keep
    /// their exact error and diagnostic.
    pub fn preserves_failure(&self) -> bool {
        let personal_agent_idempotent = self.method == reqwest::Method::POST
            && self.project_tail().is_some_and(|tail| {
                tail == "workbench/personal-agent/open"
                    || tail == "workbench/personal-agent/exec/ticket"
                    || (tail.starts_with("workbench/personal-agent/agents/")
                        && (tail.ends_with("/install")
                            || tail.ends_with("/auth/start")
                            || tail.ends_with("/auth/callback")
                            || tail.ends_with("/auth/logout")))
            });
        self.read_only()
            || self.safe_session_retry()
            || (self.method == reqwest::Method::POST && self.project_endpoint("workbench"))
            || personal_agent_idempotent
    }
    /// Opening/status have a server-side wait. Keep ordinary APIs bounded to
    /// 15 s, while allowing the explicit workbench handshake to finish.
    /// `GET /workbench?wait_seconds=20` observes up to 20 s and then runs
    /// `opening.prepare` (up to 35 s) in the same request on the server. A
    /// workbench file read or write has no deadline in the product
    /// (`sessionReadOptions`): an 8 MiB file on a slow link must not turn a
    /// save into an unknown outcome, so only a dead connection (10 minutes)
    /// ends one.
    pub fn timeout(&self) -> Duration {
        if let Some(tail) = self.project_tail() {
            if tail == "workbench/personal-agent/runs" && self.method == reqwest::Method::POST {
                return Duration::from_secs(1860);
            }
            if tail.starts_with("workbench/personal-agent/agents/")
                && tail.ends_with("/install")
                && self.method == reqwest::Method::POST
            {
                return Duration::from_secs(420);
            }
            if tail.starts_with("workbench/personal-agent/") {
                return Duration::from_secs(120);
            }
        }
        let workbench = self.project_endpoint("workbench");
        if self.project_endpoint("workbench/file") || self.project_endpoint("workbench/files") {
            Duration::from_secs(600)
        } else if workbench && self.method == reqwest::Method::POST {
            Duration::from_secs(120)
        } else if workbench
            && self.method == reqwest::Method::GET
            && self
                .query
                .iter()
                .any(|(k, v)| k == "wait_seconds" && v == "20")
        {
            Duration::from_secs(65)
        } else {
            Duration::from_secs(15)
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/unit/po_workspace/cloud/auth/model.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/integration/po_workspace/cloud/auth/model.rs"]
mod integration_tests;
