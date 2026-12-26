use super::{Failure, Recovery};
use crate::cloud_access::account::Error;

/// `electron.cloud-ipc.test.mjs` (opening diagnostics): a failed opening
/// request is one local line naming its stage, method, status, code,
/// retry decision, request id and duration — never the project or a
/// path; a cancelled or superseded request writes nothing.
#[test]
fn an_opening_failure_is_one_private_line_and_a_cancellation_is_none() {
    use crate::cloud_access::account::model::Diagnostic;
    use reqwest::Method;
    use std::time::Duration;
    let ours = |id: &str| {
        crate::platform::diagnostics::recorded("[cloud-opening] request failed")
            .into_iter()
            .filter(|l| l["fields"]["request_id"] == id)
            .collect::<Vec<_>>()
    };
    let diagnostic = Diagnostic::read(
        &serde_json::json!({"data": {"retryable": true}}),
        Some("req-opening-log-9"),
    );
    super::record_failure_elapsed(
        "open",
        &Method::POST,
        &Error::Response(503, Some("workbench_connection_unavailable"), diagnostic),
        Duration::from_millis(5),
    );
    let lines = ours("req-opening-log-9");
    assert_eq!(lines.len(), 1);
    let fields = lines[0]["fields"].as_object().unwrap();
    assert_eq!(
        serde_json::Value::Object(fields.clone()),
        serde_json::json!({"stage": "open", "method": "POST", "status": 503,
                "code": "workbench_connection_unavailable", "retryable": true,
                "request_id": "req-opening-log-9", "duration_ms": 5})
    );
    let quiet = Diagnostic::read(&serde_json::json!({}), Some("req-opening-quiet"));
    for error in [Error::Cancelled, Error::SessionChanged] {
        super::record_failure_elapsed("status", &Method::GET, &error, Duration::ZERO);
    }
    super::record_failure_elapsed(
        "status",
        &Method::GET,
        &Error::Response(500, None, quiet),
        Duration::ZERO,
    );
    assert_eq!(ours("req-opening-quiet").len(), 1, "only the real failure");
}

