use super::*;
use core::prelude::v1::test;

/// `emits only the structured allowlist and truncates commit
/// identifiers`: a record that knows a secret's reference, a
/// credential-bearing remote and the checkout's path writes none of
/// them.
#[test]
fn only_the_allowlist_is_written_and_the_commit_is_cut() {
    let request = super::super::Request {
        root: "/Users/private/repository".into(),
        api_base_url: "https://api.puppyone.test".into(),
        user_id: "user-1".into(),
        organization_id: "org-1".into(),
        project_name: "Notes".into(),
        source_branch: "main".into(),
        operation_id: None,
        action: super::super::Action::Initialize,
    };
    let mut record = super::super::initial_record(
        &request,
        "/Users/private/repository/.git",
        "0123456789abcdef0123456789abcdef01234567",
    );
    record.project_id = Some("project-3".into());
    record.attempt_count = 2;
    record.attempt.attempt_id = "attempt-2".into();
    record.secret_ref = Some("pwg_must_not_log".into());
    record.canonical_remote_url =
        Some("https://token:secret@example.test/git/project-3.git".into());
    record.attempt.started_at = "2026-07-17T23:59:58.500Z".into();
    let now = DateTime::parse_from_rfc3339("2026-07-18T00:00:00.000Z")
        .unwrap()
        .with_timezone(&Utc);
    let fields = Fields::of(&record, now).error(Code::PushFailed.as_str());
    let written = line("push_attempt_failed", &fields, now);
    assert_eq!(
        written,
        serde_json::json!({
            "event": "push_attempt_failed",
            "occurred_at": "2026-07-18T00:00:00.000Z",
            "operation_id": record.operation_id,
            "attempt_id": "attempt-2",
            "project_id": "project-3",
            "commit_oid": "0123456789ab",
            "error_code": "PUSH_FAILED",
            "attempt_count": 2,
            "duration_ms": 1500,
        })
    );
    record_line(&record, fields);
}

/// The line goes to the app's own log as `info`, carrying nothing else.
fn record_line(entry: &Record, fields: Fields) {
    record("push_attempt_failed", fields);
    let written: Vec<Value> = crate::platform::diagnostics::recorded(LOG_EVENT)
        .into_iter()
        .filter(|l| l["fields"]["operation_id"] == entry.operation_id.as_str())
        .collect();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0]["level"], "info");
    assert_eq!(written[0]["fields"]["commit_oid"], "0123456789ab");
    let text = written[0].to_string();
    for secret in ["pwg_", "token:secret", "/Users/private", "example.test"] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
}

/// `errorEventName`.
#[test]
fn a_failure_is_named_by_its_code() {
    assert_eq!(failure_event(Code::PushUncertain), "push_attempt_uncertain");
    for code in [
        Code::PushFailed,
        Code::PushLimitExceeded,
        Code::RemoteRefConflict,
    ] {
        assert_eq!(failure_event(code), "push_attempt_failed");
    }
    assert_eq!(failure_event(Code::CredentialFailed), "cloud_init_failed");
}
