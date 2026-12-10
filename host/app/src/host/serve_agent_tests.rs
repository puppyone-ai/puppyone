//! The Built-in Agent in a cloud computer's Host: no one is signed in, the
//! model is the one the computer was given, and the conversation is kept in
//! the Cloud's records under the computer's own device.
use super::*;
use crate::agent::contract::protocol::{
    AgentRequest, AgentResponse, CommandPreconditions, CreateSession, RuntimeQuery, StartTurn,
};
use crate::agent::model_connections::configuration::{
    self, Auth, Driver, ModelConnection, SourceKind,
};
use crate::agent::model_connections::fake_managed_cloud::{self, ManagedCloud, SharedCloud};
use crate::agent::storage::fake_records_cloud::{self, SharedRecords};
use crate::host::testing::{ACCOUNT, DEVICE, Relay, gateways, provision_at};
use crate::workspace::hosts::control;
use crate::workspace::hosts::identity::CALLER_DEVICE_HEADER;
use crate::workspace::hosts::process::state_dir;
use crate::workspace::hosts::remote::runtime;
use po_client::features::session_ports::local::HostConnection;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const MODEL: &str = "cloud-model";
const REPLY: &str = "Hello from the cloud computer.";

/// An OpenAI-compatible model gateway on loopback: it lists one model and
/// streams `REPLY` to every completion. Returns its `/v1` endpoint and the
/// completion requests it received.
fn model_gateway() -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
    let completions: Arc<Mutex<Vec<Value>>> = Arc::default();
    let received = completions.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 4096];
            let (head, body) = loop {
                let read = stream.read(&mut chunk).unwrap_or(0);
                if read == 0 {
                    break (String::new(), Vec::new());
                }
                bytes.extend_from_slice(&chunk[..read]);
                let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else {
                    continue;
                };
                let head = String::from_utf8_lossy(&bytes[..end]).into_owned();
                let length = head
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|value| value.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                while bytes.len() < end + 4 + length {
                    let read = stream.read(&mut chunk).unwrap_or(0);
                    if read == 0 {
                        break;
                    }
                    bytes.extend_from_slice(&chunk[..read]);
                }
                break (head, bytes[end + 4..].to_vec());
            };
            let (content_type, answer) = if head.starts_with("GET ") && head.contains("/models") {
                ("application/json", json!({"data": [{"id": MODEL}]}).to_string())
            } else if head.starts_with("POST ") && head.contains("/chat/completions") {
                received
                    .lock()
                    .unwrap()
                    .push(serde_json::from_slice(&body).unwrap_or(Value::Null));
                let chunk = json!({"choices": [{"delta": {"content": REPLY}}]});
                let done = json!({"choices": [{"delta": {}, "finish_reason": "stop"}]});
                ("text/event-stream", format!("data: {chunk}\n\ndata: {done}\n\ndata: [DONE]\n\n"))
            } else {
                ("application/json", "{}".to_string())
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (endpoint, completions)
}

