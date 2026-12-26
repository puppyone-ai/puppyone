//! Common Cloud request transport. Each domain owns its requests and responses.
#[cfg(not(target_arch = "wasm32"))]
use super::account::{self as auth, Broker, Cancellation, model::Binding};
use po_contracts::cloud::ApiRequest;
use http::Method;
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The server answered with this status.
    Status(u16),
    /// A server failure or Personal Agent / Workbench refusal carrying reviewed
    /// structured diagnostics (`code`, `stage`, `retryable`, `X-Request-Id`).
    Detailed {
        status: u16,
        code: Option<&'static str>,
        stage: Option<&'static str>,
        retryable: Option<bool>,
        request_id: Option<po_contracts::cloud::RequestId>,
    },
    /// A mutation's outcome is unknown; never repeated automatically.
    Unknown,
    /// The response broke the contract.
    Invalid(&'static str),
    Unavailable,
    /// Hosted subscriptions are switched off: readings stay, selling stops.
    BillingDisabled,
    /// The selected organization/space reached its `projects.max` plan limit.
    ProjectLimitReached,
}
impl Error {
    pub fn status_code(&self) -> Option<u16> {
        match self {
            Self::Status(s) | Self::Detailed { status: s, .. } => Some(*s),
            _ => None,
        }
    }

    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::Detailed { code, .. } => *code,
            _ => None,
        }
    }

    pub fn seat_purchase_required(&self) -> bool {
        self.status_code() == Some(409) && self.code() == Some("seat_purchase_required")
    }

    pub fn stage(&self) -> Option<&'static str> {
        match self {
            Self::Detailed { stage, .. } => *stage,
            _ => None,
        }
    }

    pub fn retryable(&self) -> Option<bool> {
        match self {
            Self::Detailed { retryable, .. } => *retryable,
            _ => None,
        }
    }

    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::Detailed { request_id, .. } => request_id.as_ref().map(|id| id.as_str()),
            _ => None,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn from_auth(error: auth::Error) -> Self {
        match error {
            auth::Error::Response(404, Some(auth::BILLING_DISABLED), _) => Self::BillingDisabled,
            auth::Error::Response(403, Some(auth::PROJECT_LIMIT_EXCEEDED), _) => {
                Self::ProjectLimitReached
            }
            auth::Error::Response(s, reason, diag)
                if s >= 500
                    || matches!(s, 408 | 429)
                    || reason.is_some_and(|r| {
                        (s == 409 && r == "seat_purchase_required")
                            || r.starts_with("personal_agent_")
                            || r.starts_with("workbench_")
                            || r.starts_with("chat_app_")
                    }) =>
            {
                let stage = diag.stage.map(|st| st.as_str());
                if reason.is_some()
                    || stage.is_some()
                    || diag.retryable.is_some()
                    || diag.request_id.is_some()
                {
                    Self::Detailed {
                        status: s,
                        code: reason,
                        stage,
                        retryable: diag.retryable,
                        request_id: diag.request_id,
                    }
                } else {
                    Self::Status(s)
                }
            }
            auth::Error::Http(s) | auth::Error::Service(s, _) | auth::Error::Response(s, _, _) => {
                Self::Status(s)
            }
            auth::Error::InvalidCredentials => Self::Status(401),
            auth::Error::OutcomeUnknown => Self::Unknown,
            _ => Self::Unavailable,
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;

pub trait Transport: Send + Sync {
    fn request(&self, request: ApiRequest) -> Result<Value>;
}
#[cfg(not(target_arch = "wasm32"))]
pub struct BrokerTransport {
    pub broker: Arc<Broker>,
    pub binding: Binding,
    pub cancel: Cancellation,
}
#[cfg(not(target_arch = "wasm32"))]
impl Transport for BrokerTransport {
    fn request(&self, request: ApiRequest) -> Result<Value> {
        self.broker
            .request_scoped(&self.binding, &request, &self.cancel)
            .map_err(Error::from_auth)
    }
}

/// `{code, data}` yields `data`.
pub(super) fn unwrap(value: Value) -> Value {
    match value {
        Value::Object(mut map) if map.contains_key("data") => {
            map.remove("data").unwrap_or(Value::Null)
        }
        value => value,
    }
}
pub(super) fn decode<T: serde::de::DeserializeOwned>(
    value: Value,
    what: &'static str,
) -> Result<T> {
    serde_json::from_value(unwrap(value)).map_err(|_| Error::Invalid(what))
}
/// A path segment: nothing that would need escaping reaches a request.
pub(super) fn segment(id: &str) -> Result<&str> {
    if !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        Ok(id)
    } else {
        Err(Error::Invalid("identifier"))
    }
}
/// Requests for the account's Projects and spaces.
#[derive(Clone)]
pub struct Client {
    transport: Arc<dyn Transport>,
}
impl Client {
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self { transport }
    }
    pub fn transport(&self) -> Arc<dyn Transport> {
        self.transport.clone()
    }
    pub(super) fn send(
        &self,
        method: Method,
        path: String,
        body: Option<Value>,
        idempotency_key: Option<String>,
    ) -> Result<Value> {
        self.transport.request(ApiRequest {
            method,
            path,
            query: vec![],
            body,
            idempotency_key,
        })
    }
}

#[cfg(test)]
#[path = "../../../tests/regression/cloud/unit/po_client/cloud_access/services.rs"]
mod unit_tests;
