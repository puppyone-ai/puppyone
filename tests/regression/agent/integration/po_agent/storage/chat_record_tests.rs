//! Integration tests for local durable chat records (`chats.sqlite`):
//! - streaming delta coalescing & truncation bounds
//! - live vs reopened display parity across host restart (ADR-022)
//! - reading recorded conversations with CLI unavailable (no adapter start)
//! - lazy reconnect for follow-up turns without duplicating recorded history
//! - degraded/corrupt/newer-schema store never blocks chat and emits diagnostics
//! - legacy conversations continue on legacy path without entering `chats.sqlite`
use super::chat_record_migrations::{LATEST_SCHEMA_VERSION, OpenOutcome, open_and_migrate};
use super::chat_record_store::ChatRecordStore;
use crate::agent::application::agent_service::{AgentService, AgentServiceOptions};
use crate::agent::application::ports::{ChatRecordStoreHealth, ChatRecords, ListChatSessionsQuery};
use crate::agent::application::tests::harness::{
    CODEX_MANIFEST, FakePersistence, HarnessOptions, RecordingLogger, create_sender,
    create_service_harness, run, settle,
};
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::domain::agent_event_checkpoint::{
    MAX_ACTIVITY_TEXT, MAX_ASSISTANT_TEXT, TRUNCATION_MARKER,
};
use crate::agent::runtime::agent_runtime_registry::{
    AgentRuntimeRegistry, RuntimeDefinition, RuntimeDiscovery,
};
use crate::agent::runtime::tasks::CancelSignal;
use core::prelude::v1::test;
use futures_util::future::LocalBoxFuture;
use serde_json::{Value, json};
use std::rc::Rc;

/// Normalizes volatile sequence/stream numbers so live and reopened displays
/// can be compared for strict semantic parity (ADR-022).
fn semantic_display_summary(display: &Value) -> Value {
    let messages: Vec<Value> = display["messages"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|m| {
            json!({
                "role": m["role"],
                "turnId": m["turnId"],
                "itemId": m["itemId"],
                "text": m["text"],
                "streaming": m["streaming"],
                "truncated": m.get("truncated").cloned().unwrap_or(json!(false)),
            })
        })
        .collect();
    let activities: Vec<Value> = display["activities"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|a| {
            json!({
                "kind": a["kind"],
                "turnId": a["turnId"],
                "itemId": a["itemId"],
                "label": a["label"],
                "status": a["status"],
                "output": a["output"],
            })
        })
        .collect();
    let turns: Vec<Value> = display["turns"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|t| {
            json!({
                "id": t["id"],
                "status": t["status"],
            })
        })
        .collect();
    json!({
        "sessionState": display["sessionState"],
        "missingRanges": display["missingRanges"],
        "messages": messages,
        "activities": activities,
        "turns": turns,
        "presentationPhase": display["presentation"]["phase"],
        "presentationTerminalState": display["presentation"]["terminalState"],
    })
}

struct FailingDiscovery;

impl RuntimeDiscovery for FailingDiscovery {
    fn discover(
        &self,
        _refresh: bool,
        _signal: CancelSignal,
    ) -> LocalBoxFuture<'static, AgentResult<Value>> {
        Box::pin(async { Err(AgentError::new("CLI binary not installed on this device")) })
    }
}

