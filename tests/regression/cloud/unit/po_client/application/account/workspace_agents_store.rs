use super::*;
use crate::cloud_access::account::model::ApiRequest;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

fn key_for(api: &str, user: &str, epoch: u64, project: &str) -> String {
    use crate::cloud_access::account::model::{Binding, Environment};
    let api = if api.ends_with("/api/v1") { api.to_string() } else { format!("{api}/api/v1") };
    let origin = api.trim_end_matches("/api/v1");
    scope_key(&Binding {
        environment: Environment::new(&api, origin).unwrap(),
        user: user.into(), instance: uuid::Uuid::nil(), epoch,
    }, project)
}

struct ScriptedTransport {
    denied: Mutex<bool>,
    connections: Mutex<Value>,
    pending: Mutex<Value>,
    sessions: Mutex<Value>,
}

impl services::Transport for ScriptedTransport {
    fn request(&self, request: ApiRequest) -> services::Result<Value> {
        if request.path.ends_with("/workbench") {
            return Ok(json!({"workspace": {"id": "wb-1"}}));
        }
        if request.method == reqwest::Method::POST && request.path.ends_with("/agent-links") {
            return Ok(json!({"agent_url": "https://api.puppyone.ai/agent/pai_secret123456"}));
        }
        if request.path.ends_with("/decision") || request.path.contains("/grants/") {
            return Ok(json!({}));
        }
        if request.path.ends_with("/agent-links") {
            if *self.denied.lock().unwrap() {
                return Err(Error::Status(403));
            }
            return Ok(json!({
                "links": [],
                "connections": self.connections.lock().unwrap().clone(),
                "pending": self.pending.lock().unwrap().clone(),
            }));
        }
        if request.path.ends_with("/access/sessions") {
            return Ok(self.sessions.lock().unwrap().clone());
        }
        Ok(Value::Null)
    }
}

fn drive(core: &mut CloudAgentsCore, mut fx: AgentsEffects, now_ms: i64) -> Option<String> {
    let mut clipboard = fx.clipboard.take();
    while !fx.jobs.is_empty() {
        let jobs = std::mem::take(&mut fx.jobs);
        for job in jobs {
            let next = core.finish(job.run(), now_ms);
            if next.clipboard.is_some() {
                clipboard = next.clipboard.clone();
            }
            fx.merge(next);
        }
    }
    clipboard
}

#[test]
fn invite_knock_approve_connect_and_403_deny_work_without_gpui() {
    let transport = Arc::new(ScriptedTransport {
        denied: Mutex::new(false),
        connections: Mutex::new(json!([])),
        pending: Mutex::new(json!([])),
        sessions: Mutex::new(json!([])),
    });
    let client = Client::new(transport.clone());
    let mut core = CloudAgentsCore::new();
    let now = 1_700_000_000_000i64;

    let fx = core.attach(Some(AgentsScope {
        fixture: true,
        key: key_for("https://api.puppyone.ai", "u1", 1, "p1"),
        project: "p1".into(),
        project_name: "Demo".into(),
        api: "https://api.puppyone.ai".into(),
        client: client.clone(),
    }));
    drive(&mut core, fx, now);
    assert!(core.known && core.manageable && core.agents.is_empty());

    // Open dialog -> invite mode -> copy link -> clipboard populated & Waiting.
    core.set_dialog_open(true);
    core.open(Opener::Invite);
    let fx = core.copy_invite();
    let clip = drive(&mut core, fx, now).expect("clipboard message");
    assert!(clip.contains("https://api.puppyone.ai/agent/pai_secret123456"));
    assert_eq!(core.copy, CopyStatus::Copied);
    assert_eq!(core.invite_phase_at(now), InvitePhase::Waiting);

    // Agent knocks -> phase becomes Knocking.
    *transport.pending.lock().unwrap() = json!([{
        "id": "req-1", "name": "Claude Code", "avatar": "claude",
        "admission": "sign_in", "requested_at": "2026-12-09T00:00:00Z",
        "expires_at": "2026-12-09T00:10:00Z"
    }]);
    let fx = core.refresh();
    drive(&mut core, fx, now + 1000);
    assert_eq!(core.invite_phase_at(now + 1000), InvitePhase::Knocking);

    // Owner approves -> agent connects -> phase transitions Connecting -> Joined.
    *transport.pending.lock().unwrap() = json!([]);
    *transport.connections.lock().unwrap() = json!([{
        "id": "a-1", "name": "Claude Code", "admission": "sign_in",
        "grant_id": "g-1", "connected_at": "2026-12-09T00:00:00Z",
        "expires_at": "2026-12-10T00:00:00Z"
    }]);
    let fx = core.decide("req-1", true);
    drive(&mut core, fx, now + 2000);
    assert_eq!(core.invite_phase_at(now + 2000), InvitePhase::Connecting);
    assert!(core.connect_overdue_at(now + 2000 + CONNECT_WAIT.as_millis() as i64));

    *transport.sessions.lock().unwrap() = json!([{
        "grant_id": "g-1", "state": "active",
        "created_at": "2026-12-09T00:00:00Z", "closed_at": null,
        "lease_until": "2099-01-01T00:00:00Z", "commands_running": 1,
        "last_command_at": "2026-12-09T00:00:01Z"
    }]);
    let fx = core.refresh();
    drive(&mut core, fx, now + 3000);
    assert_eq!(core.invite_phase_at(now + 3000), InvitePhase::Joined);

    // 403 ends polling and clears state.
    *transport.denied.lock().unwrap() = true;
    let fx = core.refresh();
    let res = core.finish(fx.jobs.into_iter().next().unwrap().run(), now + 4000);
    assert_eq!(res.poll, Some(None));
    assert!(!core.manageable && core.agents.is_empty());
    assert!(core.poll_interval().is_none());
}

fn sample_agent(id: &str) -> Value {
    json!({
        "id": id,
        "name": "Claude Code",
        "admission": "sign_in",
        "grant_id": format!("g-{id}"),
        "connected_at": "2026-10-30T12:00:00Z",
        "expires_at": null
    })
}

/// The host, the account, its sign-in generation and the Project each
/// make a scope of their own.
#[test]
fn every_part_of_the_identity_makes_its_own_scope() {
    let key = key_for("https://api.puppyone.ai/api/v1", "alice", 1, "p1");
    for other in [
        key_for("https://other.puppyone.ai/api/v1", "alice", 1, "p1"),
        key_for("https://api.puppyone.ai/api/v1", "bob", 1, "p1"),
        key_for("https://api.puppyone.ai/api/v1", "alice", 2, "p1"),
        key_for("https://api.puppyone.ai/api/v1", "alice", 1, "p2"),
    ] {
        assert_ne!(key, other);
    }
}

/// Connected means any session of the Agent's grant is known; a list of
/// sessions that could not be read says nothing either way.
#[test]
fn an_agent_is_connected_once_any_session_of_its_grant_is_known() {
    let at = |known, active, last: Option<&str>| WorkspaceAgent {
        agent: serde_json::from_value(sample_agent("c1")).unwrap(),
        active,
        busy: active,
        last_active_at: last.map(str::to_owned),
        activity_known: known,
    };
    assert!(!connected(&at(true, false, None)));
    assert!(connected(&at(true, true, None)));
    assert!(connected(&at(true, false, Some("2026-10-30T12:00:08Z"))));
    assert!(connected(&at(false, false, None)));
}
