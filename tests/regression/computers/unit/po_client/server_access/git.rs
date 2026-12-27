use super::*;
use serde_json::json;

#[test]
fn the_changes_panel_consumes_typed_status_and_rejects_ambiguous_responses() {
    let status: GitStatus = serde_json::from_value(json!({
        "isRepo": true,"branch":"next","stagedEntries":[{"path":"a"}],
        "unstagedEntries":[{"path":"b"}],"untrackedEntries":[{"path":"c"}]
    }))
    .unwrap();
    assert_eq!(status.staged().collect::<Vec<_>>(), ["a"]);
    assert_eq!(status.changed().collect::<Vec<_>>(), ["b", "c"]);
    assert!(serde_json::from_value::<GitStatus>(json!({"error":"unavailable"})).is_err());
    let empty: GitStatus = serde_json::from_value(json!({"isRepo":false})).unwrap();
    assert!(!empty.is_repo);
}

#[test]
fn changes_bind_named_operations_and_cannot_be_retried_as_reads() {
    for (change, op) in [
        (Change::Unstage("src/file".into()), "unstage"),
        (Change::Stage("src/file".into()), "stage"),
        (Change::StageAll, "stage_all"),
        (Change::UnstageAll, "unstage_all"),
        (Change::Commit(" update ".into()), "commit"),
    ] {
        let request = change.request().unwrap();
        assert_eq!(request.op, op);
        assert!(Request::Git(request).mutating());
    }
    assert!(Change::Stage("../secret".into()).request().is_err());
    assert!(Change::Unstage("/absolute".into()).request().is_err());
    assert!(Change::Commit("  ".into()).request().is_err());
    assert!(Change::Commit("🐶".repeat(5001)).request().is_err());
}
