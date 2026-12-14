use super::*;
use core::prelude::v1::test;
use serde_json::json;

/// `rejects contradictory or invalid native coverage reasons`
/// (electron.agent-history-display-status.test.mjs).
#[test]
fn rejects_contradictory_or_invalid_native_coverage_reasons() {
    let result = json!({"providerSessionId": "native", "events": []});
    let with = |extra: Value| {
        let mut value = result.clone();
        for (key, entry) in extra.as_object().unwrap() {
            value[key] = entry.clone();
        }
        agent_history_read_result(&value)
    };
    assert!(
        with(json!({"coverage": "complete", "reason": "read-limit"}))
            .unwrap_err()
            .message
            .contains("Complete history")
    );
    assert!(
        with(json!({"coverage": "partial", "reason": "anything"}))
            .unwrap_err()
            .message
            .contains("coverage reason")
    );
    assert_eq!(
        with(json!({"coverage": "unknown"})).unwrap()["reason"],
        "unverified"
    );
}
