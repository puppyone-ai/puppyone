use super::*;
use core::prelude::v1::test;
use std::sync::Mutex;

const NOW: i64 = 1_793_361_600_000; // 2026-10-30T12:00:00Z
fn at(seconds_ago: i64) -> String {
    chrono::DateTime::from_timestamp_millis(NOW - seconds_ago * 1000)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
fn agent() -> ConnectedAgent {
    ConnectedAgent {
        id: "c1".into(),
        name: "秘书小陈".into(),
        avatar: None,
        admission: Admission::SignIn,
        grant_id: "g1".into(),
        connected_at: at(9000),
        expires_at: Some("2026-11-29T00:00:00Z".into()),
    }
}
fn closed(grant: &str, seconds_ago: i64) -> Session {
    Session {
        grant_id: grant.into(),
        state: "closed".into(),
        created_at: at(seconds_ago + 1),
        closed_at: Some(at(seconds_ago)),
        lease_until: at(seconds_ago - 30),
        ..Default::default()
    }
}
fn one(sessions: Option<&[Session]>) -> WorkspaceAgent {
    resolve(&[agent()], sessions, NOW).remove(0)
}

#[test]
fn what_the_header_says_about_an_agent() {
    // Active while a session is open.
    let open = Session {
        grant_id: "g1".into(),
        state: "active".into(),
        created_at: at(900),
        closed_at: None,
        lease_until: at(-30),
        ..Default::default()
    };
    assert!(one(Some(&[open])).active);
    // Still active between the one-second connections of a task.
    assert!(one(Some(&[closed("g1", 60)])).active);
    // Quiet once it has really stopped, and it remembers when.
    let quiet = one(Some(&[closed("g1", 600), closed("g1", 3000)]));
    assert!(!quiet.active);
    assert_eq!(quiet.last_active_at, Some(at(600)));
    // A session nobody closed whose lease ran out.
    let abandoned = Session {
        grant_id: "g1".into(),
        state: "active".into(),
        created_at: at(4000),
        closed_at: None,
        lease_until: at(3900),
        ..Default::default()
    };
    assert!(!one(Some(&[abandoned])).active);
    // Never another Agent's session.
    let other = one(Some(&[closed("g2", 5)]));
    assert!(!other.active && other.last_active_at.is_none());
    // Unreadable sessions are not "none".
    assert!(!one(None).activity_known);
    assert!(one(Some(&[])).activity_known);
    // A server that reports commands: connected but idle is at rest,
    // and only a command counts as activity.
    let idle = Session {
        grant_id: "g1".into(),
        state: "active".into(),
        created_at: at(9000),
        lease_until: at(-30),
        commands_running: Some(0),
        last_command_at: Some(at(1200)),
        ..Default::default()
    };
    let quiet = one(Some(std::slice::from_ref(&idle)));
    assert!(!quiet.active);
    assert_eq!(quiet.last_active_at, Some(at(1200)));
    let running = Session {
        commands_running: Some(1),
        ..idle.clone()
    };
    assert!(one(Some(&[running])).active);
    // Within two minutes of its last command it still counts.
    let between = Session {
        last_command_at: Some(at(60)),
        ..idle.clone()
    };
    assert!(one(Some(&[between])).active);
    let never = Session {
        last_command_at: None,
        ..idle.clone()
    };
    let fresh = one(Some(&[never]));
    assert!(!fresh.active && fresh.last_active_at.is_none());
    // A lapsed lease is not at work, even with a command recorded as
    // running.
    let lapsed = Session {
        commands_running: Some(1),
        last_command_at: Some(at(3900)),
        lease_until: at(3800),
        ..idle.clone()
    };
    assert!(!one(Some(&[lapsed])).active);
    // Closed, it remembers its last command, not when it opened or
    // closed.
    let closed_connection = Session {
        state: "closed".into(),
        closed_at: Some(at(60)),
        last_command_at: Some(at(700)),
        ..idle
    };
    let quiet = one(Some(&[closed_connection]));
    assert!(!quiet.active);
    assert_eq!(quiet.last_active_at, Some(at(700)));
}

/// At work, an Agent is busy at its commands, or thinking between them
/// once it has been quiet a while; past the grace it rests.
#[test]
fn an_agent_at_work_is_busy_or_thinking() {
    let idle = Session {
        grant_id: "g1".into(),
        state: "active".into(),
        created_at: at(9000),
        lease_until: at(-30),
        commands_running: Some(0),
        ..Default::default()
    };
    let with = |running: u32, seconds_ago: i64| {
        one(Some(&[Session {
            commands_running: Some(running),
            last_command_at: Some(at(seconds_ago)),
            ..idle.clone()
        }]))
    };
    let running = with(1, 600);
    assert!(running.active && running.busy);
    let moments_ago = with(0, 10);
    assert!(moments_ago.active && moments_ago.busy);
    let thinking = with(0, 60);
    assert!(thinking.active && !thinking.busy);
    let resting = with(0, 600);
    assert!(!resting.active && !resting.busy);
    // A server that only reports connections: busy while one is open.
    let open = Session {
        grant_id: "g1".into(),
        state: "active".into(),
        created_at: at(900),
        lease_until: at(-30),
        ..Default::default()
    };
    let older = one(Some(&[open]));
    assert!(older.active && older.busy);
    // Unreadable sessions say nothing.
    assert!(!one(None).busy);
}

#[test]
fn an_invite_shows_only_the_start_of_its_secret() {
    assert_eq!(
        mask_secret("https://api.puppyone.ai/agent/pai_abcdefghijk"),
        format!("https://api.puppyone.ai/agent/pai_abcd{UNMADE}")
    );
    assert_eq!(
        mask_secret("https://api.puppyone.ai/agent/short"),
        "https://api.puppyone.ai/agent/short"
    );
}

struct Recorded(Mutex<Vec<ApiRequest>>, Vec<Value>);
impl Transport for Recorded {
    fn request(&self, request: ApiRequest) -> Result<Value> {
        let mut seen = self.0.lock().unwrap();
        let reply = self.1.get(seen.len()).cloned().unwrap_or(Value::Null);
        seen.push(request);
        Ok(reply)
    }
}

#[test]
fn a_link_is_made_for_the_running_workspace_and_its_prompt_names_the_project() {
    let transport = Arc::new(Recorded(
        Default::default(),
        vec![
            json!({"code": 0, "data": {"workspace": {"id": "wb-1"}}}),
            json!({"data": {"agent_url": "https://api.puppyone.ai/agent/x"}}),
        ],
    ));
    let client = Client::new(transport.clone());
    let url = client.create_link("p1", Admission::SignIn).unwrap();
    assert_eq!(
        connect_message("Docs", &url),
        "Connect to my puppyone project \"Docs\" by following https://api.puppyone.ai/agent/x"
    );
    let seen = transport.0.lock().unwrap();
    assert_eq!(seen[0].path, "/projects/p1/workbench");
    assert_eq!(
        (seen[1].method.clone(), seen[1].path.as_str()),
        (Method::POST, "/projects/p1/agent-links")
    );
    let body = seen[1].body.as_ref().unwrap();
    assert_eq!(body["workbench_id"], "wb-1");
    assert_eq!(body["admission"], "sign_in");
    let secret = body["secret"].as_str().unwrap();
    assert!(secret.starts_with("pai_") && secret.len() == 4 + 43);
    assert!(uuid::Uuid::parse_str(body["id"].as_str().unwrap()).is_ok());
    drop(seen);
    // No hosted workspace, no link.
    let none = Client::new(Arc::new(Recorded(
        Default::default(),
        vec![json!({"workspace": null})],
    )));
    assert_eq!(
        none.create_link("p1", Admission::Link),
        Err(Error::Status(409))
    );
    assert_eq!(
        link_preview("https://api.puppyone.ai/api/v1"),
        "https://api.puppyone.ai/agent/"
    );
}

#[test]
fn the_inventory_tolerates_servers_that_predate_requests() {
    let client = Client::new(Arc::new(Recorded(
        Default::default(),
        vec![
            json!({"links": [], "connections": [{"id": "c1", "name": "Codex",
                "admission": "link", "grant_id": "g1", "connected_at": "2026-10-30T12:00:00Z",
                "expires_at": null}]}),
        ],
    )));
    let inventory = client.links("p1").unwrap();
    assert!(inventory.pending.is_empty() && !inventory.open_links_enabled);
    assert_eq!(inventory.connections[0].admission, Admission::Link);
}

#[test]
fn owner_changes_use_the_products_requests() {
    let transport = Arc::new(Recorded(Default::default(), vec![]));
    let client = Client::new(transport.clone());
    client.remove("p1", "g1").unwrap();
    client.decide("r1", false).unwrap();
    assert!(client.remove("p1", "../x").is_err());
    let seen = transport.0.lock().unwrap();
    let calls: Vec<_> = seen
        .iter()
        .map(|r| (r.method.as_str().to_owned(), r.path.clone(), r.body.clone()))
        .collect();
    assert_eq!(
        calls,
        vec![
            (
                "PATCH".into(),
                "/projects/p1/access/grants/g1".into(),
                Some(json!({"state": "revoked"}))
            ),
            (
                "POST".into(),
                "/agent-links/connections/r1/decision".into(),
                Some(json!({"decision": "reject"}))
            ),
        ]
    );
}
