use super::*;
use crate::agent::contract::display_state::create_empty_agent_display;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn displays_are_validated_structurally() {
    let mut display = create_empty_agent_display().to_value();
    assert!(assert_agent_display(&display).is_ok());
    display["parts"] = json!([{"id": "p", "kind": "assistant", "text": "x", "sequence": 1}]);
    display["rows"] = json!([{"id": "r", "partId": "missing", "kind": "assistant", "sequence": 1, "estimatedHeight": 10}]);
    assert!(
        assert_agent_display(&display)
            .unwrap_err()
            .0
            .contains("retained part")
    );
    display["rows"][0]["partId"] = json!("p");
    assert!(assert_agent_display(&display).is_ok());
    display["history"] = json!({"coverage": "complete", "reason": "read-limit"});
    assert!(assert_agent_display(&display).is_err());
    display["history"] = json!({"coverage": "partial", "reason": "read-limit"});
    display["turns"] =
        json!([{"id": "t", "status": "completed", "partIds": [], "completionQuality": "degraded"}]);
    assert!(
        assert_agent_display(&display)
            .unwrap_err()
            .0
            .contains("turn.recovery")
    );
}

#[test]
fn patches_cannot_touch_identities() {
    let patch = json!({"schemaVersion": 1, "values": {}, "collections": {
        "parts": {"remove": [], "upsert": [], "update": [{"id": "p", "changes": {"id": "q"}, "append": {}, "unset": []}]}
    }});
    assert!(
        assert_agent_display_patch(&patch)
            .unwrap_err()
            .0
            .contains("identity")
    );
    let patch = json!({"schemaVersion": 1, "values": {"bogus": 1}, "collections": {}});
    assert!(assert_agent_display_patch(&patch).is_err());
}
