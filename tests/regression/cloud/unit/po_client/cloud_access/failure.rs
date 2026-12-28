use super::*;

fn d(status: Option<u16>, reason: Option<&str>, stage: Stage) -> (&'static str, Action) {
    let x = describe(status, reason, None, stage);
    (x.code, x.action)
}

#[test]
fn access_decisions_win_and_stages_stay_independent() {
    assert_eq!(
        d(Some(401), None, Stage::Project),
        ("project-sign-in-required", Action::Account)
    );
    assert_eq!(
        d(Some(403), None, Stage::Project),
        ("project-access-denied", Action::None)
    );
    assert_eq!(
        d(Some(403), None, Stage::Workspace),
        ("workspace-access-denied", Action::None)
    );
    assert_eq!(
        d(Some(402), None, Stage::Workspace),
        ("workspace-plan-required", Action::Account)
    );
    // An explicit 403 beats a misleading dependency hint.
    assert_eq!(
        d(
            Some(403),
            Some("project_authorization_unreachable"),
            Stage::Project
        ),
        ("project-access-denied", Action::None)
    );
    assert_eq!(
        d(Some(404), None, Stage::Project),
        ("project-unavailable", Action::None)
    );
    for status in [404, 405, 501] {
        assert_eq!(
            d(Some(status), None, Stage::Workspace),
            ("workspace-service-unavailable", Action::None)
        );
    }
}

#[test]
fn opening_reasons_map_to_their_product_messages() {
    for (reason, code, action) in [
        (
            "workbench_plan_required",
            "workspace-plan-required",
            Action::Account,
        ),
        (
            "repository_target_mismatch",
            "project-response-mismatch",
            Action::None,
        ),
        (
            "workbench_provider_not_configured",
            "workspace-not-configured",
            Action::None,
        ),
        (
            "workbench_provider_authentication",
            "workspace-not-configured",
            Action::None,
        ),
        (
            "workbench_protocol_mismatch",
            "workspace-service-unavailable",
            Action::None,
        ),
        (
            "workbench_access_denied",
            "workspace-access-denied",
            Action::None,
        ),
        (
            "workbench_requires_recovery",
            "workspace-recovery-required",
            Action::None,
        ),
        ("workbench_preparing", "workspace-preparing", Action::Retry),
    ] {
        assert_eq!(
            d(Some(409), Some(reason), Stage::Workspace),
            (code, action),
            "{reason}"
        );
    }
}

/// `cloudOpeningFailureClassification`: by the next step, and a moved
/// workspace is opened again.
#[test]
fn workspace_failures_say_what_to_do_next() {
    for (reason, code, action, reopen) in [
        (
            "workbench_start_timeout",
            "workspace-start-timeout",
            Action::Retry,
            false,
        ),
        (
            "workbench_connection_timeout",
            "workspace-start-timeout",
            Action::Retry,
            false,
        ),
        (
            "workbench_disk_lost",
            "workspace-disk-lost",
            Action::Retry,
            false,
        ),
        (
            "workbench_unavailable",
            "project-unavailable",
            Action::None,
            false,
        ),
        (
            "workbench_generation_changed",
            "workspace-changed",
            Action::Retry,
            true,
        ),
        (
            "workbench_not_running",
            "workspace-changed",
            Action::Retry,
            true,
        ),
        (
            "workbench_not_ready",
            "workspace-changed",
            Action::Retry,
            true,
        ),
        (
            "workbench_operation_replaced",
            "workspace-changed",
            Action::Retry,
            true,
        ),
        (
            "workbench_context_changed",
            "workspace-changed",
            Action::Retry,
            true,
        ),
    ] {
        let x = describe(Some(409), Some(reason), None, Stage::Workspace);
        assert_eq!(
            (x.code, x.action, x.reopen),
            (code, action, reopen),
            "{reason}"
        );
        assert_eq!(x.reason, Some(reason), "{reason}");
    }
    // The provider's own refusals carry their codes.
    let cause = from_auth(&AuthError::Service(
        409,
        crate::cloud_access::account::ServiceCode::GenerationChanged,
    ));
    assert_eq!(cause.reason, Some("workbench_generation_changed"));
    let diagnostic = crate::cloud_access::account::model::Diagnostic::read(
        &serde_json::json!({"data": {"code": "workbench_disk_lost", "retryable": false}}),
        Some("req-1:a.b"),
    );
    let cause = from_auth(&AuthError::Response(
        503,
        Some("workbench_disk_lost"),
        diagnostic,
    ));
    assert_eq!(cause.retryable, Some(false));
    assert_eq!(
        cause.request_id.map(|r| r.as_str().to_owned()).as_deref(),
        Some("req-1:a.b")
    );
    // A request id is a plain token or nothing.
    assert!(RequestId::parse("bad id").is_none());
    assert!(RequestId::parse(&"x".repeat(129)).is_none());
    assert!(RequestId::parse(&"x".repeat(128)).is_some());
}

