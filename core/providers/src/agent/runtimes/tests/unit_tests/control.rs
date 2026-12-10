#![allow(dead_code, unused_imports)]
//! The service half of
//! `tests/integration/agent/controls/electron.agent-session-control.test.mjs`
//! and the request-isolation case of `electron.agent-display-contract.test.mjs`.
use crate::agent::application::tests::harness::{HarnessOptions, create_sender, create_service_harness, run, settle};
use crate::agent::application::ports::SessionCache;
use crate::agent::application::session::agent_session_feed::MAX_PENDING_FRAMES;
use crate::agent::contract::schema::assert_agent_session_control;
use crate::agent::domain::agent_error::AgentError;
use crate::agent::runtimes::codex::codex_events::normalize_codex_notification;
use crate::agent::runtimes::codex::codex_history_projection::normalize_historical_thread;
use core::prelude::v1::test;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::task::spawn_local as spawn;

fn native_event(event_type: &str, turn_id: &str, payload: Value) -> Value {
    json!({ "type": event_type, "turnId": turn_id, "providerSessionId": "thread-1", "payload": payload })
}

fn frames(sink: &std::cell::RefCell<Vec<Value>>) -> Vec<Value> {
    sink.borrow().clone()
}

#[test]
fn bounds_reconnect_diagnostics_before_control_state_enters_the_feed() {
    crate::install();
    run(async {
        let harness = create_service_harness(HarnessOptions::default());
        let (owner, _) = create_sender(508);
        let created = harness
            .service
            .create_session(&owner, &json!({"runtimeId": "codex"}), "/workspace")
            .await
            .unwrap();
        let id = created["session"]["id"].clone();
        harness
            .service
            .start_turn(
                &owner,
                &json!({"sessionId": id, "prompt": "Run"}),
                Some("/workspace"),
            )
            .await
            .unwrap();
        let receipt = harness
            .service
            .attach_session(&owner, &json!({"sessionId": id}), "/workspace")
            .unwrap();
        let cursor = &receipt["snapshot"]["cursor"];
        harness
            .service
            .acknowledge_session(&owner, &json!({"sessionId": id, "subscriptionId": receipt["subscriptionId"], "streamId": cursor["streamId"], "revision": cursor["revision"]}), "/workspace")
            .unwrap();
        let notifications = normalize_codex_notification(&json!({
            "method": "error", "params": {
                "threadId": "thread-1", "willRetry": true,
                "error": {"message": "x".repeat(1_001)},
            },
        }));
        assert_eq!(notifications.len(), 1);
        harness.adapter(0).emit(notifications[0].clone());
        let control = harness
            .service
            .replay(
                &owner,
                &json!({"sessionId": id, "afterSequence": 0}),
                Some("/workspace"),
            )
            .unwrap()["control"]
            .clone();
        assert!(assert_agent_session_control(&control, "Agent session control").is_ok());
        assert_eq!(
            control["recoveries"][0]["message"].as_str().unwrap().len(),
            1_000
        );
        assert_eq!(control["connection"]["status"], "connected");
    });
}

#[test]
fn keeps_metadata_only_native_running_history_explicitly_unconfirmed() {
    crate::install();
    run(async {
        let historical_events = normalize_historical_thread(&json!({
            "id": "thread-1",
            "turns": [{"id": "A", "status": "inProgress", "items": []}],
        }));
        let harness = create_service_harness(HarnessOptions {
            historical_events,
            ..Default::default()
        });
        harness
            .persistence
            .save(
                json!({
                    "sessionId": "saved-running", "workspaceRoot": "/workspace",
                    "runtimeId": "codex", "providerSessionId": "thread-1",
                    "selectedModel": "gpt-5", "terminalState": "running", "lastSequence": 10,
                    "createdAt": "2026-01-01T00:00:00.000Z",
                }),
                true,
            )
            .await
            .unwrap();
        let (owner, _) = create_sender(507);
        let restored = harness
            .service
            .resume_session(
                &owner,
                &json!({"sessionId": "saved-running", "runtimeId": "codex"}),
                "/workspace",
            )
            .await
            .unwrap();
        assert_eq!(restored["session"]["id"], "saved-running");
        assert_eq!(
            restored["control"]["execution"]["status"],
            "outcome-unknown"
        );
        assert_eq!(restored["control"]["execution"]["certainty"], "unknown");
        assert!(restored["control"]["execution"]["activeTurnId"].is_null());
        assert_eq!(harness.last_adapter().history_reads.get(), 1);
        harness.service.close_all().await.unwrap();
    });
}