/// `cloudOpeningFailureClassification`: what "Couldn't open Cloud
/// Computer" says, decided by what the person can do next, and the
/// server's code and request id shown beside it.
#[test]
fn workspace_opening_failures_say_what_to_do_next_and_carry_their_diagnostics() {
    use crate::cloud_access::account::model::Diagnostic;
    use Recovery::{Account, None as Nothing, Retry};
    for (label, status, reason, code, recovery, reopen) in [
        (
            "server start deadline",
            503,
            Some("workbench_start_timeout"),
            "workspace-start-timeout",
            Retry,
            false,
        ),
        (
            "client start deadline",
            504,
            Some("workbench_start_timeout"),
            "workspace-start-timeout",
            Retry,
            false,
        ),
        (
            "readiness timeout",
            503,
            Some("workbench_connection_timeout"),
            "workspace-start-timeout",
            Retry,
            false,
        ),
        (
            "still starting",
            503,
            Some("workbench_preparing"),
            "workspace-preparing",
            Retry,
            false,
        ),
        (
            "connection lost",
            503,
            Some("workbench_connection_unavailable"),
            "workspace-connection-unavailable",
            Retry,
            false,
        ),
        (
            "unclassified server error",
            500,
            None,
            "workspace-open-failed",
            Retry,
            false,
        ),
        (
            "gateway error",
            502,
            None,
            "workspace-open-failed",
            Retry,
            false,
        ),
        (
            "observer capacity",
            503,
            Some("workbench_observer_capacity"),
            "workspace-open-failed",
            Retry,
            false,
        ),
        (
            "generation replaced",
            409,
            Some("workbench_generation_changed"),
            "workspace-changed",
            Retry,
            true,
        ),
        (
            "paused during handoff",
            409,
            Some("workbench_not_running"),
            "workspace-changed",
            Retry,
            true,
        ),
        (
            "not ready",
            409,
            Some("workbench_not_ready"),
            "workspace-changed",
            Retry,
            true,
        ),
        (
            "operation fenced",
            409,
            Some("workbench_operation_replaced"),
            "workspace-changed",
            Retry,
            true,
        ),
        (
            "authorization revision moved",
            409,
            Some("workbench_context_changed"),
            "workspace-changed",
            Retry,
            true,
        ),
        (
            "disk lost",
            503,
            Some("workbench_disk_lost"),
            "workspace-disk-lost",
            Retry,
            false,
        ),
        (
            "needs recovery",
            409,
            Some("workbench_requires_recovery"),
            "workspace-recovery-required",
            Nothing,
            false,
        ),
        (
            "plan required",
            402,
            None,
            "workspace-plan-required",
            Account,
            false,
        ),
        (
            "access denied",
            403,
            Some("workbench_access_denied"),
            "workspace-access-denied",
            Nothing,
            false,
        ),
        (
            "project not ready",
            409,
            Some("workbench_unavailable"),
            "project-unavailable",
            Nothing,
            false,
        ),
        (
            "provider not configured",
            503,
            Some("workbench_provider_not_configured"),
            "workspace-not-configured",
            Nothing,
            false,
        ),
    ] {
        let failure = Failure::described(Some(status), reason, None);
        assert_eq!(
            (failure.code, failure.recovery, failure.reopen),
            (code, recovery, reopen),
            "{label}"
        );
    }
    // The server's code and request id beside the message.
    let failure = Failure::auth(Error::Response(
        503,
        Some("workbench_start_timeout"),
        Diagnostic::read(&serde_json::json!({}), Some("req-7f3a")),
    ));
    assert_eq!(
        failure.diagnostic(),
        Some((
            Some("workbench_start_timeout".to_owned()),
            Some("req-7f3a".to_owned())
        ))
    );
    // The HTTP status when the server named no code.
    assert_eq!(
        Failure::auth(Error::Http(500)).diagnostic(),
        Some((Some("HTTP 500".to_owned()), None))
    );
    // No server string outside the workspace namespace, no malformed
    // request id.
    let private = Failure::auth(Error::Response(
        503,
        None,
        Diagnostic::read(&serde_json::json!({}), Some("id with spaces")),
    ));
    assert_eq!(
        private.diagnostic(),
        Some((Some("HTTP 503".to_owned()), None))
    );
    assert_eq!(
        Failure::described(Some(503), Some("private_customer_key"), None).diagnostic(),
        Some((Some("HTTP 503".to_owned()), None))
    );
    // Nothing to report without a server answer.
    assert_eq!(Failure::auth(Error::Cancelled).diagnostic(), None);
}

#[test]
fn opening_failures_preserve_status_and_access_recovery() {
    // The presentation must distinguish access/account decisions from a
    // retryable opening, and retain only numeric HTTP diagnostics.
    for (status, code, recovery) in [
        (401, "project-sign-in-required", Recovery::Account),
        (402, "workspace-plan-required", Recovery::Account),
        (403, "workspace-access-denied", Recovery::None),
        (404, "workspace-service-unavailable", Recovery::None),
        (426, "app-update-required", Recovery::None),
        (429, "service-busy", Recovery::Retry),
    ] {
        let failure = Failure::auth(Error::Http(status));
        assert_eq!(
            (failure.status, failure.code, failure.recovery),
            (Some(status), code, recovery)
        );
    }
    assert_eq!(Failure::auth(Error::Cancelled).recovery, Recovery::None);
}

