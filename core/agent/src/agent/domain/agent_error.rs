//! The product's Agent failures are `Error` objects carrying optional
//! properties (`code`, `retryable`, `actions`, `runtimeId`, `operation`,
//! `stage`, `status`, `deliveryOutcome`, …) that callers read and IPC
//! serializes (`agentOperationFailure`). [`AgentError`] is that object.
use crate::agent::contract::ContractError;
use serde_json::Value;

/// Strongly-typed known error codes across Agent runtime, transport, history,
/// and model-connection boundaries.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AgentErrorCode {
    ProviderSessionUnavailable,
    ModelBindingChanged,
    HistorySourceChanged,
    HistoryReadFailed,
    HistoryQueryFailed,
    AuthenticationRequired,
    AuthenticationExpired,
    AgentDeliveryUnknown,
    JsonlRpcTimeout,
    JsonlRpcDeliveryUnknown,
    PiRpcTimeout,
    PiRpcDeliveryUnknown,
    PiRpcError,
    FilesystemBusy,
    InvalidParams,
    IoNotFound,
    IoPermissionDenied,
    IoAlreadyExists,
    Custom(String),
}

impl AgentErrorCode {
    pub fn as_str(&self) -> &str {
        match self {
            Self::ProviderSessionUnavailable => "AGENT_PROVIDER_SESSION_UNAVAILABLE",
            Self::ModelBindingChanged => "MODEL_BINDING_CHANGED",
            Self::HistorySourceChanged => "HISTORY_SOURCE_CHANGED",
            Self::HistoryReadFailed => "HISTORY_READ_FAILED",
            Self::HistoryQueryFailed => "HISTORY_QUERY_FAILED",
            Self::AuthenticationRequired => "AUTHENTICATION_REQUIRED",
            Self::AuthenticationExpired => "AUTHENTICATION_EXPIRED",
            Self::AgentDeliveryUnknown => "AGENT_DELIVERY_UNKNOWN",
            Self::JsonlRpcTimeout => "JSONL_RPC_TIMEOUT",
            Self::JsonlRpcDeliveryUnknown => "JSONL_RPC_DELIVERY_UNKNOWN",
            Self::PiRpcTimeout => "PI_RPC_TIMEOUT",
            Self::PiRpcDeliveryUnknown => "PI_RPC_DELIVERY_UNKNOWN",
            Self::PiRpcError => "PI_RPC_ERROR",
            Self::FilesystemBusy => "filesystem-busy",
            Self::InvalidParams => "-32602",
            Self::IoNotFound => "ENOENT",
            Self::IoPermissionDenied => "EACCES",
            Self::IoAlreadyExists => "EEXIST",
            Self::Custom(raw) => raw.as_str(),
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "AGENT_PROVIDER_SESSION_UNAVAILABLE" => Self::ProviderSessionUnavailable,
            "MODEL_BINDING_CHANGED" => Self::ModelBindingChanged,
            "HISTORY_SOURCE_CHANGED" => Self::HistorySourceChanged,
            "HISTORY_READ_FAILED" => Self::HistoryReadFailed,
            "HISTORY_QUERY_FAILED" => Self::HistoryQueryFailed,
            "AUTHENTICATION_REQUIRED" => Self::AuthenticationRequired,
            "AUTHENTICATION_EXPIRED" => Self::AuthenticationExpired,
            "AGENT_DELIVERY_UNKNOWN" => Self::AgentDeliveryUnknown,
            "JSONL_RPC_TIMEOUT" => Self::JsonlRpcTimeout,
            "JSONL_RPC_DELIVERY_UNKNOWN" => Self::JsonlRpcDeliveryUnknown,
            "PI_RPC_TIMEOUT" => Self::PiRpcTimeout,
            "PI_RPC_DELIVERY_UNKNOWN" => Self::PiRpcDeliveryUnknown,
            "PI_RPC_ERROR" => Self::PiRpcError,
            "filesystem-busy" => Self::FilesystemBusy,
            "-32602" => Self::InvalidParams,
            "ENOENT" => Self::IoNotFound,
            "EACCES" => Self::IoPermissionDenied,
            "EEXIST" => Self::IoAlreadyExists,
            other => Self::Custom(other.to_string()),
        }
    }

