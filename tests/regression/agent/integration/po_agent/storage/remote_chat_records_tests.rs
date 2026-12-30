//! The records client against the Cloud's chat records API, in memory over
//! real HTTP ([`crate::agent::storage::fake_records_cloud`]).
use super::*;
use crate::agent::storage::fake_records_cloud::{SharedRecords, serve as serve_cloud};

const SIGNATURE: &str = "x-test-signature";

type Shared = SharedRecords;

/// Serves the records on a loopback port; returns the base URL.
async fn serve(records: Shared) -> String {
    format!("{}/api/v1/hosts/devices/dev-1/chat-records", serve_cloud(records).await)
}

fn store(base_url: String) -> RemoteChatRecords {
    RemoteChatRecords::new(RemoteRecordsEndpoint {
        base_url,
        sign: Arc::new(|method, path, _body| {
            vec![(SIGNATURE.to_string(), format!("{method} {path}"))]
        }),
        client: reqwest::Client::builder().no_proxy().build().unwrap(),
    })
}

fn session(id: &str, root: &str, provider: &str, updated_at: &str) -> ChatSessionRecord {
    ChatSessionRecord {
        id: id.into(),
        workspace_root: root.into(),
        provider_id: provider.into(),
        provider_session_id: Some(format!("native-{id}")),
        title: "New chat".into(),
        title_source: "placeholder".into(),
        model: None,
        selection: json!({"selectedEffort": "high"}),
        sandboxed: true,
        source_scope_id: Some("scope-1".into()),
        last_state: "idle".into(),
        last_sequence: 0,
        created_at: updated_at.into(),
        updated_at: updated_at.into(),
        archived_at: None,
        deleted_at: None,
    }
}

