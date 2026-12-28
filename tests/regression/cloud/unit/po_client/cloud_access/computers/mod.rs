use super::*;
use serde_json::{Value, json};
use std::{collections::VecDeque, sync::Mutex};

struct MockTransport {
    recorded: Mutex<Vec<ApiRequest>>,
    responses: Mutex<VecDeque<Result<Value>>>,
}

impl MockTransport {
    fn new(responses: Vec<Result<Value>>) -> Arc<Self> {
        Arc::new(Self {
            recorded: Mutex::new(Vec::new()),
            responses: Mutex::new(responses.into()),
        })
    }
}

impl Transport for MockTransport {
    fn request(&self, request: ApiRequest) -> Result<Value> {
        self.recorded.lock().unwrap().push(request);
        self.responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(Error::Unavailable))
    }
}

#[test]
fn slack_context_check_is_exact_and_fails_closed_on_bad_response() {
    let transport = MockTransport::new(vec![
        Ok(json!({"sessions": [{"session_id": "other", "platform": "slack"}]})),
        Ok(json!({"sessions": [{"session_id": "s1", "platform": "slack"}]})),
        Ok(json!({})),
    ]);
    let client = Client::new(transport.clone());
    assert!(!client.is_slack_session("p1", "s1").unwrap());
    assert!(client.is_slack_session("p1", "s1").unwrap());
    assert!(client.is_slack_session("p1", "s1").is_err());
    assert!(client.is_slack_session("p1", "s1").is_err());
    let calls = transport.recorded.lock().unwrap();
    assert_eq!(calls[0].path, "/projects/p1/chat-apps/sessions");
    assert_eq!(calls[0].query, vec![("session_id".to_owned(), "s1".to_owned())]);
}

#[test]
fn status_and_open_wire_contracts_preserve_host_device_id() {
    let transport = MockTransport::new(vec![
        Ok(json!({
            "personal_agent": {
                "id": "wb-alice",
                "state": "running",
                "profile": "personal_agent",
                "workbench_kind": "personal_agent",
                "host_workbench_id": "wb-host",
                "collaboration_mode": "fly_host_export",
                "internet_access": true,
                "host_device_id": "dev-42"
            }
        })),
        Ok(json!({
            "personal_agent": {
                "id": "wb-alice",
                "state": "running",
                "profile": "personal_agent",
                "workbench_kind": "personal_agent",
                "host_workbench_id": "wb-host",
                "collaboration_mode": "fly_host_export",
                "internet_access": true,
                "host_device_id": "dev-42"
            }
        })),
    ]);

    let client = Client::new(transport.clone());

    let status = client.status("proj-1").unwrap().unwrap();
    assert!(status.is_running());
    assert_eq!(status.workbench_kind.as_deref(), Some("personal_agent"));
    assert!(status.internet_access);
    assert_eq!(status.server_device_id.as_deref(), Some("dev-42"));

    let opened = client.open("proj-1").unwrap();
    assert_eq!(opened.id, "wb-alice");
    assert_eq!(opened.server_device_id.as_deref(), Some("dev-42"));

    let reqs = transport.recorded.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].method, Method::GET);
    assert_eq!(reqs[0].path, "/projects/proj-1/workbench/personal-agent");
    assert_eq!(reqs[1].method, Method::POST);
    assert_eq!(
        reqs[1].path,
        "/projects/proj-1/workbench/personal-agent/open"
    );
}

#[test]
fn rejects_path_traversal() {
    let transport = MockTransport::new(vec![]);
    let client = Client::new(transport);
    assert!(matches!(client.status("../etc"), Err(Error::Invalid(_))));
    assert!(matches!(client.open("../etc"), Err(Error::Invalid(_))));
    assert!(matches!(client.catalog("../etc"), Err(Error::Invalid(_))));
}

#[test]
fn catalog_reads_pinned_cli_entries_and_normalizes_aliases() {
    let transport = MockTransport::new(vec![Ok(json!({
        "schema_version": 1,
        "agents": [
            {"id": "codex", "name": "Codex", "tier": 1, "auth_methods": ["device_code"]},
            {"id": "claude", "name": "Claude Code", "tier": 1},
            {"id": "copilot", "name": "GitHub Copilot", "tier": 2}
        ]
    }))]);
    let client = Client::new(transport.clone());
    let agents = client.catalog("proj-1").unwrap();
    assert_eq!(agents.len(), 3);
    assert_eq!(agents[0].id, "codex");
    assert_eq!(agents[0].name, "Codex");
    assert_eq!(agents[0].auth_methods, vec!["device_code"]);
    let reqs = transport.recorded.lock().unwrap();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].method, Method::GET);
    assert_eq!(reqs[0].path, "/projects/proj-1/agent-compute/catalog");
}