#[test]
fn coalesces_streaming_deltas_to_one_row_per_item_and_bounds_oversized_payloads() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let store = ChatRecordStore::open(db_path.clone());
        let harness = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(store.clone())),
            ..Default::default()
        });
        let (owner, _) = create_sender(10);
        let created = harness
            .service
            .create_session(&owner, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_string();

        let adapter = harness.adapter(0);
        harness
            .service
            .start_turn(
                &owner,
                &json!({ "sessionId": session_id, "prompt": "Stream a response" }),
                None,
            )
            .await
            .unwrap();

        // Emit 10 reasoning deltas, 15 command output deltas, and 20 assistant deltas.
        for i in 0..10 {
            adapter.emit(json!({
                "type": "reasoning.summary.delta",
                "providerSessionId": "thread-1",
                "turnId": "turn-1",
                "itemId": "reason-1",
                "payload": { "delta": format!("step-{i} "), "summaryIndex": 0 },
            }));
        }
        adapter.emit(json!({
            "type": "tool.started",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "itemId": "command-1",
            "payload": { "kind": "command", "label": "echo test", "command": "echo test", "status": "running" },
        }));
        for i in 0..15 {
            adapter.emit(json!({
                "type": "command.output.delta",
                "providerSessionId": "thread-1",
                "turnId": "turn-1",
                "itemId": "command-1",
                "payload": { "delta": format!("line-{i}\n") },
            }));
        }
        adapter.emit(json!({
            "type": "tool.completed",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "itemId": "command-1",
            "payload": { "kind": "command", "label": "echo test", "command": "echo test", "status": "completed" },
        }));
        for i in 0..20 {
            adapter.emit(json!({
                "type": "assistant.delta",
                "providerSessionId": "thread-1",
                "turnId": "turn-1",
                "itemId": "msg-1",
                "payload": { "delta": format!("chunk-{i} ") },
            }));
        }
        adapter.emit(json!({
            "type": "turn.completed",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "payload": { "status": "completed" },
        }));

        // Close cleanly to ensure all pending records flush before inspecting SQLite.
        harness.service.close_all().await.unwrap();

        let reopened = ChatRecordStore::open(db_path.clone());
        let loaded = reopened
            .load_session_with_events(session_id.clone(), Some("/workspace".into()))
            .await
            .unwrap()
            .expect("session recorded in chats.sqlite");

        // Exactly 1 row per logical event/item (no per-chunk delta explosion):
        // 1: session.started
        // 2: turn.started
        // 3: reasoning.summary.delta (10 chunks coalesced -> 1 row)
        // 4: tool.started
        // 5: command.output.delta (15 chunks coalesced -> 1 row)
        // 6: tool.completed
        // 7: assistant.delta (20 chunks coalesced -> 1 row)
        // 8: turn.completed
        let kinds: Vec<&str> = loaded.events.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(
            kinds,
            vec![
                "session.started",
                "turn.started",
                "reasoning.summary.delta",
                "tool.started",
                "command.output.delta",
                "tool.completed",
                "assistant.delta",
                "turn.completed",
            ]
        );
        let seqs: Vec<i64> = loaded.events.iter().map(|e| e.sequence).collect();
        assert_eq!(seqs, vec![1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(loaded.session.last_sequence, 8);
        assert_eq!(
            loaded.events[6].envelope["payload"]["delta"]
                .as_str()
                .unwrap(),
            (0..20).map(|i| format!("chunk-{i} ")).collect::<String>()
        );

        // Verify oversized payload truncation (128 KiB body, 64 KiB activity).
        let huge_store = ChatRecordStore::open(dir.path().join("huge.sqlite"));
        let huge_harness = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(huge_store.clone())),
            ..Default::default()
        });
        let (owner2, _) = create_sender(11);
        let created2 = huge_harness
            .service
            .create_session(&owner2, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let sid2 = created2["session"]["id"].as_str().unwrap().to_string();
        let adapter2 = huge_harness.adapter(0);
        huge_harness
            .service
            .start_turn(
                &owner2,
                &json!({ "sessionId": sid2, "prompt": "Big output" }),
                None,
            )
            .await
            .unwrap();
        for _ in 0..10 {
            adapter2.emit(json!({
                "type": "command.output.delta",
                "providerSessionId": "thread-1",
                "turnId": "turn-1",
                "itemId": "big-cmd",
                "payload": { "delta": "x".repeat(8 * 1024) },
            }));
        }
        for _ in 0..10 {
            adapter2.emit(json!({
                "type": "assistant.delta",
                "providerSessionId": "thread-1",
                "turnId": "turn-1",
                "itemId": "big-stream",
                "payload": { "delta": "z".repeat(16 * 1024) },
            }));
        }
        adapter2.emit(json!({
            "type": "assistant.completed",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "itemId": "big-msg",
            "payload": { "text": "y".repeat(MAX_ASSISTANT_TEXT + 5_000) },
        }));
        adapter2.emit(json!({
            "type": "turn.completed",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "payload": { "status": "completed" },
        }));
        huge_harness.service.close_all().await.unwrap();

        let reopened_huge = ChatRecordStore::open(dir.path().join("huge.sqlite"));
        let loaded_huge = reopened_huge
            .load_session_with_events(sid2, Some("/workspace".into()))
            .await
            .unwrap()
            .unwrap();
        let cmd_rows: Vec<_> = loaded_huge
            .events
            .iter()
            .filter(|e| e.kind == "command.output.delta")
            .collect();
        assert_eq!(cmd_rows.len(), 1);
        let cmd_row = cmd_rows[0];
        assert_eq!(cmd_row.envelope["payload"]["truncated"], json!(true));
        let cmd_text = cmd_row.envelope["payload"]["delta"].as_str().unwrap();
        assert!(cmd_text.starts_with(TRUNCATION_MARKER));
        assert!(cmd_text.chars().count() <= MAX_ACTIVITY_TEXT);

        let stream_rows: Vec<_> = loaded_huge
            .events
            .iter()
            .filter(|e| e.kind == "assistant.delta")
            .collect();
        assert_eq!(stream_rows.len(), 1);
        assert_eq!(stream_rows[0].envelope["payload"]["truncated"], json!(true));
        let stream_text = stream_rows[0].envelope["payload"]["delta"]
            .as_str()
            .unwrap();
        assert!(stream_text.ends_with(TRUNCATION_MARKER));
        assert!(stream_text.chars().count() <= MAX_ASSISTANT_TEXT);

        let msg_row = loaded_huge
            .events
            .iter()
            .find(|e| e.kind == "assistant.completed")
            .unwrap();
        assert_eq!(msg_row.envelope["payload"]["truncated"], json!(true));
        let msg_text = msg_row.envelope["payload"]["text"].as_str().unwrap();
        assert!(msg_text.chars().count() <= MAX_ASSISTANT_TEXT);

        reopened.close().await.unwrap();
        reopened_huge.close().await.unwrap();
    });
}

