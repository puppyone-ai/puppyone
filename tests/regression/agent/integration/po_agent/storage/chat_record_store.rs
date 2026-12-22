use super::*;
use crate::agent::application::tests_support::run_local;
use core::prelude::v1::test;
use serde_json::json;

fn sample_session(id: &str) -> ChatSessionRecord {
    ChatSessionRecord {
        id: id.into(),
        workspace_root: "/workspace".into(),
        provider_id: "codex".into(),
        provider_session_id: Some("thread-1".into()),
        title: "Sample chat".into(),
        title_source: "provisional".into(),
        model: Some("gpt-5".into()),
        selection: json!({}),
        sandboxed: false,
        source_scope_id: Some("default".into()),
        last_state: "idle".into(),
        last_sequence: 0,
        created_at: "2026-12-08T00:00:00.000Z".into(),
        updated_at: "2026-12-08T00:00:00.000Z".into(),
        archived_at: None,
        deleted_at: None,
    }
}

fn sample_event(seq: i64, kind: &str, turn_id: Option<&str>, payload: Value) -> Value {
    json!({
        "schemaVersion": 1,
        "sequence": seq,
        "sessionId": "session-1",
        "runtimeId": "codex",
        "provider": "codex",
        "providerSessionId": "thread-1",
        "turnId": turn_id,
        "itemId": null,
        "emittedAt": format!("2026-12-08T00:00:{seq:02}.000Z"),
        "type": kind,
        "payload": payload,
    })
}

#[test]
fn enforces_contiguous_append_and_idempotent_batch_retry() {
    run_local(async {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatRecordStore::open(dir.path().join("chats.sqlite"));
        assert_eq!(store.health(), ChatRecordStoreHealth::Ready);
        store
            .create_session(sample_session("session-1"))
            .await
            .unwrap();

        let batch = vec![
            sample_event(1, "turn.started", Some("t1"), json!({ "prompt": "hi" })),
            sample_event(
                2,
                "assistant.completed",
                Some("t1"),
                json!({ "text": "hello" }),
            ),
        ];
        let last = store
            .append_events("session-1".into(), 1, batch.clone(), None)
            .await
            .unwrap();
        assert_eq!(last, 2);

        // Re-submitting the exact same batch at sequence 1 is a no-op.
        let retried = store
            .append_events("session-1".into(), 1, batch, None)
            .await
            .unwrap();
        assert_eq!(retried, 2);

        // Skipping a sequence is refused.
        let gap_err = store
            .append_events(
                "session-1".into(),
                4,
                vec![sample_event(4, "turn.completed", Some("t1"), json!({}))],
                None,
            )
            .await
            .unwrap_err();
        assert!(gap_err.message.contains("Non-contiguous"), "{gap_err}");

        // Mutating an already-written sequence is refused.
        let conflict_err = store
            .append_events(
                "session-1".into(),
                2,
                vec![sample_event(
                    2,
                    "assistant.completed",
                    Some("t1"),
                    json!({ "text": "tampered" }),
                )],
                None,
            )
            .await
            .unwrap_err();
        assert!(
            conflict_err.message.contains("append-only"),
            "{conflict_err}"
        );

        let loaded = store
            .load_session_with_events("session-1".into(), Some("/workspace".into()))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(loaded.session.last_sequence, 2);
        assert_eq!(loaded.events.len(), 2);
        assert_eq!(loaded.events[0].sequence, 1);
        assert_eq!(loaded.events[1].sequence, 2);

        store.close().await.unwrap();
    });
}

/// Every store in a process shares one worker thread: each keeps its
/// own database, and closing or dropping one leaves the others working.
#[test]
fn stores_share_one_worker_and_each_keeps_its_own_database() {
    run_local(async {
        let dir = tempfile::tempdir().unwrap();
        let a = ChatRecordStore::open(dir.path().join("a/chats.sqlite"));
        let b = ChatRecordStore::open(dir.path().join("b/chats.sqlite"));
        let c = ChatRecordStore::open(dir.path().join("c/chats.sqlite"));
        a.create_session(sample_session("in-a")).await.unwrap();
        b.create_session(sample_session("in-b")).await.unwrap();
        c.create_session(sample_session("in-c")).await.unwrap();
        assert!(a.get_session("in-b".into(), None).await.unwrap().is_none());

        a.close().await.unwrap();
        assert!(a.get_session("in-a".into(), None).await.is_err());
        drop(c);
        assert!(b.get_session("in-b".into(), None).await.unwrap().is_some());

        // A dropped store's file opens again with its rows.
        let c = ChatRecordStore::open(dir.path().join("c/chats.sqlite"));
        assert!(c.get_session("in-c".into(), None).await.unwrap().is_some());
    });
}

#[test]
fn routing_metadata_round_trips_and_the_sandbox_flag_is_never_lowered() {
    run_local(async {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatRecordStore::open(dir.path().join("chats.sqlite"));
        let mut row = sample_session("session-1");
        row.sandboxed = true;
        row.title_source = "custom".into();
        row.source_scope_id = Some("codex-home-a".into());
        row.selection = json!({ "selectedEffort": "high", "modelBindingRevision": "b1" });
        store.create_session(row.clone()).await.unwrap();

        // Neither an upsert nor a patch can lower the sticky flag.
        let mut lowered = row.clone();
        lowered.sandboxed = false;
        store.create_session(lowered).await.unwrap();
        store
            .update_session(
                "session-1".into(),
                ChatSessionPatch {
                    sandboxed: Some(false),
                    selection: Some(json!({ "selectedEffort": "low" })),
                    title_source: Some("auto".into()),
                    source_scope_id: Some(Some("codex-home-b".into())),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let read = store
            .get_session("session-1".into(), None)
            .await
            .unwrap()
            .unwrap();
        assert!(read.sandboxed, "the sandbox flag is sticky");
        assert_eq!(
            read.title_source, "custom",
            "a partial patch cannot downgrade a manual name"
        );
        assert_eq!(read.source_scope_id.as_deref(), Some("codex-home-b"));
        assert_eq!(read.selection, json!({ "selectedEffort": "low" }));

        // A patch raises it.
        store
            .create_session(sample_session("session-2"))
            .await
            .unwrap();
        store
            .update_session(
                "session-2".into(),
                ChatSessionPatch {
                    sandboxed: Some(true),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let raised = store
            .get_session("session-2".into(), None)
            .await
            .unwrap()
            .unwrap();
        assert!(raised.sandboxed);
        store.close().await.unwrap();
    });
}

#[test]
fn corrupt_database_file_degrades_gracefully_without_panicking() {
    run_local(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chats.sqlite");
        std::fs::write(&path, b"not a valid sqlite database file at all").unwrap();

        let store = ChatRecordStore::open(path);
        assert!(matches!(
            store.health(),
            ChatRecordStoreHealth::Unavailable { .. }
        ));
        assert!(
            store
                .load_session_with_events("any".into(), None)
                .await
                .unwrap()
                .is_none()
        );
        let write_err = store
            .create_session(sample_session("session-1"))
            .await
            .unwrap_err();
        assert_eq!(write_err.code.as_deref(), Some("CHAT_RECORDS_UNAVAILABLE"));
        store.close().await.unwrap();
    });
}