fn event(kind: &str, turn: &str, item: Option<&str>, at: &str) -> Value {
    let mut event = json!({"schemaVersion": 1, "type": kind, "turnId": turn, "emittedAt": at});
    if let Some(item) = item {
        event["itemId"] = json!(item);
    }
    event
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// A cloud computer's conversation lives in the Cloud's records with the
/// local store's rules: rows round-trip, events get the same columns, an
/// exact retry is a no-op while a gap or a changed event is refused,
/// `sandboxed` is never lowered, archived and deleted conversations leave
/// the lists, and every request is signed.
#[test]
fn the_cloud_keeps_a_cloud_computers_records_with_the_local_stores_rules() {
    runtime().block_on(async {
        let records: Shared = Arc::default();
        let store = store(serve(records.clone()).await);
        let first = session("s 1/α", "/workspace", "codex", "2026-12-10T01:00:00Z");
        store.create_session(first.clone()).await.unwrap();
        store
            .create_session(session("s2", "/workspace", "claude", "2026-12-10T02:00:00Z"))
            .await
            .unwrap();
        store
            .create_session(session("s3", "/elsewhere", "codex", "2026-12-10T03:00:00Z"))
            .await
            .unwrap();
        assert_eq!(
            store.get_session(first.id.clone(), None).await.unwrap(),
            Some(first.clone())
        );
        assert_eq!(
            store
                .get_session(first.id.clone(), Some("/elsewhere".into()))
                .await
                .unwrap(),
            None,
            "scoped to its workspace"
        );

        let batch = vec![
            event("turn.started", "t1", None, "2026-12-10T04:00:00Z"),
            event("item.completed", "t1", Some("i1"), "2026-12-10T04:00:01Z"),
        ];
        assert_eq!(
            store
                .append_events(first.id.clone(), 1, batch.clone(), None)
                .await
                .unwrap(),
            2
        );
        assert_eq!(
            store
                .append_events(first.id.clone(), 1, batch.clone(), None)
                .await
                .unwrap(),
            2,
            "an exact retry is a no-op"
        );
        assert!(
            store
                .append_events(first.id.clone(), 4, batch.clone(), None)
                .await
                .is_err(),
            "a gap is refused"
        );
        let changed = vec![event("turn.completed", "t1", None, "2026-12-10T04:00:00Z")];
        assert!(
            store
                .append_events(first.id.clone(), 2, changed, None)
                .await
                .is_err(),
            "a changed event is refused"
        );
        assert_eq!(
            store
                .append_events(
                    first.id.clone(),
                    3,
                    vec![event("turn.completed", "t1", None, "2026-12-10T05:00:00Z")],
                    Some(ChatSessionPatch {
                        last_state: Some("completed".into()),
                        sandboxed: Some(false),
                        ..ChatSessionPatch::default()
                    }),
                )
                .await
                .unwrap(),
            3
        );
        let loaded = store
            .load_session_with_events(first.id.clone(), None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(loaded.session.last_sequence, 3);
        assert_eq!(loaded.session.last_state, "completed");
        assert!(loaded.session.sandboxed, "sandboxed is never lowered");
        let columns: Vec<(i64, &str, Option<&str>, Option<&str>)> = loaded
            .events
            .iter()
            .map(|e| (e.sequence, e.kind.as_str(), e.turn_id.as_deref(), e.item_id.as_deref()))
            .collect();
        assert_eq!(
            columns,
            [
                (1, "turn.started", Some("t1"), None),
                (2, "item.completed", Some("t1"), Some("i1")),
                (3, "turn.completed", Some("t1"), None),
            ]
        );
        assert_eq!(loaded.events[1].envelope, batch[1]);

        store
            .update_session(
                "s2".into(),
                ChatSessionPatch {
                    title: Some("Fix the login".into()),
                    title_source: Some("user".into()),
                    model: Some(None),
                    ..ChatSessionPatch::default()
                },
            )
            .await
            .unwrap();
        assert!(
            store
                .update_session("missing".into(), ChatSessionPatch::default())
                .await
                .is_err()
        );
        assert_eq!(
            store
                .find_by_provider_session("claude".into(), "native-s2".into())
                .await
                .unwrap()
                .map(|s| s.title),
            Some("Fix the login".into())
        );

        let ids = |rows: Vec<ChatSessionRecord>| rows.into_iter().map(|s| s.id).collect::<Vec<_>>();
        let listed = store
            .list_sessions(ListChatSessionsQuery {
                workspace_root: Some("/workspace".into()),
                ..ListChatSessionsQuery::default()
            })
            .await
            .unwrap();
        assert_eq!(ids(listed), [first.id.clone(), "s2".to_string()], "newest first");
        store
            .archive_session("s2".into(), "2026-12-10T06:00:00Z".into())
            .await
            .unwrap();
        store
            .soft_delete_session("s3".into(), "2026-12-10T06:00:00Z".into())
            .await
            .unwrap();
        assert_eq!(
            ids(store.list_sessions(ListChatSessionsQuery::default()).await.unwrap()),
            std::slice::from_ref(&first.id)
        );
        assert_eq!(
            ids(store
                .list_sessions(ListChatSessionsQuery {
                    include_archived: true,
                    include_deleted: true,
                    provider_id: Some("codex".into()),
                    ..ListChatSessionsQuery::default()
                })
                .await
                .unwrap()),
            [first.id.clone(), "s3".to_string()]
        );
        assert_eq!(store.get_session("s3".into(), None).await.unwrap(), None);
        store.purge_session(first.id.clone()).await.unwrap();
        assert_eq!(store.get_session(first.id.clone(), None).await.unwrap(), None);
        assert!(store.health().is_ready());

        let requests = records.lock().unwrap().requests.clone();
        assert!(requests.len() > 15);
        for request in requests {
            assert_eq!(
                request.header(SIGNATURE),
                Some(format!("{} {}", request.method, request.target).as_str()),
                "every request is signed over its method and path"
            );
        }
    });
}

/// A Cloud that cannot be reached fails the call and marks the store
/// unavailable (chatting goes on, as with a broken `chats.sqlite`); the
/// next answer makes it ready again.
#[test]
fn an_unreachable_cloud_marks_the_records_unavailable_until_it_answers() {
    runtime().block_on(async {
        let closed = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let offline = store(format!("http://127.0.0.1:{closed}/api/v1/hosts/devices/d/chat-records"));
        assert!(
            offline
                .create_session(session("s1", "/w", "codex", "2026-12-10T01:00:00Z"))
                .await
                .is_err()
        );
        assert!(matches!(
            offline.health(),
            ChatRecordStoreHealth::Unavailable { .. }
        ));

        let online = store(serve(Arc::default()).await);
        online
            .create_session(session("s1", "/w", "codex", "2026-12-10T01:00:00Z"))
            .await
            .unwrap();
        assert!(online.health().is_ready());
    });
}

#[test]
fn journal_replays_a_lost_ack_before_later_events() {
    use crate::agent::application::tests::harness::{
        HarnessOptions, create_sender, create_service_harness, run,
    };
    use std::rc::Rc;
    run(async {
        let records: Shared = Arc::default();
        records.lock().unwrap().drop_next_append_ack = true;
        let remote = Rc::new(store(serve(records.clone()).await));
        let harness = create_service_harness(HarnessOptions {
            chat_records: Some(remote.clone()),
            ..Default::default()
        });
        let (owner, _) = create_sender(10);
        let created = harness.service.create_session(
            &owner, &json!({"runtimeId":"codex"}), "/workspace",
        ).await.unwrap();
        let id = created["session"]["id"].as_str().unwrap();
        harness.service.start_turn(
            &owner, &json!({"sessionId":id,"prompt":"one"}), None,
        ).await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while records.lock().unwrap().drop_next_append_ack {
                tokio::task::yield_now().await;
            }
        }).await.unwrap();
        harness.adapter(0).emit(json!({
            "type":"turn.completed","providerSessionId":"thread-1","turnId":"turn-1",
            "payload":{"status":"completed"}
        }));
        harness.service.close_all().await.unwrap();
        let cloud = records.lock().unwrap();
        let calls: Vec<_> = cloud.requests.iter()
            .filter(|r| r.target.ends_with("/events")).map(|r| &r.body).collect();
        assert!(calls.len() >= 3);
        assert_eq!(calls[0], calls[1]);
        let events = &cloud.sessions[id].1;
        assert_eq!(events.last().unwrap()["kind"], "turn.completed");
        for (i, row) in events.iter().enumerate() {
            assert_eq!(row["sequence"], i + 1);
        }
        assert!(remote.health().is_ready());
    });
}