#[test]
fn live_display_matches_reopened_display_from_sqlite_across_host_restart() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");

        // Host 1: run a rich conversation with reasoning, command output, file change, and answer.
        let store1 = ChatRecordStore::open(db_path.clone());
        let host1 = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(store1)),
            ..Default::default()
        });
        let (owner1, _) = create_sender(20);
        let created = host1
            .service
            .create_session(&owner1, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_string();
        let adapter1 = host1.adapter(0);

        host1
            .service
            .start_turn(
                &owner1,
                &json!({ "sessionId": session_id, "prompt": "Check Cargo.toml and summarize" }),
                None,
            )
            .await
            .unwrap();
        adapter1.emit(json!({
            "type": "reasoning.summary.delta",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "itemId": "reason-1",
            "payload": { "delta": "Reading ", "summaryIndex": 0 },
        }));
        adapter1.emit(json!({
            "type": "reasoning.summary.delta",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "itemId": "reason-1",
            "payload": { "delta": "Cargo.toml", "summaryIndex": 0, "completed": true },
        }));
        adapter1.emit(json!({
            "type": "tool.started",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "itemId": "command-1",
            "payload": { "kind": "command", "label": "head -n 5 Cargo.toml", "command": "head -n 5 Cargo.toml", "status": "running" },
        }));
        adapter1.emit(json!({
            "type": "command.output.delta",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "itemId": "command-1",
            "payload": { "delta": "[workspace]\n" },
        }));
        adapter1.emit(json!({
            "type": "command.output.delta",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "itemId": "command-1",
            "payload": { "delta": "members = [\"crates/*\"]\n" },
        }));
        adapter1.emit(json!({
            "type": "tool.completed",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "itemId": "command-1",
            "payload": { "kind": "command", "label": "head -n 5 Cargo.toml", "command": "head -n 5 Cargo.toml", "status": "completed" },
        }));
        adapter1.emit(json!({
            "type": "assistant.delta",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "itemId": "answer-1",
            "payload": { "delta": "It is a Cargo " },
        }));
        adapter1.emit(json!({
            "type": "assistant.delta",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "itemId": "answer-1",
            "payload": { "delta": "workspace." },
        }));
        adapter1.emit(json!({
            "type": "assistant.completed",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "itemId": "answer-1",
            "payload": { "text": "It is a Cargo workspace." },
        }));
        adapter1.emit(json!({
            "type": "turn.completed",
            "providerSessionId": "thread-1",
            "turnId": "turn-1",
            "payload": { "status": "completed" },
        }));

        // Capture live display snapshot before closing Host 1.
        let live_snapshot = host1
            .service
            .open_session(
                &owner1,
                &json!({ "sessionId": session_id, "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap();
        assert_eq!(live_snapshot["status"], "opened");
        let live_summary = semantic_display_summary(&live_snapshot["snapshot"]["display"]);

        host1.service.close_all().await.unwrap();

        // Host 2: brand new host reading only from chats.sqlite; zero CLI adapters may start.
        let store2 = ChatRecordStore::open(db_path);
        let host2 = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(store2.clone())),
            ..Default::default()
        });
        let (owner2, _) = create_sender(21);
        let reopened = host2
            .service
            .open_session(
                &owner2,
                &json!({ "sessionId": session_id, "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap();
        assert_eq!(reopened["status"], "opened");
        assert!(
            host2.adapters.borrow().is_empty(),
            "opening from chats.sqlite must not spawn any CLI adapter"
        );
        let reopened_summary = semantic_display_summary(&reopened["snapshot"]["display"]);
        assert_eq!(reopened_summary, live_summary);

        // Also cross-check direct domain reducer replay (ADR-022) from raw SQLite rows.
        let loaded = store2
            .load_session_with_events(session_id.clone(), Some("/workspace".into()))
            .await
            .unwrap()
            .unwrap();
        let raw_events: Vec<Value> = loaded
            .events
            .into_iter()
            .map(|row| {
                let mut env = row.envelope;
                if let Some(obj) = env.as_object_mut() {
                    obj.insert("sequence".into(), json!(row.sequence));
                }
                env
            })
            .collect();
        let direct_replay =
            crate::agent::domain::transcript::transcript_reducer::apply_agent_events(
                &crate::agent::domain::transcript::transcript_reducer::create_agent_projection(),
                &raw_events,
                Default::default(),
            );
        let direct_summary = semantic_display_summary(&direct_replay.to_value());
        for key in [
            "sessionState",
            "missingRanges",
            "messages",
            "activities",
            "turns",
        ] {
            assert_eq!(direct_summary[key], live_summary[key], "mismatch on {key}");
        }
        host2.service.close_all().await.unwrap();
    });
}

#[test]
fn opens_recorded_conversation_without_starting_cli_even_when_runtime_fails() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");

        // Record a completed conversation in Host 1.
        let store1 = ChatRecordStore::open(db_path.clone());
        let host1 = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(store1)),
            answer_turns: true,
            ..Default::default()
        });
        let (owner1, _) = create_sender(30);
        let created = host1
            .service
            .create_session(&owner1, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_string();
        host1
            .service
            .start_turn(
                &owner1,
                &json!({ "sessionId": session_id, "prompt": "Hello offline world" }),
                None,
            )
            .await
            .unwrap();
        host1.service.close_all().await.unwrap();

        // Host 2 has a completely broken CLI runtime whose discovery errors and
        // whose adapter factory panics if ever invoked.
        let broken_registry = AgentRuntimeRegistry::new(
            vec![RuntimeDefinition {
                manifest: serde_json::from_str(CODEX_MANIFEST).unwrap(),
                discovery: Rc::new(FailingDiscovery),
                create_adapter: Rc::new(|_| {
                    panic!("CLI adapter must never start when reading chats.sqlite")
                }),
                dispose: None,
            }],
            None,
            None,
        )
        .unwrap();
        let store2 = ChatRecordStore::open(db_path);
        let persistence = Rc::new(FakePersistence::default());
        let service2 = AgentService::new(AgentServiceOptions {
            runtime_registry: broken_registry,
            session_cache: Rc::new(persistence.clone()),
            conversation_catalog: Some(Rc::new(persistence)),
            chat_records: Some(Rc::new(store2)),
            logger: Some(Rc::new(RecordingLogger::default())),
            attachment_store: None,
            process_supervisor: None,
        });

        let (owner2, _) = create_sender(31);
        let opened = service2
            .open_session(
                &owner2,
                &json!({ "sessionId": session_id, "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap();
        assert_eq!(opened["status"], "opened");
        let messages = opened["snapshot"]["display"]["messages"]
            .as_array()
            .unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["text"], "Hello offline world");
        assert_eq!(messages[1]["text"], "Answer to Hello offline world");
        assert_eq!(
            opened["snapshot"]["control"]["connection"]["status"],
            "exited"
        );
        assert_eq!(
            opened["snapshot"]["control"]["connection"]["reason"],
            "provider-idle-exit"
        );
        assert_eq!(
            opened["snapshot"]["display"]["presentation"]["phase"],
            "ready"
        );
        service2.close_all().await.unwrap();
    });
}

