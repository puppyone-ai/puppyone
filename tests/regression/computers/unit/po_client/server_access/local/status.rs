use super::*;
use serde_json::json;

#[test]
fn server_status_distinguishes_explicit_support_from_legacy_sandbox_detection() {
    let status = |value| {
        serde_json::from_value::<LocalServerStatus>(value)
            .unwrap()
            .access()
    };
    assert!(!status(json!({})).execution.agent);
    assert!(!status(json!({"sandbox": "unknown"})).execution.terminal);
    assert!(status(json!({"sandbox": "seatbelt"})).execution.git);
    let files = status(json!({"sandbox": "seatbelt", "supported": {"read": true}}));
    assert!(files.read);
    assert!(!files.write);
    assert_eq!(files.execution, Execution::default());
}

#[test]
fn only_a_signed_in_personal_desktop_can_upgrade_its_registration() {
    let mut status: LocalServerStatus = serde_json::from_value(serde_json::json!({
        "personalOwner": true, "deployment":"https://example.test/api/v1",
        "active":{"accountId":"me", "deviceId":"desktop"},
        "supported":{"read":true,"write":true,"execution":{"agent":true}}
    }))
    .unwrap();
    let api = "https://example.test/api/v1";
    assert!(status.owner_matches(api, "me"));
    assert!(!status.owner_matches(api, "other"));
    assert!(!status.owner_matches("https://different.test", "me"));
    status.paused = true;
    assert!(!status.owner_matches(api, "me"));
    status.paused = false;
    status.personal_owner = false;
    assert!(!status.owner_matches(api, "me"));
    status.personal_owner = true;
    status.supported = None;
    status.sandbox = Some("seatbelt".into());
    assert!(!status.owner_matches(api, "me"));
}