/// `cloudFailurePresentation`: structured evidence alone decides the
/// reason, the same way for the connection notice and the opening; an
/// access decision wins over a dependency hint; exception text and
/// unknown codes never become a reason.
#[test]
fn connection_reasons_come_from_structured_evidence_only() {
    for (status, reason, code) in [
        (
            None,
            Some("CLOUD_TRANSPORT_UNAVAILABLE"),
            "connection-unreachable",
        ),
        (None, Some("CLOUD_REQUEST_TIMEOUT"), "connection-timeout"),
        (
            Some(503),
            Some("project_authorization_unreachable"),
            "access-check-unreachable",
        ),
        (
            Some(503),
            Some("project_authorization_timeout"),
            "access-check-timeout",
        ),
        (
            Some(503),
            Some("project_authorization_unavailable"),
            "access-check-unavailable",
        ),
        (
            Some(503),
            Some("database_schema_outdated"),
            "service-updating",
        ),
        (
            Some(503),
            Some("workbench_connection_unavailable"),
            "workspace-connection-unavailable",
        ),
        (Some(503), None, "service-unavailable"),
        (Some(502), None, "service-unavailable"),
        (Some(504), None, "connection-timeout"),
        (Some(429), None, "service-busy"),
        (Some(426), None, "app-update-required"),
    ] {
        assert_eq!(
            connection(status, reason),
            Some(code),
            "{status:?} {reason:?}"
        );
        assert_eq!(describe(status, reason, None, Stage::Project).code, code);
    }
    for status in [401, 403, 404] {
        let hint = Some("project_authorization_unreachable");
        assert_eq!(connection(Some(status), hint), None, "{status}");
        assert_ne!(
            describe(Some(status), hint, None, Stage::Project).action,
            Action::Retry,
            "{status}"
        );
    }
    // Prose and unknown codes are not evidence.
    assert_eq!(
        connection(None, Some("proxy database migration failure")),
        None
    );
    assert_eq!(connection(None, Some("constructor")), None);
    let private = describe(
        Some(503),
        Some("private_customer_key"),
        None,
        Stage::Project,
    );
    assert_eq!(
        (private.code, private.status, private.reason),
        ("service-unavailable", Some(503), None)
    );
    // Configuration and protocol failures do not offer a retry.
    let unconfigured = describe(
        Some(503),
        Some("workbench_provider_not_configured"),
        None,
        Stage::Workspace,
    );
    assert_eq!(
        (unconfigured.code, unconfigured.action),
        ("workspace-not-configured", Action::None)
    );
    assert_eq!(
        describe(Some(426), None, None, Stage::Project).action,
        Action::None
    );
    // Without a specific cause the failed workspace operation is kept.
    assert_eq!(
        d(Some(503), None, Stage::Workspace),
        ("workspace-open-failed", Action::Retry)
    );
}

#[test]
fn connection_failures_describe_the_boundary_not_a_cause() {
    assert_eq!(
        d(None, Some("CLOUD_TRANSPORT_UNAVAILABLE"), Stage::Project),
        ("connection-unreachable", Action::Retry)
    );
    assert_eq!(
        d(Some(504), None, Stage::Project),
        ("connection-timeout", Action::Retry)
    );
    assert_eq!(
        d(Some(408), None, Stage::Project),
        ("connection-timeout", Action::Retry)
    );
    assert_eq!(
        d(Some(429), None, Stage::Project),
        ("service-busy", Action::Retry)
    );
    assert_eq!(
        d(Some(426), None, Stage::Project),
        ("app-update-required", Action::None)
    );
    assert_eq!(
        d(Some(503), Some("database_schema_outdated"), Stage::Project),
        ("service-updating", Action::Retry)
    );
    assert_eq!(
        d(
            Some(503),
            Some("project_authorization_timeout"),
            Stage::Project
        ),
        ("access-check-timeout", Action::Retry)
    );
    assert_eq!(
        d(Some(500), None, Stage::Project),
        ("service-unavailable", Action::Retry)
    );
    // A bare 5xx after authorization is an opening failure, not a guess.
    assert_eq!(
        d(Some(500), None, Stage::Workspace),
        ("workspace-open-failed", Action::Retry)
    );
    assert_eq!(
        describe(None, None, Some(false), Stage::Project).action,
        Action::None
    );
    assert_eq!(
        title("access-check-timeout"),
        Some("cloud.recovery.accessCheckTitle")
    );
    assert_eq!(title("workspace-open-failed"), None);
    // Unknown server codes never become diagnostics.
    assert_eq!(
        describe(Some(500), Some("ECONNRESET at db"), None, Stage::Project).reason,
        None
    );
}

#[test]
fn a_billing_or_start_failure_never_suggests_asking_for_project_access() {
    for status in [402, 503] {
        for reason in ["runtime_credit_insufficient", "workbench_hours_exhausted"] {
            let result = describe(Some(status), Some(reason), Some(false), Stage::Workspace);
            assert_eq!(
                (result.code, result.action),
                ("workspace-hours-exhausted", Action::Account)
            );
            assert_eq!(result.reason, Some(reason));
            assert_eq!(title(result.code), Some("cloud.recovery.hoursTitle"));
        }
    }
    for (reason, code, action) in [
        (
            "workbench_billing_pending",
            "workspace-billing-pending",
            Action::Retry,
        ),
        (
            "workbench_billing_conflict",
            "workspace-billing-conflict",
            Action::None,
        ),
        (
            "workbench_billing_unavailable",
            "workspace-billing-unavailable",
            Action::Retry,
        ),
        (
            "workbench_start_conflict",
            "workspace-start-conflict",
            Action::Retry,
        ),
        (
            "workbench_start_failed",
            "workspace-start-failed",
            Action::Retry,
        ),
        ("workbench_busy", "service-busy", Action::Retry),
    ] {
        let result = describe(Some(503), Some(reason), None, Stage::Workspace);
        assert_eq!(
            (result.code, result.action, result.reason),
            (code, action, Some(reason))
        );
        assert!(!result.reopen);
        let blocked = describe(Some(503), Some(reason), Some(false), Stage::Workspace);
        assert_eq!(blocked.action, Action::None);
        assert_eq!(
            d(Some(403), Some(reason), Stage::Workspace),
            ("workspace-access-denied", Action::None)
        );
    }
}