#[test]
fn resumes_reopened_record_backed_session_on_follow_up_turn_without_duplicating_history() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");

        // Host 1: Turn 1.
        let store1 = ChatRecordStore::open(db_path.clone());
        let host1 = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(store1)),
            answer_turns: true,
            ..Default::default()
        });
        let (owner1, _) = create_sender(40);
        let created = host1
            .service
            .create_session(&owner1, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_string();
        host1
            .service
            .start_turn(
                &owner1,
                &json!({ "sessionId": session_id, "prompt": "First question" }),
                None,
            )
            .await
            .unwrap();
        host1.service.close_all().await.unwrap();

        // Host 2: open without CLI, then resume to send Turn 2.
        let store2 = ChatRecordStore::open(db_path.clone());
        let host2 = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(store2)),
            answer_turns: true,
            // Even if native history would return Turn 1 again, record-backed
            // resume must NOT re-hydrate from CLI and duplicate Turn 1.
            historical_events: vec![
                json!({ "type": "turn.started", "providerSessionId": "thread-1", "turnId": "native-dup-turn", "payload": { "prompt": "Duplicate native turn", "restored": true } }),
                json!({ "type": "assistant.completed", "providerSessionId": "thread-1", "turnId": "native-dup-turn", "itemId": "dup-ans", "payload": { "text": "Duplicate answer" } }),
                json!({ "type": "turn.completed", "providerSessionId": "thread-1", "turnId": "native-dup-turn", "payload": { "status": "completed", "restored": true } }),
            ],
            ..Default::default()
        });
        let (owner2, _) = create_sender(41);
        let opened = host2
            .service
            .open_session(
                &owner2,
                &json!({ "sessionId": session_id, "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap();
        assert_eq!(opened["status"], "opened");
        assert!(host2.adapters.borrow().is_empty());

        // User sends a follow-up -> controller reconnects via resume_session.
        let resumed = host2
            .service
            .resume_session(
                &owner2,
                &json!({ "sessionId": session_id, "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap();
        assert_eq!(resumed["control"]["connection"]["status"], "connected");
        assert_eq!(host2.adapters.borrow().len(), 1);
        assert_eq!(
            host2.adapter(0).history_reads.get(),
            0,
            "record-backed resume must not hydrate duplicate turns from native CLI"
        );

        host2
            .service
            .start_turn(
                &owner2,
                &json!({ "sessionId": session_id, "prompt": "Second question" }),
                None,
            )
            .await
            .unwrap();
        host2.service.close_all().await.unwrap();

        // Host 3: verify both turns are cleanly persisted without duplicates.
        let store3 = ChatRecordStore::open(db_path);
        let loaded = store3
            .load_session_with_events(session_id, Some("/workspace".into()))
            .await
            .unwrap()
            .unwrap();
        let prompts: Vec<&str> = loaded
            .events
            .iter()
            .filter(|e| e.kind == "turn.started")
            .filter_map(|e| e.envelope["payload"]["prompt"].as_str())
            .collect();
        assert_eq!(prompts, vec!["First question", "Second question"]);
        let seqs: Vec<i64> = loaded.events.iter().map(|e| e.sequence).collect();
        let expected_seqs: Vec<i64> = (1..=loaded.events.len() as i64).collect();
        assert_eq!(seqs, expected_seqs);
        store3.close().await.unwrap();
    });
}

#[test]
fn unavailable_or_newer_schema_store_does_not_block_chat_and_emits_diagnostic_warning() {
    run(async {
        // Case 1: corrupt SQLite file.
        let dir = tempfile::tempdir().unwrap();
        let corrupt_path = dir.path().join("corrupt.sqlite");
        std::fs::write(&corrupt_path, b"corrupted bytes").unwrap();
        let corrupt_store = ChatRecordStore::open(corrupt_path);
        assert!(matches!(
            corrupt_store.health(),
            ChatRecordStoreHealth::Unavailable { .. }
        ));

        let harness = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(corrupt_store)),
            answer_turns: true,
            ..Default::default()
        });
        let (owner, _) = create_sender(50);
        let created = harness
            .service
            .create_session(&owner, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_string();
        harness
            .service
            .start_turn(
                &owner,
                &json!({ "sessionId": session_id, "prompt": "Still works" }),
                None,
            )
            .await
            .unwrap();
        settle().await;
        let live = harness
            .service
            .open_session(
                &owner,
                &json!({ "sessionId": session_id, "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap();
        let messages = live["snapshot"]["display"]["messages"].as_array().unwrap();
        assert!(
            messages
                .iter()
                .any(|m| m["text"] == "Answer to Still works"),
            "chat must continue normally when DB is corrupt"
        );
        let activities = live["snapshot"]["display"]["activities"]
            .as_array()
            .unwrap();
        assert!(
            activities.iter().any(|a| {
                a["kind"] == "warning"
                    && a["itemId"] == "chat-records-unavailable"
                    && a["label"]
                        .as_str()
                        .is_some_and(|label| label.contains("Chat records are unavailable"))
            }),
            "existing UI warning channel must report chat records unavailable: {activities:?}"
        );
        assert!(
            harness
                .logger
                .warnings
                .borrow()
                .iter()
                .any(|(msg, _)| msg.contains("Chat records unavailable")),
            "diagnostic log must be emitted"
        );
        harness.service.close_all().await.unwrap();

        // Case 2: newer schema version (read-only).
        let newer_path = dir.path().join("newer.sqlite");
        {
            let OpenOutcome::ReadWrite { conn, .. } = open_and_migrate(&newer_path).unwrap() else {
                panic!("expected ReadWrite");
            };
            conn.pragma_update(None, "user_version", LATEST_SCHEMA_VERSION + 10)
                .unwrap();
        }
        let newer_store = ChatRecordStore::open(newer_path);
        assert!(matches!(
            newer_store.health(),
            ChatRecordStoreHealth::ReadOnlyNewerSchema { .. }
        ));
        let harness2 = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(newer_store)),
            answer_turns: true,
            ..Default::default()
        });
        let (owner2, _) = create_sender(51);
        let created2 = harness2
            .service
            .create_session(&owner2, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let sid2 = created2["session"]["id"].as_str().unwrap().to_string();
        harness2
            .service
            .start_turn(
                &owner2,
                &json!({ "sessionId": sid2, "prompt": "Chat on older app" }),
                None,
            )
            .await
            .unwrap();
        settle().await;
        let live2 = harness2
            .service
            .open_session(
                &owner2,
                &json!({ "sessionId": sid2, "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap();
        assert!(
            live2["snapshot"]["display"]["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["text"] == "Answer to Chat on older app")
        );
        assert!(
            live2["snapshot"]["display"]["activities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| {
                    a["kind"] == "warning"
                        && a["itemId"] == "chat-records-unavailable"
                        && a["label"]
                            .as_str()
                            .is_some_and(|label| label.contains("Chat records are unavailable"))
                })
        );
        harness2.service.close_all().await.unwrap();
    });
}

#[test]
fn legacy_conversation_not_in_sqlite_resumes_via_native_history_without_writing_new_store() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let store = ChatRecordStore::open(db_path.clone());
        let harness = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(store.clone())),
            answer_turns: true,
            native_sessions: vec![json!({
                "providerSessionId": "legacy-thread-1",
                "title": "Old chat",
                "createdAt": "2026-09-01T00:00:00.000Z",
                "updatedAt": "2026-09-01T00:00:01.000Z",
            })],
            historical_events: vec![
                json!({ "type": "turn.started", "providerSessionId": "legacy-thread-1", "turnId": "old-turn-1", "payload": { "prompt": "Old question", "restored": true } }),
                json!({ "type": "assistant.completed", "providerSessionId": "legacy-thread-1", "turnId": "old-turn-1", "itemId": "old-ans-1", "payload": { "text": "Old answer" } }),
                json!({ "type": "turn.completed", "providerSessionId": "legacy-thread-1", "turnId": "old-turn-1", "payload": { "status": "completed", "restored": true } }),
            ],
            ..Default::default()
        });
        let (owner, _) = create_sender(60);
        let listed = harness
            .service
            .list_sessions(
                &owner,
                &json!({ "runtimeId": "codex", "discoverNative": true }),
                "/workspace",
            )
            .await
            .unwrap();
        let legacy_id = listed["sessions"][0]["id"].as_str().unwrap().to_string();

        // Opening the legacy conversation uses the existing CLI hydration path.
        let opened = harness
            .service
            .open_session(
                &owner,
                &json!({ "sessionId": legacy_id, "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap();
        assert_eq!(opened["status"], "opened");
        assert!(
            opened["snapshot"]["display"]["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["text"] == "Old answer")
        );

        // Continuing the legacy conversation runs normally without writing to chats.sqlite.
        harness
            .service
            .start_turn(
                &owner,
                &json!({ "sessionId": legacy_id, "prompt": "Follow up on old chat" }),
                None,
            )
            .await
            .unwrap();
        harness.service.close_all().await.unwrap();

        let reopened = ChatRecordStore::open(db_path);
        let recorded = reopened
            .list_sessions(ListChatSessionsQuery::default())
            .await
            .unwrap();
        assert!(
            recorded.is_empty(),
            "continuing a legacy conversation must not write rows into chats.sqlite"
        );
        reopened.close().await.unwrap();
    });
}

/// Starts a conversation for another computer (remote guest 999) on a host
/// backed by `db_path`, answers one prompt, and shuts the host down.
async fn record_remote_started_conversation(db_path: &std::path::Path, root: &str) -> String {
    let host = create_service_harness(HarnessOptions {
        chat_records: Some(Rc::new(ChatRecordStore::open(db_path.to_path_buf()))),
        answer_turns: true,
        ..Default::default()
    });
    let (remote_proxy, _) = create_sender(999);
    host.service
        .register_remote_guest(999, vec![root.to_owned()]);
    let created = host
        .service
        .create_session(&remote_proxy, &json!({ "runtimeId": "codex" }), root)
        .await
        .unwrap();
    let session_id = created["session"]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        host.last_adapter().options.sandbox_folder_root,
        Some(std::path::PathBuf::from(root)),
        "started sandboxed for the other computer"
    );
    host.service
        .start_turn(
            &remote_proxy,
            &json!({ "sessionId": session_id, "prompt": "Tidy the shared notes" }),
            None,
        )
        .await
        .unwrap();
    host.service.close_all().await.unwrap();
    session_id
}

/// The sandbox is sticky across restarts on both ways back in: resuming by id,
/// and opening the recorded conversation then sending a follow-up.
#[test]
fn a_conversation_started_for_another_computer_reopens_sandboxed_after_restart() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let root = "/workspace/shared";
        let session_id = record_remote_started_conversation(&db_path, root).await;

        let store = ChatRecordStore::open(db_path.clone());
        let row = store
            .get_session(session_id.clone(), None)
            .await
            .unwrap()
            .expect("recorded");
        assert!(row.sandboxed, "the row carries the sticky sandbox flag");
        store.close().await.unwrap();

        // Restart 1: this computer's own window resumes by id.
        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path.clone()))),
            ..Default::default()
        });
        let (local_ui, _) = create_sender(900);
        let resumed = host
            .service
            .resume_session(&local_ui, &json!({ "sessionId": session_id }), root)
            .await
            .unwrap();
        assert_eq!(resumed["session"]["id"], session_id.as_str());
        assert_eq!(
            host.last_adapter().options.sandbox_folder_root,
            Some(std::path::PathBuf::from(root)),
            "resumed by the local window, still sandboxed"
        );
        host.service.close_all().await.unwrap();

        // Restart 2: the local window opens the record (no CLI), then follows up.
        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path))),
            answer_turns: true,
            ..Default::default()
        });
        let opened = host
            .service
            .open_session(
                &local_ui,
                &json!({ "sessionId": session_id, "runtimeId": "codex" }),
                root,
            )
            .await
            .unwrap();
        assert_eq!(opened["status"], "opened");
        assert!(host.adapters.borrow().is_empty());
        host.service
            .resume_session(
                &local_ui,
                &json!({ "sessionId": session_id, "runtimeId": "codex" }),
                root,
            )
            .await
            .unwrap();
        assert_eq!(
            host.last_adapter().options.sandbox_folder_root,
            Some(std::path::PathBuf::from(root)),
            "opened then followed up by the local window, still sandboxed"
        );
        host.service.close_all().await.unwrap();
    });
}