#[test]
fn history_pages_are_atomic_and_cannot_repeat_a_cursor_or_switch_sessions() {
    let first = json!({"session":{"id":"s"},"events":[{"sequence":3}],"has_more":true});
    let last = json!({"session":{"id":"s"},"events":[{"sequence":4}],"last_sequence":4});
    let client = Client::new(MockTransport::new(vec![Ok(first.clone()), Ok(last)]));
    let page = client.read_server_chat_events("d", "s", 2).unwrap();
    assert_eq!(
        page.events.iter().map(|e| e.sequence).collect::<Vec<_>>(),
        [3, 4]
    );
    for invalid in [
        first.clone(),
        json!({"session":{"id":"s"},"events":[],"has_more":true}),
        json!({"session":{"id":"other"},"events":[{"sequence":4}]}),
    ] {
        let client = Client::new(MockTransport::new(vec![Ok(first.clone()), Ok(invalid)]));
        assert!(client.read_server_chat_events("d", "s", 2).is_err());
    }
}

#[test]
fn list_computer_chat_sessions_and_read_events_use_owner_readonly_history_routes() {
    let transport = MockTransport::new(vec![
        Ok(json!({
            "sessions": [{
                "id": "sess-1",
                "workspace_root": "/workspace",
                "provider_id": "codex",
                "title": "Fix sleeping history",
                "last_state": "completed",
                "last_sequence": 4,
                "created_at": "2026-12-11T00:00:00Z",
                "updated_at": "2026-12-11T00:05:00Z",
                "archived_at": null
            }]
        })),
        Ok(json!({
            "session": {
                "id": "sess-1",
                "workspace_root": "/workspace",
                "provider_id": "codex",
                "title": "Fix sleeping history",
                "last_state": "completed",
                "last_sequence": 4,
                "created_at": "2026-12-11T00:00:00Z",
                "updated_at": "2026-12-11T00:05:00Z"
            },
            "events": [
                {
                    "sequence": 3,
                    "schema_version": 1,
                    "kind": "assistant.completed",
                    "turn_id": "turn-1",
                    "item_id": "asst-1",
                    "emitted_at": "2026-12-11T00:04:00Z",
                    "envelope": {
                        "type": "assistant.completed",
                        "turnId": "turn-1",
                        "payload": {"text": "Done without waking"}
                    }
                }
            ],
            "last_sequence": 4
        })),
    ]);
    let client = Client::new(transport.clone());

    let sessions = client.list_server_chat_sessions("dev-1", 25).unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].id, "sess-1");
    assert_eq!(sessions[0].provider_id, "codex");
    assert_eq!(sessions[0].title.as_deref(), Some("Fix sleeping history"));
    assert_eq!(sessions[0].last_sequence, 4);

    let page = client
        .read_server_chat_events("dev-1", "sess-1", 2)
        .unwrap();
    assert_eq!(page.session.id, "sess-1");
    assert_eq!(page.last_sequence, 4);
    assert_eq!(page.events.len(), 1);
    assert_eq!(page.events[0].sequence, 3);
    assert_eq!(page.events[0].kind, "assistant.completed");

    let reqs = transport.recorded.lock().unwrap();
    assert_eq!(reqs[0].method, Method::GET);
    assert_eq!(reqs[0].path, "/hosts/devices/dev-1/chat-history/sessions");
    assert_eq!(reqs[0].query, vec![("limit".into(), "25".into())]);
    assert_eq!(reqs[1].method, Method::GET);
    assert_eq!(
        reqs[1].path,
        "/hosts/devices/dev-1/chat-history/sessions/sess-1/events"
    );
    assert_eq!(reqs[1].query, vec![("after".into(), "2".into()), ("limit".into(), "500".into())]);

    assert!(matches!(
        client.list_server_chat_sessions("../bad", 10),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        client.read_server_chat_events("dev-1", "../bad", 0),
        Err(Error::Invalid(_))
    ));
}
