use super::*;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn edit_arguments_become_display_evidence() {
    let evidence = legacy_file_change_evidence(&json!({
        "input": {"file_path": "a.md", "old_string": "one", "new_string": "two"},
    }))
    .unwrap();
    assert_eq!(evidence[0]["path"], "a.md");
    assert_eq!(
        evidence[0]["blocks"],
        json!([{"removed": "one", "added": "two"}])
    );
    assert_eq!(evidence[0]["basis"], "request");
    assert!(legacy_file_change_evidence(&json!({"changes": []})).is_none());
    assert!(legacy_file_change_evidence(&json!({"input": {"file_path": "a.md"}})).is_none());
}

#[test]
fn enriches_older_multi_file_diffs_without_changing_their_counts_or_clearing_semantics() {
    let payload = json!({"tool": "edit", "changes": [
        {"path": "file", "diff": "@@\n-old\n+new", "additions": 5, "deletions": 4, "truncated": true},
        {"path": "file", "diff": "@@\n-other\n+next"},
    ]});
    let result = legacy_file_change_evidence(&payload).unwrap();
    assert_eq!(result[0]["additions"], 5);
    assert_eq!(result[0]["deletions"], 4);
    assert_eq!(result[0]["truncated"], true);
    assert_eq!(
        result[0]["blocks"],
        json!([{"removed": "old", "added": "new"}])
    );
    assert_eq!(
        result[1]["blocks"],
        json!([{"removed": "other", "added": "next"}])
    );
    assert!(result[1].get("additions").is_none());
    assert!(payload["changes"][0].get("blocks").is_none());
    let mut cleared = payload.clone();
    cleared["changes"] = json!([]);
    assert!(legacy_file_change_evidence(&cleared).is_none());
}

#[test]
fn diff_only_changes_gain_blocks() {
    let evidence = legacy_file_change_evidence(&json!({
        "changes": [{"path": "a.md", "diff": "@@\n-a\n+b"}, {"path": "b.md", "blocks": []}],
    }))
    .unwrap();
    assert_eq!(
        evidence[0]["blocks"],
        json!([{"removed": "a", "added": "b"}])
    );
    assert_eq!(evidence[1], json!({"path": "b.md", "blocks": []}));
}