/// A recorded conversation whose native history lives in another source scope
/// (another `CODEX_HOME`, another WorkBuddy region) is refused before resume.
#[test]
fn a_recorded_conversation_from_another_history_source_is_refused_before_resume() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let store = ChatRecordStore::open(db_path.clone());
        store
            .create_session(crate::agent::application::ports::ChatSessionRecord {
                id: "recorded-1".into(),
                workspace_root: "/workspace".into(),
                provider_id: "codex".into(),
                provider_session_id: Some("thread-1".into()),
                title: "Old profile chat".into(),
                title_source: "auto".into(),
                model: None,
                selection: json!({}),
                sandboxed: false,
                source_scope_id: Some("profile-a".into()),
                last_state: "completed".into(),
                last_sequence: 0,
                created_at: "2026-12-08T00:00:00.000Z".into(),
                updated_at: "2026-12-08T00:00:00.000Z".into(),
                archived_at: None,
                deleted_at: None,
            })
            .await
            .unwrap();
        store.close().await.unwrap();

        // The harness's native history reports the "default" scope.
        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path))),
            ..Default::default()
        });
        let (owner, _) = create_sender(50);
        let error = host
            .service
            .resume_session(
                &owner,
                &json!({ "sessionId": "recorded-1", "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap_err();
        assert!(
            error.message.contains("history source changed"),
            "unexpected error: {}",
            error.message
        );
        host.service.close_all().await.unwrap();
    });
}

/// The `sessions` row follows the live title and its source, and reopening
/// restores both.
#[test]
fn the_recorded_title_follows_the_live_title_and_survives_a_restart() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path.clone()))),
            answer_turns: true,
            ..Default::default()
        });
        let (owner, _) = create_sender(60);
        let created = host
            .service
            .create_session(&owner, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_owned();
        host.service
            .start_turn(
                &owner,
                &json!({ "sessionId": session_id, "prompt": "Fix the login redirect bug" }),
                None,
            )
            .await
            .unwrap();
        host.adapter(0).emit(json!({
            "type": "session.updated",
            "providerSessionId": "thread-1",
            "payload": { "title": "Login redirect fix" },
        }));
        settle().await;
        let live_title = host
            .service
            .open_session(
                &owner,
                &json!({ "sessionId": session_id, "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap()["snapshot"]["session"]["title"]
            .clone();
        assert_eq!(live_title, "Login redirect fix");
        host.service.close_all().await.unwrap();

        let store = ChatRecordStore::open(db_path.clone());
        let row = store
            .get_session(session_id.clone(), None)
            .await
            .unwrap()
            .expect("recorded");
        assert_eq!(row.title, "Login redirect fix");
        assert_eq!(row.title_source, "auto");
        store.close().await.unwrap();

        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path))),
            ..Default::default()
        });
        let reopened = host
            .service
            .open_session(
                &owner,
                &json!({ "sessionId": session_id, "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap();
        assert_eq!(
            reopened["snapshot"]["session"]["title"],
            "Login redirect fix"
        );
        host.service.close_all().await.unwrap();
    });
}