/// The model connection the computer was given, saved where the Host reads
/// it, with its model checked; returns the Built-in Agent's route to it.
fn give_model(data_dir: &Path, endpoint: &str) -> String {
    let (saved, _) = configuration::save_at(
        data_dir,
        ModelConnection {
            id: "6f0d1c1e-8a52-4d3b-9c55-2b8f0c9a7e11".into(),
            name: "Cloud computer model".into(),
            endpoint: endpoint.into(),
            source_kind: SourceKind::Local,
            driver: Driver::OpenaiCompatible,
            auth: Auth::None,
            manual_context_window: Some(32768),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    configuration::record_verification_at(data_dir, &saved.id, MODEL, saved.security_gen())
        .unwrap();
    format!("mc_{}/{MODEL}", saved.id.to_lowercase())
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A headless Host for the provisioned cloud computer at `data_dir`, on the
/// Cloud at `api`, keeping its chats in the Cloud.
fn start_headless(data_dir: &Path, api: &str) -> std::thread::JoinHandle<i32> {
    let config = HostConfig::from_args(
        [
            "--headless".to_string(),
            "--data-dir".to_string(),
            data_dir.to_string_lossy().into_owned(),
            "--deployment".to_string(),
            api.to_string(),
            "--records".to_string(),
            "cloud".to_string(),
        ],
        |_| None,
        || PathBuf::from("/unused"),
        "0.6.0",
    )
    .unwrap();
    let seams = Seams {
        gateways: Some(gateways(&Relay::default())),
        ..Seams::default()
    };
    std::thread::spawn(move || run_with(&config, seams))
}

/// This computer's client, allowed `root`.
fn connect(data_dir: &Path, root: &str) -> HostConnection {
    let mut connection = None;
    wait_until("the Host socket answers", || {
        connection = HostConnection::connect(data_dir, "agent-test").ok();
        connection.is_some()
    });
    let connection = connection.unwrap();
    connection.authorize_roots(vec![root.to_string()]);
    connection
}

/// Waits until the Built-in Agent offers a model `chosen` picks; returns its route.
fn offered(connection: &HostConnection, root: &str, chosen: impl Fn(&str) -> bool) -> String {
    let mut found = None;
    wait_until("the Built-in Agent offers the model", || {
        let inspection = runtime().block_on(connection.request(AgentRequest::DiscoverRuntimes(
            RuntimeQuery {
                root_path: Some(root.to_string()),
                runtime_id: Some("puppyone-agent".into()),
                refresh: Some(true),
            },
        )));
        if let Ok(AgentResponse::Inspection(inspection)) = inspection {
            found = inspection.models.iter().map(|m| m.id.clone()).find(|id| chosen(id));
        }
        found.is_some()
    });
    found.unwrap()
}

/// Starts one turn saying "Say hello" on `route`; returns its session id.
fn one_turn(connection: &HostConnection, root: &str, route: &str) -> String {
    let created = runtime().block_on(connection.request(AgentRequest::CreateSession(
        CreateSession {
            root_path: root.to_string(),
            runtime_id: Some("puppyone-agent".into()),
            model: Some(route.to_string()),
            ..Default::default()
        },
    )));
    let Ok(AgentResponse::Snapshot(snapshot)) = created else {
        panic!("a session: {created:?}");
    };
    let session = snapshot.session.clone();
    let started = runtime().block_on(connection.request(AgentRequest::StartTurn(StartTurn {
        root_path: root.to_string(),
        session_id: session.id.clone(),
        preconditions: CommandPreconditions {
            instance_id: session.instance_id.clone(),
            ..Default::default()
        },
        prompt: "Say hello".into(),
        model: Some(route.to_string()),
        ..Default::default()
    })));
    assert!(started.is_ok(), "{started:?}");
    session.id
}

/// Whether the session's turn has ended in the Cloud's records.
fn completed(records: &SharedRecords, session: &str) -> bool {
    records
        .lock()
        .unwrap()
        .sessions
        .get(session)
        .is_some_and(|(_, events)| events.iter().any(|event| event["kind"] == "turn.completed"))
}

fn shut_down(data_dir: &Path) {
    let dir = state_dir(data_dir);
    let mut app = None;
    wait_until("the control channel opens", || {
        app = runtime()
            .block_on(control::connect(
                &dir,
                "desktop",
                Arc::new(|_, _| Box::pin(async { Ok(Value::Null) })),
                Arc::new(|_, _| {}),
                || {},
            ))
            .ok();
        app.is_some()
    });
    let _ = runtime().block_on(app.unwrap().call("shutdown", json!({})));
}

/// The Built-in Agent (`puppyone-agent`) answers one turn in a headless
/// Host on a provisioned cloud computer: the computer's saved model
/// connection is offered over the Host protocol, the turn reaches that
/// model gateway, and the conversation (its session row and its events,
/// the reply among them) lands in the Cloud's records under the computer's
/// device, every request signed by that device for its owner's account.
#[test]
fn a_cloud_computers_host_runs_the_built_in_agent_and_keeps_the_chat_in_the_cloud() {
    // The Cloud: its records API, on loopback.
    let cloud = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let records: SharedRecords = Arc::default();
    let api = format!(
        "{}/api/v1",
        cloud.block_on(fake_records_cloud::serve(records.clone()))
    );
    let (endpoint, completions) = model_gateway();

    // The cloud computer, provisioned for that Cloud and given a model.
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let workspace = data_dir.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    provision_at(&data_dir, &workspace, &api);
    let route = give_model(&data_dir, &endpoint);
    let root = workspace.to_string_lossy().into_owned();
    let running = start_headless(&data_dir, &api);
    let connection = connect(&data_dir, &root);

    // The computer's model is offered for the Built-in Agent; one turn.
    assert_eq!(offered(&connection, &root, |id| id == route), route);
    let session = one_turn(&connection, &root, &route);

    // The turn ends, and its record is in the Cloud.
    wait_until("the turn's events reach the Cloud's records", || completed(&records, &session));
    {
        let records = records.lock().unwrap();
        let (row, events) = &records.sessions[&session];
        assert_eq!(row["provider_id"], "puppyone-agent");
        assert_eq!(row["workspace_root"], json!(root));
        let stored = serde_json::to_string(events).unwrap();
        assert!(stored.contains(REPLY), "the reply is kept: {stored}");
        assert!(stored.contains("Say hello"), "the prompt is kept");
        let records_calls: Vec<_> = records
            .requests
            .iter()
            .filter(|request| request.target.contains("/chat-records/"))
            .collect();
        assert!(!records_calls.is_empty());
        for request in records_calls {
            assert!(
                request
                    .target
                    .starts_with(&format!("/api/v1/hosts/devices/{DEVICE}/chat-records/")),
                "{}",
                request.target
            );
            assert_eq!(request.header(CALLER_DEVICE_HEADER), Some(DEVICE));
            assert_eq!(request.header(super::super::records::OWNER_HEADER), Some(ACCOUNT));
        }
    }
    if let Ok(path) = std::env::var("PUPPYONE_HOST_RECORDS_WIRE") {
        let wire: Vec<Value> = records
            .lock()
            .unwrap()
            .requests
            .iter()
            .map(|r| json!({"method": r.method, "target": r.target, "body": r.body}))
            .collect();
        std::fs::write(path, serde_json::to_string_pretty(&wire).unwrap()).unwrap();
    }
    let asked = completions.lock().unwrap();
    assert!(
        asked.iter().any(|body| body["model"] == MODEL
            && body.to_string().contains("Say hello")),
        "the turn reached the computer's model gateway: {asked:?}"
    );
    drop(asked);

    connection.close();
    shut_down(&data_dir);
    assert_eq!(running.join().unwrap(), 0);
}

/// PuppyOne compute in a cloud computer's Host: no one is signed in there
/// and it was given no model. The Host asks the Cloud for its own model
/// token, signed with its device key for its owner; the Built-in Agent
/// offers PuppyOne's model; a turn is streamed on the token route, billed
/// to the owner, and its record is kept in the Cloud. No person's
/// credential is ever sent.
#[test]
fn a_cloud_computers_host_runs_the_built_in_agent_on_puppyone_compute() {
    let cloud = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let records: SharedRecords = Arc::default();
    let managed: SharedCloud = Arc::new(Mutex::new(ManagedCloud {
        records: Some(records.clone()),
        ..ManagedCloud::default()
    }));
    let api = format!(
        "{}/api/v1",
        cloud.block_on(fake_managed_cloud::serve(managed.clone()))
    );

    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let workspace = data_dir.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    provision_at(&data_dir, &workspace, &api);
    let root = workspace.to_string_lossy().into_owned();
    let running = start_headless(&data_dir, &api);
    let connection = connect(&data_dir, &root);

    let route = offered(&connection, &root, |id| id.ends_with(fake_managed_cloud::MODEL));
    let session = one_turn(&connection, &root, &route);
    wait_until("the turn's events reach the Cloud's records", || completed(&records, &session));
    {
        let records = records.lock().unwrap();
        let stored = serde_json::to_string(&records.sessions[&session].1).unwrap();
        assert!(stored.contains(fake_managed_cloud::REPLY), "the reply is kept: {stored}");
    }

    let managed = managed.lock().unwrap();
    let asked = managed.to("POST", &format!("/api/v1/hosts/devices/{DEVICE}/model-token"));
    assert!(!asked.is_empty());
    assert!(asked.iter().all(|r| r.header(CALLER_DEVICE_HEADER) == Some(DEVICE)
        && r.header(super::super::records::OWNER_HEADER) == Some(ACCOUNT)));
    let sent = managed.to("POST", "/api/v1/ai/host/chat/completions");
    assert!(!sent.is_empty());
    for request in &sent {
        assert!(request.header("authorization").is_some_and(|v| v.starts_with("Bearer pmt1.")));
        assert_eq!(request.body["model"], fake_managed_cloud::MODEL);
    }
    assert!(sent.iter().any(|r| r.body.to_string().contains("Say hello")));
    // Never a person's routes or credential.
    for request in &managed.requests {
        let path = request.target.split('?').next().unwrap_or_default();
        assert!(
            !["/api/v1/ai/chat/completions", "/api/v1/ai/balance", "/api/v1/ai/model-tokens"]
                .contains(&path),
            "{path}"
        );
    }
    drop(managed);

    connection.close();
    shut_down(&data_dir);
    assert_eq!(running.join().unwrap(), 0);
}

/// The App and its Host share one data directory. A model connection the
/// App saves after the Host started is offered by the Host's Built-in
/// Agent as soon as the App says so (`modelConnectionsChanged`), without a
/// restart.
#[test]
fn a_model_the_app_saves_later_is_offered_once_the_app_says_so() {
    let cloud = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let records: SharedRecords = Arc::default();
    let api = format!(
        "{}/api/v1",
        cloud.block_on(fake_records_cloud::serve(records.clone()))
    );
    let (endpoint, _) = model_gateway();
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let workspace = data_dir.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    provision_at(&data_dir, &workspace, &api);
    let root = workspace.to_string_lossy().into_owned();
    let running = start_headless(&data_dir, &api);
    let connection = connect(&data_dir, &root);

    // Saved after the Host read its connections.
    let route = give_model(&data_dir, &endpoint);
    let dir = state_dir(&data_dir);
    let mut app = None;
    wait_until("the control channel opens", || {
        app = runtime()
            .block_on(control::connect(
                &dir,
                "desktop",
                Arc::new(|_, _| Box::pin(async { Ok(Value::Null) })),
                Arc::new(|_, _| {}),
                || {},
            ))
            .ok();
        app.is_some()
    });
    let app = app.unwrap();
    assert_eq!(
        runtime().block_on(app.call("modelConnectionsChanged", json!({}))),
        Ok(json!(true))
    );
    assert_eq!(offered(&connection, &root, |id| id == route), route);

    connection.close();
    let _ = runtime().block_on(app.call("shutdown", json!({})));
    assert_eq!(running.join().unwrap(), 0);
}

/// Every window of the App reaches the one engine in the Host: a
/// conversation one window starts is in the other's list, and its turn
/// goes on after the window that started it closes.
#[test]
fn two_windows_of_one_host_see_the_same_conversations() {
    let cloud = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let records: SharedRecords = Arc::default();
    let api = format!(
        "{}/api/v1",
        cloud.block_on(fake_records_cloud::serve(records.clone()))
    );
    let (endpoint, _) = model_gateway();
    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let workspace = data_dir.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    provision_at(&data_dir, &workspace, &api);
    let route = give_model(&data_dir, &endpoint);
    let root = workspace.to_string_lossy().into_owned();
    let running = start_headless(&data_dir, &api);

    let first = connect(&data_dir, &root);
    let second = connect(&data_dir, &root);
    offered(&first, &root, |id| id == route);
    let session = one_turn(&first, &root, &route);
    // The window that started it leaves; the turn still ends.
    first.close();
    wait_until("the turn ends without its window", || completed(&records, &session));

    let mut listed = Vec::new();
    wait_until("the other window lists the conversation", || {
        let page = runtime().block_on(second.request(AgentRequest::ListSessions(
            crate::agent::contract::protocol::ListSessions {
                root_path: root.clone(),
                ..Default::default()
            },
        )));
        if let Ok(AgentResponse::Sessions(page)) = page {
            listed = page.sessions.iter().map(|s| s.id.clone()).collect();
        }
        listed.contains(&session)
    });

    second.close();
    shut_down(&data_dir);
    assert_eq!(running.join().unwrap(), 0);
}

/// On a headless cloud computer Host, `publish_to_git` pauses for explicit
/// approval and, once approved, signs a POST to `/hosts/devices/{id}/publish`
/// with the device key and `X-PuppyOne-Device-Owner`.
#[test]
fn a_cloud_computers_host_publishes_to_git_over_device_signed_route_only_after_approval() {
    use crate::agent::contract::protocol::{ApprovalDecision, ResolveApproval};

    let cloud = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let publish_calls: Arc<Mutex<Vec<(String, String, Value)>>> = Arc::default();
    let seen_publish = publish_calls.clone();
    let records_store: SharedRecords = Arc::default();
    let store_ref = records_store.clone();
    let api = format!(
        "{}/api/v1",
        cloud.block_on(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                loop {
                    let Ok((mut stream, _)) = listener.accept().await else {
                        return;
                    };
                    let seen_publish = seen_publish.clone();
                    let store_ref = store_ref.clone();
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
                        let mut request_line = lines.next().unwrap_or_default().split(' ');
                        let method = request_line.next().unwrap_or_default().to_string();
                        let target = request_line.next().unwrap_or_default().to_string();
                        let mut length = 0usize;
                        let mut owner = String::new();
                        let mut device = String::new();
                        for line in lines {
                            if let Some((name, value)) = line.split_once(':') {
                                let lower = name.trim().to_ascii_lowercase();
                                if lower == "content-length" {
                                    length = value.trim().parse().unwrap_or(0);
                                } else if lower == "x-puppyone-device-owner" {
                                    owner = value.trim().to_string();
                                } else if lower == CALLER_DEVICE_HEADER.to_ascii_lowercase() {
                                    device = value.trim().to_string();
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
                        let body = &buffer[header_end..(header_end + length).min(buffer.len())];
                        let (status, answer) = if method == "POST" && target.ends_with("/publish") {
                            let payload: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
                            seen_publish.lock().unwrap().push((owner, device, payload));
                            (200u16, json!({"status": "published", "tip": "abc1234"}))
                        } else if target.split('?').next().unwrap_or("").contains("/chat-records/") {
                            fake_records_cloud::handle(&store_ref, &method, &target, body)
                        } else {
                            (404u16, json!({"detail": "not found"}))
                        };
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
            format!("http://127.0.0.1:{port}")
        })
    );

    // Model gateway that requests `publish_to_git` on turn 1 and replies on turn 2.
    let model_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/v1", model_listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut completions = 0usize;
        for mut stream in model_listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 4096];
            let head = loop {
                let read = stream.read(&mut chunk).unwrap_or(0);
                if read == 0 {
                    break String::new();
                }
                bytes.extend_from_slice(&chunk[..read]);
                let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else {
                    continue;
                };
                let head = String::from_utf8_lossy(&bytes[..end]).into_owned();
                let length = head
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|value| value.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                while bytes.len() < end + 4 + length {
                    let read = stream.read(&mut chunk).unwrap_or(0);
                    if read == 0 {
                        break;
                    }
                    bytes.extend_from_slice(&chunk[..read]);
                }
                break head;
            };
            let (ct, answer) = if head.starts_with("GET ") && head.contains("/models") {
                (
                    "application/json",
                    json!({"data": [{"id": MODEL}]}).to_string(),
                )
            } else {
                completions += 1;
                let delta = if completions == 1 {
                    json!({"tool_calls": [{"index": 0, "id": "cloud-pub-1", "function": {
                        "name": "publish_to_git",
                        "arguments": json!({"message": "Cloud ship"}).to_string(),
                    }}]})
                } else {
                    json!({"content": "Published to cloud git."})
                };
                let chunk = json!({"choices": [{"delta": delta}]});
                let done = json!({"choices": [{"delta": {}, "finish_reason": "stop"}]});
                (
                    "text/event-stream",
                    format!("data: {chunk}\n\ndata: {done}\n\ndata: [DONE]\n\n"),
                )
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: {ct}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });

    let temp = tempfile::tempdir().unwrap();
    let data_dir = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let workspace = data_dir.join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    provision_at(&data_dir, &workspace, &api);
    let route = give_model(&data_dir, &endpoint);
    let root = workspace.to_string_lossy().into_owned();
    let running = start_headless(&data_dir, &api);

    let connection = connect(&data_dir, &root);
    offered(&connection, &root, |id| id == route);
    let session = one_turn(&connection, &root, &route);

    // Wait for the approval request to arrive in the session snapshot; publish must not have run yet.
    let mut approval_req: Option<(Option<String>, String, String)> = None;
    wait_until("publish_to_git pauses for approval", || {
        let opened = runtime().block_on(connection.request(AgentRequest::OpenSession(
            crate::agent::contract::protocol::OpenSession {
                root_path: root.clone(),
                session_id: session.clone(),
                runtime_id: "puppyone-agent".into(),
                item_id: None,
            },
        )));
        if let Ok(AgentResponse::Opened(crate::agent::contract::dto::SessionOpenResult::Opened(
            snapshot,
        ))) = opened
            && let Some(first) = snapshot.display.approvals.first()
            && let Some(request_id) = first["requestId"].as_str()
        {
            let turn_id = first["turnId"]
                .as_str()
                .map(str::to_string)
                .or_else(|| snapshot.session.active_turn_id.clone())
                .unwrap_or_default();
            if !turn_id.is_empty() {
                approval_req = Some((
                    snapshot.session.instance_id.clone(),
                    turn_id,
                    request_id.to_string(),
                ));
            }
        }
        approval_req.is_some()
    });
    assert!(publish_calls.lock().unwrap().is_empty());

    // Approve over the Host protocol -> Host invokes the device-signed publish endpoint.
    let (instance_id, turn_id, request_id) = approval_req.unwrap();
    let resolved = runtime().block_on(connection.request(AgentRequest::ResolveApproval(
        ResolveApproval {
            root_path: root.clone(),
            session_id: session.clone(),
            turn_id,
            request_id,
            command_id: None,
            preconditions: CommandPreconditions {
                instance_id,
                ..Default::default()
            },
            decision: ApprovalDecision::Accept,
        },
    )));
    assert!(resolved.is_ok(), "{resolved:?}");

    wait_until("device-signed publish call lands on Cloud", || {
        !publish_calls.lock().unwrap().is_empty()
    });
    wait_until("turn finishes after cloud publish", || {
        completed(&records_store, &session)
    });
    let calls = publish_calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, ACCOUNT);
    assert_eq!(calls[0].1, DEVICE);
    assert_eq!(calls[0].2["message"], "Cloud ship");

    connection.close();
    shut_down(&data_dir);
    assert_eq!(running.join().unwrap(), 0);
}
