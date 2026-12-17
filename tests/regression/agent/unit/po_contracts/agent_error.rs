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