#[test]
fn chat_title_custom_survives_late_provider_events_replayed_rows_and_stale_flushes() {
    use crate::agent::application::ports::ChatSessionPatch;
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let store = Rc::new(ChatRecordStore::open(dir.path().join("chats.sqlite")));
        let host = create_service_harness(HarnessOptions {
            chat_records: Some(store.clone()),
            answer_turns: true,
            ..Default::default()
        });
        let (owner, _) = create_sender(61);
        let created = host
            .service
            .create_session(&owner, &json!({"runtimeId":"codex"}), "/workspace")
            .await
            .unwrap();
        let id = created["session"]["id"].as_str().unwrap().to_owned();
        host.service
            .start_turn(
                &owner,
                &json!({"sessionId":id, "prompt":"Original prompt"}),
                None,
            )
            .await
            .unwrap();
        settle().await;
        let rename = json!({"sessionId":id, "title":"My chat"});
        assert!(
            host.service
                .rename_session(&owner, &rename, "/another")
                .await
                .is_err()
        );
        host.service
            .rename_session(&owner, &rename, "/workspace")
            .await
            .unwrap();
        let mut stale = store.get_session(id.clone(), None).await.unwrap().unwrap();
        assert_eq!(stale.title, "My chat");
        stale.title = "Queued summary".into();
        stale.title_source = "auto".into();
        store.create_session(stale).await.unwrap();
        store
            .update_session(
                id.clone(),
                ChatSessionPatch {
                    title: Some("Stale".into()),
                    title_source: Some("provisional".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        host.adapter(0).emit(json!({"type":"session.updated", "providerSessionId":"thread-1", "payload":{"title":"Late title"}}));
        settle().await;
        let snapshot = host
            .service
            .open_session(
                &owner,
                &json!({"sessionId":id,"runtimeId":"codex"}),
                "/workspace",
            )
            .await
            .unwrap();
        assert_eq!(snapshot["snapshot"]["session"]["title"], "My chat");
        let record = store.get_session(id, None).await.unwrap().unwrap();
        assert_eq!(
            (record.title.as_str(), record.title_source.as_str()),
            ("My chat", "custom")
        );
        host.service.close_all().await.unwrap();
    });
}

/// A tab that never gets a prompt leaves nothing in `chats.sqlite`.
#[test]
fn a_tab_that_never_gets_a_prompt_writes_no_row() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path.clone()))),
            answer_turns: true,
            ..Default::default()
        });
        let (owner, _) = create_sender(70);
        host.service
            .create_session(&owner, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let used = host
            .service
            .create_session(&owner, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let used_id = used["session"]["id"].as_str().unwrap().to_owned();
        host.service
            .start_turn(
                &owner,
                &json!({ "sessionId": used_id, "prompt": "Only this one is a conversation" }),
                None,
            )
            .await
            .unwrap();
        host.service.close_all().await.unwrap();

        let store = ChatRecordStore::open(db_path);
        let rows = store
            .list_sessions(ListChatSessionsQuery::default())
            .await
            .unwrap();
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec![used_id.as_str()]);
        let loaded = store
            .load_session_with_events(used_id.clone(), None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            loaded.events.first().map(|e| e.kind.as_str()),
            Some("session.started"),
            "events buffered before the first prompt are kept"
        );
        let seqs: Vec<i64> = loaded.events.iter().map(|e| e.sequence).collect();
        assert_eq!(seqs, (1..=loaded.events.len() as i64).collect::<Vec<_>>());
        store.close().await.unwrap();
    });
}

/// Records one answered Codex conversation in `db_path` and returns its id and
/// native id. The host is shut down before returning.
async fn record_conversation(
    db_path: &std::path::Path,
    prompt: &str,
) -> (String, String, Rc<FakePersistence>) {
    let host = create_service_harness(HarnessOptions {
        chat_records: Some(Rc::new(ChatRecordStore::open(db_path.to_path_buf()))),
        answer_turns: true,
        ..Default::default()
    });
    let (owner, _) = create_sender(80);
    let created = host
        .service
        .create_session(&owner, &json!({ "runtimeId": "codex" }), "/workspace")
        .await
        .unwrap();
    let session_id = created["session"]["id"].as_str().unwrap().to_owned();
    let native_id = created["session"]["providerSessionId"]
        .as_str()
        .unwrap()
        .to_owned();
    host.service
        .start_turn(
            &owner,
            &json!({ "sessionId": session_id, "prompt": prompt }),
            None,
        )
        .await
        .unwrap();
    host.service.close_all().await.unwrap();
    (session_id, native_id, host.persistence.clone())
}

/// ADR-026: a new conversation has exactly one record, in `chats.sqlite`; the
/// metadata catalog (`conversations.json`) never hears of it, yet history
/// lists it.
#[test]
fn a_new_conversation_is_recorded_only_in_chats_sqlite_and_history_lists_it() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let (session_id, _, catalog) = record_conversation(&db_path, "Plan the release").await;
        assert!(
            catalog.saves.borrow().is_empty(),
            "no catalog save for a recorded conversation"
        );
        assert!(catalog.persisted.borrow().is_empty());

        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path))),
            ..Default::default()
        });
        let (viewer, _) = create_sender(81);
        let listed = host
            .service
            .list_sessions(&viewer, &json!({}), "/workspace")
            .await
            .unwrap();
        let sessions = listed["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0]["id"], session_id.as_str());
        assert_eq!(sessions[0]["origin"], "puppyone");
        assert_eq!(sessions[0]["runtimeId"], "codex");
        assert!(host.adapters.borrow().is_empty(), "listing starts no CLI");
        host.service.close_all().await.unwrap();
    });
}

/// History shows one entry per conversation: an archived catalog entry for a
/// recorded conversation's native thread is hidden, other archived entries
/// stay listed.
#[test]
fn history_shows_one_entry_per_conversation_and_keeps_archived_ones() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let (session_id, native_id, _) = record_conversation(&db_path, "Plan the release").await;

        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path))),
            ..Default::default()
        });
        let legacy = |id: &str, native: &str, title: &str| {
            json!({
                "sessionId": id, "workspaceRoot": "/workspace", "runtimeId": "codex",
                "providerSessionId": native, "title": title, "availability": "available",
                "createdAt": "2026-12-01T00:00:00.000Z", "updatedAt": "2026-12-01T00:00:00.000Z",
            })
        };
        host.persistence.persisted.borrow_mut().extend([
            (
                "legacy-same-thread".to_owned(),
                legacy("legacy-same-thread", &native_id, "Stale copy"),
            ),
            (
                "legacy-other".to_owned(),
                legacy("legacy-other", "native-old", "Old chat"),
            ),
        ]);
        let (viewer, _) = create_sender(82);
        let listed = host
            .service
            .list_sessions(&viewer, &json!({}), "/workspace")
            .await
            .unwrap();
        let ids: Vec<&str> = listed["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec![session_id.as_str(), "legacy-other"]);
        host.service.close_all().await.unwrap();
    });
}

