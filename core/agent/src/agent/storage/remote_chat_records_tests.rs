//! The Cloud's chat records API in memory, over real HTTP: the contract the
//! Cloud's `/hosts/devices/<device>/chat-records` implements.
use super::*;
use std::collections::BTreeMap;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SIGNATURE: &str = "x-test-signature";

#[derive(Default)]
struct Records {
    sessions: BTreeMap<String, (Value, Vec<Value>)>,
    signatures: Vec<(String, Option<String>)>,
}

type Shared = Arc<Mutex<Records>>;

fn answer(status: u16, body: Value) -> (u16, Value) {
    (status, body)
}

fn query_of(target: &str) -> (String, BTreeMap<String, String>) {
    let url = reqwest::Url::parse(&format!("http://x{target}")).unwrap();
    let query = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let segments: Vec<String> = url
        .path_segments()
        .unwrap()
        .map(|s| {
            url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes())
                .next()
                .unwrap()
                .1
                .into_owned()
        })
        .collect();
    (segments.join("\n"), query)
}

fn visible(row: &Value) -> bool {
    row["deleted_at"].is_null()
}

fn apply_patch(row: &mut Value, patch: &Value) {
    for (key, value) in patch.as_object().into_iter().flatten() {
        if key == "sandboxed" {
            // Raised, never lowered.
            if value == &json!(true) {
                row["sandboxed"] = json!(true);
            }
            continue;
        }
        row[key] = value.clone();
    }
}

/// One request against the records, as the Cloud answers it.
fn handle(records: &Shared, method: &str, target: &str, body: &[u8]) -> (u16, Value) {
    let (path, query) = query_of(target);
    let parts: Vec<&str> = path.split('\n').collect();
    let base = parts.iter().position(|p| *p == "chat-records").unwrap() + 1;
    let route: Vec<&str> = parts[base..].to_vec();
    let body: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let mut records = records.lock().unwrap();
    let rooted = |row: &Value| {
        query
            .get("workspace_root")
            .is_none_or(|root| row["workspace_root"] == json!(root))
    };
    match (method, route.as_slice()) {
        ("PUT", ["sessions", id]) => {
            records
                .sessions
                .entry(id.to_string())
                .or_insert_with(|| (body.clone(), vec![]));
            answer(200, records.sessions[*id].0.clone())
        }
        ("PATCH", ["sessions", id]) => match records.sessions.get_mut(*id) {
            Some((row, _)) => {
                apply_patch(row, &body);
                answer(200, row.clone())
            }
            None => answer(404, json!({"detail": "Unknown chat session"})),
        },
        ("POST", ["sessions", id, "events"]) => {
            let Some((row, events)) = records.sessions.get_mut(*id) else {
                return answer(404, json!({"detail": "Unknown chat session"}));
            };
            let start = body["start_sequence"].as_i64().unwrap();
            let last = row["last_sequence"].as_i64().unwrap();
            let incoming = body["events"].as_array().cloned().unwrap_or_default();
            if start < 1 || (!incoming.is_empty() && start > last + 1) {
                return answer(409, json!({"detail": format!("expected {}, got {start}", last + 1)}));
            }
            let mut new_last = last;
            for (offset, event) in incoming.iter().enumerate() {
                let sequence = start + offset as i64;
                let mut stored = event.clone();
                stored["sequence"] = json!(sequence);
                if sequence <= last {
                    if events[(sequence - 1) as usize] != stored {
                        return answer(409, json!({"detail": format!("sequence {sequence} differs")}));
                    }
                    continue;
                }
                row["updated_at"] = event["emitted_at"].clone();
                events.push(stored);
                new_last = sequence;
            }
            row["last_sequence"] = json!(new_last);
            if let Some(patch) = body.get("session_patch").filter(|p| p.is_object()) {
                apply_patch(row, patch);
            }
            answer(200, json!({"last_sequence": new_last}))
        }
        ("GET", ["sessions", id]) => match records.sessions.get(*id) {
            Some((row, _)) if visible(row) && rooted(row) => answer(200, row.clone()),
            _ => answer(404, json!({"detail": "not found"})),
        },
        ("GET", ["sessions", id, "events"]) => match records.sessions.get(*id) {
            Some((row, events)) if visible(row) && rooted(row) => {
                answer(200, json!({"session": row, "events": events}))
            }
            _ => answer(404, json!({"detail": "not found"})),
        },
        ("GET", ["sessions"]) => {
            let flag = |name: &str| query.get(name).is_some_and(|v| v == "true");
            let mut rows: Vec<Value> = records
                .sessions
                .values()
                .map(|(row, _)| row.clone())
                .filter(|row| flag("include_deleted") || visible(row))
                .filter(|row| flag("include_archived") || row["archived_at"].is_null())
                .filter(|row| rooted(row))
                .filter(|row| {
                    query
                        .get("provider_id")
                        .is_none_or(|p| row["provider_id"] == json!(p))
                })
                .collect();
            rows.sort_by(|a, b| b["updated_at"].as_str().cmp(&a["updated_at"].as_str()));
            let offset: usize = query.get("offset").map_or(0, |v| v.parse().unwrap());
            let limit: usize = query.get("limit").map_or(usize::MAX, |v| v.parse().unwrap());
            let rows: Vec<Value> = rows.into_iter().skip(offset).take(limit).collect();
            answer(200, json!({"sessions": rows}))
        }
        ("GET", ["provider-sessions", provider, native]) => records
            .sessions
            .values()
            .map(|(row, _)| row)
            .find(|row| {
                visible(row)
                    && row["provider_id"] == json!(provider)
                    && row["provider_session_id"] == json!(native)
            })
            .map_or(answer(404, json!({"detail": "not found"})), |row| {
                answer(200, row.clone())
            }),
        ("POST", ["sessions", id, "archive"]) | ("POST", ["sessions", id, "delete"]) => {
            let column = if route[2] == "archive" { "archived_at" } else { "deleted_at" };
            match records.sessions.get_mut(*id) {
                Some((row, _)) => {
                    row[column] = body[column].clone();
                    answer(200, json!({}))
                }
                None => answer(404, json!({"detail": "not found"})),
            }
        }
        ("DELETE", ["sessions", id]) => {
            records.sessions.remove(*id);
            answer(204, Value::Null)
        }
        _ => answer(400, json!({"detail": format!("no route {method} {path}")})),
    }
}

