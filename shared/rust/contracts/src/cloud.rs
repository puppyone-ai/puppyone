//! Portable Cloud contract. Deciding whether a request can be replayed
//! depends on its operation and idempotency key, never the UI or transport.
pub mod deployment;

use std::time::Duration;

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

pub struct ApiRequest {
    pub method: http::Method,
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
        use http::Method;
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
        self.method == http::Method::GET
            || self.method == http::Method::HEAD
            || (self.method == http::Method::POST && self.project_endpoint("repository-context"))
    }
    /// Whether a transport, timeout, cancellation or 5xx failure carries its
    /// own meaning instead of collapsing into `OutcomeUnknown`. Reads, keyed
    /// idempotent creations, and explicit workbench opening admission (`POST
    /// /projects/{id}/workbench`, whose server intent is idempotent and whose
    /// 5xx/503 body carries the structured `cloudOpeningFailure` code) keep
    /// their exact error and diagnostic.
    pub fn preserves_failure(&self) -> bool {
        let personal_agent_idempotent = self.method == http::Method::POST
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
            || (self.method == http::Method::POST && self.project_endpoint("workbench"))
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
            if tail == "workbench/personal-agent/runs" && self.method == http::Method::POST {
                return Duration::from_secs(1860);
            }
            if tail.starts_with("workbench/personal-agent/agents/")
                && tail.ends_with("/install")
                && self.method == http::Method::POST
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
        } else if workbench && self.method == http::Method::POST {
            Duration::from_secs(120)
        } else if workbench
            && self.method == http::Method::GET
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