/// Native discovery neither re-lists nor writes into the catalog a
/// conversation that is already recorded, including one the user deleted.
#[test]
fn native_discovery_skips_recorded_and_deleted_conversations() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let (kept_id, kept_native, _) = record_conversation(&db_path, "Keep me").await;
        let gone_id = "recorded-gone".to_owned();
        let gone_native = "native-gone".to_owned();
        let seed = ChatRecordStore::open(db_path.clone());
        seed.create_session(crate::agent::application::ports::ChatSessionRecord {
            id: gone_id.clone(),
            workspace_root: "/workspace".into(),
            provider_id: "codex".into(),
            provider_session_id: Some(gone_native.clone()),
            title: "Delete me".into(),
            title_source: "provisional".into(),
            model: None,
            selection: json!({}),
            sandboxed: false,
            source_scope_id: Some("default".into()),
            last_state: "completed".into(),
            last_sequence: 0,
            created_at: "2026-12-08T00:00:00.000Z".into(),
            updated_at: "2026-12-08T00:00:00.000Z".into(),
            archived_at: None,
            deleted_at: None,
        })
        .await
        .unwrap();
        seed.close().await.unwrap();

        let native = |id: &str| {
            json!({
                "providerSessionId": id, "title": "Native copy",
                "createdAt": "2026-12-01T00:00:00.000Z", "updatedAt": "2026-12-01T00:00:01.000Z",
            })
        };
        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path))),
            native_sessions: vec![
                native(&kept_native),
                native(&gone_native),
                native("native-outside"),
            ],
            ..Default::default()
        });
        let (viewer, _) = create_sender(83);
        host.service
            .delete_session(&viewer, &json!({ "sessionId": gone_id }), "/workspace")
            .await
            .unwrap();
        let discovered = host
            .service
            .list_sessions(
                &viewer,
                &json!({ "runtimeId": "codex", "discoverNative": true, "limit": 25 }),
                "/workspace",
            )
            .await
            .unwrap();
        let natives: Vec<&str> = discovered["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|s| s["providerSessionId"].as_str())
            .collect();
        assert_eq!(natives, vec!["native-outside"]);
        let upserted: Vec<String> = host
            .persistence
            .upserts
            .borrow()
            .iter()
            .filter_map(|e| e["providerSessionId"].as_str().map(str::to_owned))
            .collect();
        assert_eq!(upserted, vec!["native-outside".to_owned()]);

        let listed = host
            .service
            .list_sessions(&viewer, &json!({}), "/workspace")
            .await
            .unwrap();
        let ids: Vec<&str> = listed["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert!(ids.contains(&kept_id.as_str()));
        assert!(!ids.contains(&gone_id.as_str()), "deleted stays deleted");
        host.service.close_all().await.unwrap();
    });
}

#[test]
fn chat_computer_is_separate_from_history_and_removed_on_delete() {
    use super::chat_record_store::ComputerEdit;
    use crate::agent::contract::session_port::ChatComputer;
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("chats.sqlite");
        let (id, _, _) = record_conversation(&db_path, "Hello").await;
        let store = ChatRecordStore::open(db_path);
        let saved = ChatComputer {
            account: "a".repeat(64),
            device: "target".into(),
            registration: "r1".into(),
            alias: "Desk".into(),
            reads: vec![("project".into(), 4)],
            commands: vec![],
        };
        let edit = |session: &str, action| {
            store.chat_computer("chat:/workspace".into(), session.into(), action)
        };
        use crate::agent::contract::session_port::ChatComputerUpdate;
        let replace = |expected, next| ComputerEdit::Replace(ChatComputerUpdate { expected, next });
        assert!(
            edit(&id, replace(vec![], vec![saved.clone()]))
                .await
                .is_err()
        );
        let mut a = saved;
        a.commands.push(("project".into(), 4));
        let b = ChatComputer {
            alias: "Other".into(),
            device: "other".into(),
            ..a.clone()
        };
        let both = vec![a.clone(), b.clone()];
        edit(&id, replace(vec![], vec![a.clone()])).await.unwrap();
        // Singletons still decode from the legacy object format.
        assert_eq!(
            edit(&id, ComputerEdit::Read).await.unwrap(),
            vec![a.clone()]
        );
        edit(&id, replace(vec![a.clone()], both.clone()))
            .await
            .unwrap();
        assert!(edit(&id, replace(vec![a], vec![])).await.is_err());
        assert_eq!(edit(&id, ComputerEdit::Read).await.unwrap(), both);
        assert_eq!(
            edit(&id, replace(both, vec![b.clone()])).await.unwrap(),
            vec![b]
        );
        assert!(edit("fork", ComputerEdit::Read).await.unwrap().is_empty());
        store
            .soft_delete_session(id.clone(), "2026-12-23T10:00:00Z".into())
            .await
            .unwrap();
        assert!(edit(&id, ComputerEdit::Read).await.unwrap().is_empty());
    });
}

/// Archive and delete reach a recorded conversation that is not open, and a
/// failure to write the record is reported instead of swallowed.
#[test]
fn archive_and_delete_reach_a_recorded_conversation_after_restart() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let (archived_id, _, _) = record_conversation(&db_path, "Archive me").await;
        let (deleted_id, _, _) = record_conversation(&db_path, "Delete me").await;

        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path.clone()))),
            ..Default::default()
        });
        let (viewer, _) = create_sender(84);
        host.service
            .archive_session(&viewer, &json!({ "sessionId": archived_id }), "/workspace")
            .await
            .unwrap();
        host.service
            .delete_session(&viewer, &json!({ "sessionId": deleted_id }), "/workspace")
            .await
            .unwrap();
        let visible = host
            .service
            .list_sessions(&viewer, &json!({}), "/workspace")
            .await
            .unwrap();
        assert!(visible["sessions"].as_array().unwrap().is_empty());
        let with_archived = host
            .service
            .list_sessions(&viewer, &json!({ "includeArchived": true }), "/workspace")
            .await
            .unwrap();
        let ids: Vec<&str> = with_archived["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec![archived_id.as_str()]);
        host.service.close_all().await.unwrap();
    });
}

/// "Continue the latest conversation" (resume without an id) picks a recorded
/// conversation when it is newer than the catalog's latest.
#[test]
fn resuming_without_an_id_continues_the_newest_recorded_conversation() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let (session_id, _, _) = record_conversation(&db_path, "Latest work").await;

        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path))),
            ..Default::default()
        });
        host.persistence.persisted.borrow_mut().push((
            "legacy-older".to_owned(),
            json!({
                "sessionId": "legacy-older", "workspaceRoot": "/workspace", "runtimeId": "codex",
                "providerSessionId": "native-old", "title": "Older chat", "availability": "available",
                "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "2026-01-01T00:00:00.000Z",
            }),
        ));
        let (owner, _) = create_sender(85);
        let resumed = host
            .service
            .resume_session(&owner, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        assert_eq!(resumed["session"]["id"], session_id.as_str());
        host.service.close_all().await.unwrap();
    });
}