    /// Whether this error code itself proves a native command's delivery
    /// outcome is ambiguous (timeout or transport drop after dispatch).
    pub const fn is_delivery_unknown(&self) -> bool {
        matches!(
            self,
            Self::AgentDeliveryUnknown
                | Self::JsonlRpcTimeout
                | Self::JsonlRpcDeliveryUnknown
                | Self::PiRpcTimeout
                | Self::PiRpcDeliveryUnknown
        )
    }
}

/// Typed command delivery certainty attached by native transport boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeliveryOutcome {
    /// A request may already have executed on the native harness before the
    /// transport timed out or closed.
    Unknown,
    /// Native execution outcome was authoritatively observed.
    Confirmed,
}

impl DeliveryOutcome {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Confirmed => "confirmed",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "unknown" => Some(Self::Unknown),
            "confirmed" => Some(Self::Confirmed),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentError {
    /// `error.message`.
    pub message: String,
    /// Every other property, read through `Deref` (`error.code`).
    pub props: Box<ErrorProps>,
}

/// The optional properties of an [`AgentError`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ErrorProps {
    /// `error.name`.
    pub name: Option<String>,
    pub code: Option<String>,
    pub retryable: Option<bool>,
    pub actions: Vec<String>,
    pub runtime_id: Option<String>,
    pub operation: Option<String>,
    pub stage: Option<String>,
    pub status: Option<String>,
    /// `error.deliveryOutcome` (`"unknown"` when a native request may have run).
    pub delivery_outcome: Option<String>,
    /// `error.clientUserMessageId`.
    pub client_user_message_id: Option<String>,
    /// Any other property an adapter attached.
    pub extra: Option<Value>,
    /// The structured failure an operation reported (`AgentOperationError`).
    pub failure: Option<Box<crate::agent::contract::dto::OperationFailure>>,
    /// A known failure's message parameters (`AgentKnownError`).
    pub params: Option<crate::agent::contract::dto::ErrorParams>,
}

impl std::ops::Deref for AgentError {
    type Target = ErrorProps;
    fn deref(&self) -> &ErrorProps {
        &self.props
    }
}

impl std::ops::DerefMut for AgentError {
    fn deref_mut(&mut self) -> &mut ErrorProps {
        &mut self.props
    }
}

pub type AgentResult<T> = Result<T, AgentError>;

impl AgentError {
    /// `new Error(message)`.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            props: Box::default(),
        }
    }

    /// `Object.assign(new Error(message), { code })`.
    pub fn coded(code: &str, message: impl Into<String>) -> Self {
        Self::new(message).with_code(code)
    }

    /// Construct an [`AgentError`] with a strongly-typed [`AgentErrorCode`].
    pub fn with_typed_code(code: AgentErrorCode, message: impl Into<String>) -> Self {
        Self::new(message).with_error_code(code)
    }

    pub fn with_code(mut self, code: &str) -> Self {
        self.code = Some(code.into());
        self
    }

    pub fn with_error_code(mut self, code: AgentErrorCode) -> Self {
        self.code = Some(code.as_str().to_string());
        self
    }

    pub fn with_delivery_outcome(mut self, outcome: DeliveryOutcome) -> Self {
        self.delivery_outcome = Some(outcome.as_str().to_string());
        self
    }

    pub fn with_retryable(mut self, retryable: bool) -> Self {
        self.retryable = Some(retryable);
        self
    }

    pub fn with_name(mut self, name: &str) -> Self {
        self.name = Some(name.into());
        self
    }

    /// `error.code === code`.
    pub fn is(&self, code: &str) -> bool {
        self.code.as_deref() == Some(code)
    }

    /// Strongly-typed view of `error.code`.
    pub fn error_code(&self) -> Option<AgentErrorCode> {
        self.code.as_deref().map(AgentErrorCode::parse)
    }

    /// Compare `error.code` against a strongly-typed [`AgentErrorCode`].
    pub fn is_code(&self, code: AgentErrorCode) -> bool {
        self.code.as_deref() == Some(code.as_str())
    }

    /// Strongly-typed view of `error.delivery_outcome`.
    pub fn delivery_outcome_kind(&self) -> Option<DeliveryOutcome> {
        self.delivery_outcome
            .as_deref()
            .and_then(DeliveryOutcome::parse)
    }

    /// Whether delivery outcome is explicitly marked [`DeliveryOutcome::Unknown`]
    /// (without inferring from error codes).
    pub fn has_unknown_delivery_outcome(&self) -> bool {
        self.delivery_outcome_kind() == Some(DeliveryOutcome::Unknown)
    }

    /// Whether either `delivery_outcome` or `code` indicates ambiguous native
    /// command delivery.
    pub fn is_delivery_unknown(&self) -> bool {
        self.has_unknown_delivery_outcome()
            || self
                .error_code()
                .is_some_and(|code| code.is_delivery_unknown())
    }
}

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AgentError {}