#[test]
fn stale_running_workspace_and_open_post_failures_preserve_codes_reopen_and_reuse_entries() {
    use crate::cloud_access::account::{
        Cancellation, ServiceCode, model::Diagnostic, responding_account_fixture,
    };
    use serde_json::json;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let context_ok = || {
        json!({
            "code": 0,
            "data": {
                "target": {"kind": "project_root", "project_id": "project-a"},
                "project": {
                    "id": "project-a",
                    "name": "My project 0813",
                    "capabilities": ["content.read", "content.write"]
                },
                "scope_path": null
            }
        })
    };
    let generation = "9bb16f54-dfe9-4d26-8c68-c7b1ae97d859";

    // 1. POST /workbench (`stage: "open"`) returning 503 `workbench_preparing`
    // keeps its product code, retry action, and request id.
    let open_diag = Diagnostic::read(
        &json!({"data": {"code": "workbench_preparing", "retryable": true}}),
        Some("req-open-503"),
    );
    let (broker, _rx) = responding_account_fixture(Arc::new(move |req| {
        if req.path.ends_with("/repository-context") {
            return Ok(context_ok());
        }
        if req.path.ends_with("/workbench") && req.method == reqwest::Method::GET {
            return Ok(json!({
                "workspace": {
                    "id": "ws-1",
                    "project_id": "project-a",
                    "generation": generation,
                    "state": "paused",
                    "operation": null
                }
            }));
        }
        if req.path.ends_with("/workbench") && req.method == reqwest::Method::POST {
            return Err(Error::Response(503, Some("workbench_preparing"), open_diag));
        }
        panic!("unexpected request {} {}", req.method, req.path);
    }));
    let binding = broker.signed_in_binding().unwrap();
    let failure = super::prepare(
        broker,
        binding,
        super::Target::ProjectRoot {
            project_id: "project-a".into(),
        },
        &Cancellation::default(),
        false,
        |_| {},
    )
    .err()
    .unwrap();
    assert_eq!(failure.code, "workspace-preparing");
    assert_eq!(failure.recovery, Recovery::Retry);
    assert_eq!(
        failure.diagnostic(),
        Some((
            Some("workbench_preparing".into()),
            Some("req-open-503".into())
        ))
    );
    let logged = crate::platform::diagnostics::recorded("[cloud-opening] request failed");
    let open_log = logged
        .iter()
        .find(|l| l["fields"]["request_id"] == "req-open-503")
        .expect("open stage log");
    assert_eq!(open_log["fields"]["stage"], "open");
    assert_eq!(open_log["fields"]["code"], "workbench_preparing");

    // 2. GET /workbench/files (`stage: "files"`, e.g. WorkerLost on a 2-day-old
    // workspace whose DB row still says `running`) preserves `workbench_preparing`
    // and its request id instead of collapsing into a blank `workspace-open-failed`.
    let files_diag = Diagnostic::read(
        &json!({"data": {"code": "workbench_preparing", "retryable": true}}),
        Some("req-files-503"),
    );
    let (broker, _rx) = responding_account_fixture(Arc::new(move |req| {
        if req.path.ends_with("/repository-context") {
            return Ok(context_ok());
        }
        if req.path.ends_with("/workbench") && req.method == reqwest::Method::GET {
            return Ok(json!({
                "workspace": {
                    "id": "ws-1",
                    "project_id": "project-a",
                    "generation": generation,
                    "state": "running",
                    "operation": null
                }
            }));
        }
        if req.path.ends_with("/workbench/files") {
            return Err(Error::Response(
                503,
                Some("workbench_preparing"),
                files_diag,
            ));
        }
        panic!("unexpected request {} {}", req.method, req.path);
    }));
    let binding = broker.signed_in_binding().unwrap();
    let failure = super::prepare(
        broker,
        binding,
        super::Target::ProjectRoot {
            project_id: "project-a".into(),
        },
        &Cancellation::default(),
        false,
        |_| {},
    )
    .err()
    .unwrap();
    assert_eq!(failure.code, "workspace-preparing");
    assert_eq!(failure.recovery, Recovery::Retry);
    assert_eq!(
        failure.diagnostic(),
        Some((
            Some("workbench_preparing".into()),
            Some("req-files-503".into())
        ))
    );
    let logged = crate::platform::diagnostics::recorded("[cloud-opening] request failed");
    let files_log = logged
        .iter()
        .find(|l| l["fields"]["request_id"] == "req-files-503")
        .expect("files stage log");
    assert_eq!(files_log["fields"]["stage"], "files");
    assert_eq!(files_log["fields"]["code"], "workbench_preparing");

    // 3. Stale `running` row whose `/files` answers `409 workbench_not_running`
    // reopens automatically once, accepts Postgres timestamp offsets in
    // `operation.deadline`, and reuses `entries` from `?wait_seconds=20`
    // without a redundant `/files` round-trip.
    let status_calls = Arc::new(AtomicUsize::new(0));
    let files_calls = Arc::new(AtomicUsize::new(0));
    let post_calls = Arc::new(AtomicUsize::new(0));
    let sc = status_calls.clone();
    let fc = files_calls.clone();
    let pc = post_calls.clone();
    let (broker, _rx) = responding_account_fixture(Arc::new(move |req| {
        if req.path.ends_with("/repository-context") {
            return Ok(context_ok());
        }
        if req.path.ends_with("/workbench") && req.method == reqwest::Method::GET {
            let wait = req
                .query
                .iter()
                .any(|(k, v)| k == "wait_seconds" && v == "20");
            if wait {
                return Ok(json!({
                    "workspace": {
                        "id": "ws-1",
                        "project_id": "project-a",
                        "generation": generation,
                        "state": "running",
                        "operation": {"pending": false, "deadline": null, "error": null, "retryable": false}
                    },
                    "entries": [
                        {"name": "README.md", "kind": "file", "size": 5}
                    ]
                }));
            }
            let n = sc.fetch_add(1, Ordering::SeqCst);
            let state = if n == 0 { "running" } else { "paused" };
            return Ok(json!({
                "workspace": {
                    "id": "ws-1",
                    "project_id": "project-a",
                    "generation": generation,
                    "state": state,
                    "operation": null
                }
            }));
        }
        if req.path.ends_with("/workbench") && req.method == reqwest::Method::POST {
            pc.fetch_add(1, Ordering::SeqCst);
            return Ok(json!({
                "id": "ws-1",
                "project_id": "project-a",
                "generation": generation,
                "state": "resuming",
                "operation": {
                    "pending": true,
                    "phase": "checking_files",
                    "deadline": "2099-01-01 00:00:00.123456+00",
                    "error": null,
                    "retryable": true
                }
            }));
        }
        if req.path.ends_with("/workbench/files") {
            fc.fetch_add(1, Ordering::SeqCst);
            return Err(Error::Service(409, ServiceCode::NotRunning));
        }
        panic!("unexpected request {} {}", req.method, req.path);
    }));
    let binding = broker.signed_in_binding().unwrap();
    let prepared = super::prepare(
        broker,
        binding,
        super::Target::ProjectRoot {
            project_id: "project-a".into(),
        },
        &Cancellation::default(),
        false,
        |_| {},
    )
    .expect("reopened workspace");
    let (_ws, root) = prepared.into_parts().unwrap();
    assert_eq!(root.len(), 1);
    assert_eq!(root[0].name, "README.md");
    assert_eq!(post_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        files_calls.load(Ordering::SeqCst),
        1,
        "handoff entries from wait_seconds=20 should be reused without a second /files call"
    );
}

#[test]
fn status_polling_operation_error_preserves_operation_id_in_diagnostic() {
    let row = super::model::Runtime {
        id: "ws-1".into(),
        project_id: "project-a".into(),
        generation: "gen-1".into(),
        state: "paused".into(),
        operation: Some(super::model::Operation {
            id: Some("op-poll-1494".into()),
            pending: false,
            error: Some("workbench_connection_unavailable".into()),
            deadline: None,
            retryable: true,
            phase: Some("failed".into()),
        }),
        sandbox: serde_json::Value::Null,
    };
    let failure = super::state(&row).expect_err("operation error must fail opening");
    assert_eq!(failure.code, "workspace-connection-unavailable");
    assert_eq!(
        failure.diagnostic(),
        Some((
            Some("workbench_connection_unavailable".to_owned()),
            Some("op-poll-1494".to_owned()),
        ))
    );
}
