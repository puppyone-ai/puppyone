//! Legacy session records resolve to the installed products' runtimes.
use crate::agent::storage::legacy_session_format::*;
use core::prelude::v1::test;
use serde_json::json;

#[test]
fn legacy_records_resolve_to_canonical_runtimes() {
    crate::install();
    assert_eq!(resolve_persisted_runtime_id(&json!({}), None), "codex");
    assert_eq!(
        resolve_persisted_runtime_id(&json!({"provider": "opencode"}), None),
        "puppyone-agent"
    );
    assert_eq!(
        resolve_persisted_runtime_id(&json!({"runtimeId": "BAD"}), Some("claude")),
        "claude"
    );
    assert_eq!(
        resolve_persisted_runtime_id(
            &json!({"runtimeId": "workbuddy"}),
            Some("workbuddy-china")
        ),
        "workbuddy-china"
    );
    assert_eq!(
        migrated_runtime_descriptor(&json!({}), "my-agent")["displayName"],
        "My Agent"
    );
    assert_eq!(
        migrated_runtime_descriptor(&json!({}), "puppyone-agent")["displayName"],
        "Built-in Agent"
    );
}

#[test]
fn restores_both_former_managed_labels_to_the_current_public_identity() {
    crate::install();
    for label in ["PuppyOne Agent", "Workspace Agent"] {
        let record = json!({"runtimeId": "puppyone-agent", "runtime": {
            "id": "puppyone-agent", "displayName": label, "kind": "managed-harness",
        }});
        assert_eq!(
            resolve_persisted_runtime_id(&record, None),
            "puppyone-agent"
        );
        assert_eq!(
            migrated_runtime_descriptor(&record, "puppyone-agent"),
            json!({
                "id": "puppyone-agent", "displayName": "Built-in Agent", "kind": "managed-harness",
            })
        );
    }
}

#[test]
fn restores_each_legacy_workbuddy_channel_from_its_native_history_scope() {
    crate::install();
    use crate::agent::runtimes::workbuddy::workbuddy_channels::{
        WORKBUDDY_CHINA_CHANNEL, WORKBUDDY_INTERNATIONAL_CHANNEL,
    };
    use crate::agent::runtimes::workbuddy::workbuddy_history_source::work_buddy_history_source;
    let home = crate::platform::paths::home_dir();
    for channel in [WORKBUDDY_CHINA_CHANNEL, WORKBUDDY_INTERNATIONAL_CHANNEL] {
        let scope = work_buddy_history_source(&channel, &|key| std::env::var(key).ok(), &home);
        let record = json!({"runtimeId": "workbuddy", "sourceScopeId": scope, "runtime": {
            "id": "workbuddy", "displayName": "WorkBuddy", "kind": "native-cli",
        }});
        assert_eq!(resolve_persisted_runtime_id(&record, None), channel.id);
        assert_eq!(
            migrated_runtime_descriptor(&record, channel.id),
            json!({
                "id": channel.id, "displayName": channel.display_name, "kind": "native-cli",
            })
        );
    }
}