impl From<ContractError> for AgentError {
    fn from(error: ContractError) -> Self {
        Self::new(error.0).with_name("TypeError")
    }
}

impl From<crate::agent::domain::agent_session_actor::ActorError> for AgentError {
    fn from(error: crate::agent::domain::agent_session_actor::ActorError) -> Self {
        Self::new(error.0)
    }
}

impl From<std::io::Error> for AgentError {
    fn from(error: std::io::Error) -> Self {
        let code = match error.kind() {
            std::io::ErrorKind::NotFound => Some(AgentErrorCode::IoNotFound),
            std::io::ErrorKind::PermissionDenied => Some(AgentErrorCode::IoPermissionDenied),
            std::io::ErrorKind::AlreadyExists => Some(AgentErrorCode::IoAlreadyExists),
            _ => None,
        };
        let message = error.to_string();
        let error = Self::new(message);
        match code {
            Some(code) => error.with_error_code(code),
            None => error,
        }
    }
}

impl From<crate::agent::domain::agent_reference_error::AgentReferenceError> for AgentError {
    fn from(error: crate::agent::domain::agent_reference_error::AgentReferenceError) -> Self {
        Self::coded(error.code, error.message).with_name("AgentReferenceError")
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn round_trips_typed_error_codes_and_delivery_outcomes() {
        for code in [
            AgentErrorCode::ProviderSessionUnavailable,
            AgentErrorCode::ModelBindingChanged,
            AgentErrorCode::HistorySourceChanged,
            AgentErrorCode::HistoryReadFailed,
            AgentErrorCode::HistoryQueryFailed,
            AgentErrorCode::AuthenticationRequired,
            AgentErrorCode::AuthenticationExpired,
            AgentErrorCode::AgentDeliveryUnknown,
            AgentErrorCode::JsonlRpcTimeout,
            AgentErrorCode::JsonlRpcDeliveryUnknown,
            AgentErrorCode::PiRpcTimeout,
            AgentErrorCode::PiRpcDeliveryUnknown,
            AgentErrorCode::PiRpcError,
            AgentErrorCode::FilesystemBusy,
            AgentErrorCode::InvalidParams,
            AgentErrorCode::IoNotFound,
            AgentErrorCode::IoPermissionDenied,
            AgentErrorCode::IoAlreadyExists,
            AgentErrorCode::Custom("CUSTOM_CODE".into()),
        ] {
            assert_eq!(AgentErrorCode::parse(code.as_str()), code);
            let err = AgentError::with_typed_code(code.clone(), "msg");
            assert!(err.is_code(code.clone()));
            assert_eq!(err.error_code(), Some(code));
        }

        let unknown = AgentError::with_typed_code(AgentErrorCode::JsonlRpcTimeout, "timed out")
            .with_delivery_outcome(DeliveryOutcome::Unknown);
        assert_eq!(
            unknown.delivery_outcome_kind(),
            Some(DeliveryOutcome::Unknown)
        );
        assert!(unknown.has_unknown_delivery_outcome());
        assert!(unknown.is_delivery_unknown());

        let code_only = AgentError::with_typed_code(AgentErrorCode::PiRpcDeliveryUnknown, "closed");
        assert!(!code_only.has_unknown_delivery_outcome());
        assert!(code_only.is_delivery_unknown());

        let confirmed = AgentError::with_typed_code(AgentErrorCode::PiRpcError, "rejected")
            .with_delivery_outcome(DeliveryOutcome::Confirmed);
        assert_eq!(
            confirmed.delivery_outcome_kind(),
            Some(DeliveryOutcome::Confirmed)
        );
        assert!(!confirmed.is_delivery_unknown());
    }
}