/// Serves the records on a loopback port; returns the base URL.
async fn serve(records: Shared) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let records = records.clone();
            tokio::spawn(async move {
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    let read = stream.read(&mut chunk).await.unwrap_or(0);
                    if read == 0 {
                        return;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                    if let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                        break end + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
                let mut lines = head.split("\r\n");
                let mut request_line = lines.next().unwrap().split(' ');
                let method = request_line.next().unwrap().to_string();
                let target = request_line.next().unwrap().to_string();
                let mut length = 0usize;
                let mut signature = None;
                for line in lines {
                    if let Some((name, value)) = line.split_once(':') {
                        let name = name.trim().to_ascii_lowercase();
                        if name == "content-length" {
                            length = value.trim().parse().unwrap();
                        }
                        if name == SIGNATURE {
                            signature = Some(value.trim().to_string());
                        }
                    }
                }
                while buffer.len() < header_end + length {
                    let read = stream.read(&mut chunk).await.unwrap_or(0);
                    if read == 0 {
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                }
                let body = &buffer[header_end..header_end + length];
                records
                    .lock()
                    .unwrap()
                    .signatures
                    .push((format!("{method} {target}"), signature));
                let (status, answer) = handle(&records, &method, &target, body);
                let text = if answer.is_null() { String::new() } else { answer.to_string() };
                let response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    format!("http://127.0.0.1:{port}/api/v1/hosts/devices/dev-1/chat-records")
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
            [first.id.clone()]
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

        let signatures = records.lock().unwrap().signatures.clone();
        assert!(signatures.len() > 15);
        for (request, signature) in signatures {
            let (method, target) = request.split_once(' ').unwrap();
            assert_eq!(
                signature.as_deref(),
                Some(format!("{method} {target}").as_str()),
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