/// When `chats.sqlite` cannot be opened, a new conversation stays on the
/// catalog path: chat works and its metadata is still saved somewhere.
#[test]
fn an_unavailable_store_leaves_new_conversations_on_the_catalog_path() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let corrupt = dir.path().join("chats.sqlite");
        std::fs::write(&corrupt, b"definitely not a sqlite database").unwrap();
        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(corrupt))),
            answer_turns: true,
            ..Default::default()
        });
        let (owner, _) = create_sender(86);
        let created = host
            .service
            .create_session(&owner, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_owned();
        host.service
            .start_turn(
                &owner,
                &json!({ "sessionId": session_id, "prompt": "Still works" }),
                None,
            )
            .await
            .unwrap();
        host.service.close_all().await.unwrap();
        assert!(
            host.persistence
                .saves
                .borrow()
                .iter()
                .any(|(record, _)| record["sessionId"] == session_id.as_str()),
            "the catalog keeps the conversation's metadata"
        );
    });
}

/// A native CLI that does not emit its own `turn.started` (the start
/// transaction emits it) still gets its conversation named by the prompt, so
/// history never lists it under the "Codex session" placeholder.
#[test]
fn the_recorded_title_is_the_prompt_even_when_the_cli_never_announces_the_turn() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let host = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path.clone()))),
            default_provider_title: Some("Codex session".into()),
            ..Default::default()
        });
        let (owner, _) = create_sender(87);
        let created = host
            .service
            .create_session(&owner, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_owned();
        // Accept the turn without announcing it.
        host.adapter(0).always("startTurn", |_| {
            Box::pin(async { Ok(json!({ "turnId": "turn-quiet" })) })
        });
        host.service
            .start_turn(
                &owner,
                &json!({ "sessionId": session_id, "prompt": "Fix the **login** redirect bug" }),
                None,
            )
            .await
            .unwrap();
        host.service.close_all().await.unwrap();

        let store = ChatRecordStore::open(db_path);
        let row = store
            .get_session(session_id, None)
            .await
            .unwrap()
            .expect("recorded");
        assert_eq!(row.title, "Fix the login redirect bug");
        assert_eq!(row.title_source, "provisional");
        store.close().await.unwrap();
    });
}

/// The app closed (or crashed) in the middle of a turn, so the record ends
/// inside it. Reopening records that turn as interrupted, still without
/// starting the CLI, and the conversation continues on the next prompt.
#[test]
fn a_conversation_cut_off_mid_turn_reopens_interrupted_and_continues() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let host1 = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path.clone()))),
            answer_turns: true,
            ..Default::default()
        });
        let (owner1, _) = create_sender(90);
        let created = host1
            .service
            .create_session(&owner1, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_owned();
        host1
            .service
            .start_turn(
                &owner1,
                &json!({ "sessionId": session_id, "prompt": "An endless question" }),
                None,
            )
            .await
            .unwrap();
        host1.service.close_all().await.unwrap();

        let host2 = create_service_harness(HarnessOptions {
            chat_records: Some(Rc::new(ChatRecordStore::open(db_path.clone()))),
            answer_turns: true,
            ..Default::default()
        });
        let (owner2, _) = create_sender(91);
        let opened = host2
            .service
            .open_session(
                &owner2,
                &json!({ "sessionId": session_id, "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap();
        let execution = &opened["snapshot"]["control"]["execution"];
        assert_eq!(execution["certainty"], "confirmed", "{execution}");
        assert!(execution["uncertainTurnId"].is_null(), "{execution}");
        assert!(execution["activeTurnId"].is_null(), "{execution}");
        assert!(host2.adapters.borrow().is_empty(), "opening starts no CLI");

        let resumed = host2
            .service
            .resume_session(
                &owner2,
                &json!({ "sessionId": session_id, "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap();
        assert_eq!(resumed["control"]["connection"]["status"], "connected");
        host2
            .service
            .start_turn(
                &owner2,
                &json!({ "sessionId": session_id, "prompt": "Next question" }),
                None,
            )
            .await
            .unwrap();
        host2.service.close_all().await.unwrap();

        let store = ChatRecordStore::open(db_path);
        let loaded = store
            .load_session_with_events(session_id, Some("/workspace".into()))
            .await
            .unwrap()
            .unwrap();
        let kinds: Vec<&str> = loaded.events.iter().map(|e| e.kind.as_str()).collect();
        let cut = kinds.iter().position(|k| *k == "turn.interrupted");
        let next = loaded.events.iter().position(|e| {
            e.kind == "turn.started" && e.envelope["payload"]["prompt"] == "Next question"
        });
        assert!(
            cut.is_some() && next.is_some() && cut < next,
            "the cut-off turn is closed before the next one starts: {kinds:?}"
        );
        assert!(
            kinds[next.unwrap()..].contains(&"assistant.completed"),
            "the next question is answered: {kinds:?}"
        );
        // It worked until its last recorded event, not until the reopening.
        let worked = &loaded.events[cut.unwrap()].envelope["payload"]["durationMs"];
        assert!(worked.as_i64().is_some_and(|ms| ms < 60_000), "{worked}");
        let seqs: Vec<i64> = loaded.events.iter().map(|e| e.sequence).collect();
        assert_eq!(seqs, (1..=loaded.events.len() as i64).collect::<Vec<_>>());
        store.close().await.unwrap();
    });
}

#[test]
fn directory_edits_change_membership_without_archiving_the_record_or_starting_a_cli() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("agent-runtime/chats.sqlite");
        let (session_id, _, _) = record_conversation(&db_path, "Keep this chat").await;
        let store = Rc::new(ChatRecordStore::open(db_path));
        let host = create_service_harness(HarnessOptions {
            chat_records: Some(store.clone()),
            ..Default::default()
        });
        let (viewer, _) = create_sender(98);
        for listed in [true, false, false, true] {
            store
                .sync_directory(vec![(("/workspace".into(), session_id.clone()), listed)], 0)
                .await
                .unwrap();
            let page = host
                .service
                .list_sessions(&viewer, &json!({}), "/workspace")
                .await
                .unwrap();
            let page: po_contracts::agent::contract::dto::SessionsPage =
                serde_json::from_value(page).unwrap();
            assert_eq!(page.sessions.len(), 1);
            assert_eq!(page.sessions[0].history_only, !listed);
            assert_eq!(page.sessions[0].id, session_id);
            assert!(page.sessions[0].archived_at.is_none());
        }
        assert!(host.adapters.borrow().is_empty());
        host.service.close_all().await.unwrap();
    });
}
