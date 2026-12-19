use super::*;

/// N-17: a rejected grant ends a sign-in, but a refresh's credential is
/// gone only on a 401.
#[test]
fn only_a_401_invalidates_a_refresh() {
    let grant = serde_json::json!({"error_code": "invalid_grant"});
    assert_eq!(response_error(400, &grant), Error::InvalidCredentials);
    assert_eq!(refresh_error(400, &grant), Error::Http(400));
    assert_eq!(refresh_error(401, &grant), Error::InvalidCredentials);
}
/// PL-3: switched-off billing is told apart from any other 404, by its
/// code or the two fixed messages, and nothing else of the body survives.
#[test]
fn switched_off_billing_is_a_fixed_reason() {
    let disabled = Error::Response(404, Some(BILLING_DISABLED), Default::default());
    for body in [
        serde_json::json!({"code": 1004, "message": "Billing is not enabled", "data": null}),
        serde_json::json!({"detail": "Hosting subscriptions are not available."}),
        serde_json::json!({"detail": {"code": "hosting_billing_disabled"}}),
    ] {
        assert_eq!(response_error(404, &body), disabled);
    }
    let other = serde_json::json!({"code": 1004, "message": "Organization not found"});
    assert_eq!(response_error(404, &other), Error::Http(404));
    let wrong_status = serde_json::json!({"message": "Billing is not enabled"});
    assert_ne!(response_error(500, &wrong_status), disabled);
}

#[test]
fn cloud_agent_refusals_keep_only_allowlisted_codes() {
    for (status, body, expected) in [
        (
            409,
            serde_json::json!({"detail": {"code": "agent_session_busy"}}),
            "agent_session_busy",
        ),
        (
            409,
            serde_json::json!({"detail": {"code": "project_agent_not_ready"}}),
            "project_agent_not_ready",
        ),
        (
            409,
            serde_json::json!({"detail": {"code": "interactive_workspace_required"}}),
            "interactive_workspace_required",
        ),
        (
            409,
            serde_json::json!({"detail": "Configure an Agent model before submitting"}),
            "agent_model_unconfigured",
        ),
        (
            409,
            serde_json::json!({"detail": "Agent is paused or unavailable"}),
            "agent_unavailable",
        ),
        (
            409,
            serde_json::json!({"detail": "Request identity was reused with different input"}),
            "agent_request_conflict",
        ),
    ] {
        assert_eq!(
            response_error(status, &body),
            Error::Response(status, Some(expected), Default::default())
        );
    }
    assert_eq!(
        response_error(
            503,
            &serde_json::json!({"detail": {"code": "managed_agent_inference_disabled"}})
        ),
        Error::Response(
            503,
            Some("managed_agent_inference_disabled"),
            Default::default()
        )
    );
    // Arbitrary unreviewed prose never survives into Error::Response.
    let unreviewed = serde_json::json!({"detail": "Arbitrary database text"});
    assert_eq!(response_error(409, &unreviewed), Error::Http(409));
}

/// Picking a Slack channel: each reviewed refusal keeps its code.
#[test]
fn chat_app_refusals_keep_only_allowlisted_codes() {
    for (status, code) in [
        (409, "chat_app_channel_private"),
        (409, "chat_app_channel_taken"),
        (409, "chat_app_reconnect_needed"),
        (429, "chat_app_rate_limited"),
    ] {
        let body = serde_json::json!({"detail": {"code": code}});
        assert_eq!(
            response_error(status, &body),
            Error::Response(status, Some(code), Default::default())
        );
    }
    let unreviewed = serde_json::json!({"detail": {"code": "chat_app_something_new"}});
    assert_eq!(response_error(409, &unreviewed), Error::Http(409));
}

#[test]
fn removed_computer_403_keeps_its_code_and_other_403s_stay_plain() {
    for code in ["device_revoked", "session_revoked"] {
        let body = serde_json::json!({ "detail": { "code": code } });
        assert!(matches!(
            response_error(403, &body),
            Error::Response(403, Some(kept), _) if kept == code
        ));
    }
    let other = serde_json::json!({ "detail": { "code": "device_mismatch" } });
    assert!(matches!(response_error(403, &other), Error::Http(403)));
}

#[test]
fn project_limit_403_is_distinguished_from_permission_denied() {
    let quota = serde_json::json!({
        "code": 1003,
        "message": "Entitlement required",
        "data": {
            "code": "entitlement_required",
            "reason": "limit_exceeded",
            "limit": "projects.max",
            "current": 3,
            "maximum": 3
        }
    });
    assert_eq!(
        response_error(403, &quota),
        Error::Response(403, Some(PROJECT_LIMIT_EXCEEDED), Default::default())
    );
    for limit in [
        "storage.max_bytes",
        "upload.max_single_file_bytes",
        "unknown",
    ] {
        let mut other = quota.clone();
        other["data"]["limit"] = serde_json::json!(limit);
        assert_eq!(response_error(403, &other), Error::Http(403));
    }
    let needs_seat = serde_json::json!({"data":{"code":"seat_purchase_required"}});
    assert!(matches!(
        response_error(409, &needs_seat),
        Error::Response(409, Some("seat_purchase_required"), _)
    ));
    assert_eq!(response_error(403, &needs_seat), Error::Http(403));
    for status in [403, 409, 503] {
        let error = crate::workspace::cloud::services::Error::from_auth(Error::Response(
            status,
            Some("seat_purchase_required"),
            Default::default(),
        ));
        assert_eq!(error.seat_purchase_required(), status == 409);
    }
    let forbidden = serde_json::json!({"message": "Not a member of this organization"});
    assert_eq!(response_error(403, &forbidden), Error::Http(403));
}
