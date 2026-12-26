use super::*;
use crate::cloud_access::account::model::ApiRequest;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

struct ScriptedChatServer {
    link_state: Mutex<String>,
    link_failure: Mutex<Option<String>>,
    fail_sync: Mutex<bool>,
}

impl services::Transport for ScriptedChatServer {
    fn request(&self, request: ApiRequest) -> services::Result<Value> {
        if request.path.ends_with("/chat-apps") {
            return Ok(json!({
                "can_manage": true,
                "platforms": ["telegram", "slack", "wecom"],
                "mentions": {"telegram": "@PuppyBot"},
                "required_scopes": {"slack": ["files:read", "channels:history"]},
                "connections": [],
                "conversations": []
            }));
        }
        if request.path.ends_with("/chat-apps/sessions") {
            if request
                .query
                .iter()
                .any(|(k, v)| k == "session_id" && v == "old")
            {
                return Ok(json!({
                    "sessions": [{"thread_id":"t","conversation_id":"c","session_id":"old",
                        "platform":"slack","chat_name":"#design","chat_kind":"group","synced":false}],
                    "runs": [{"run_id":"host-run-42","session_id":"old","platform":"slack",
                        "chat_name":"#design","asker_label":"Mia"}]
                }));
            }
            return Ok(json!({
                "can_manage": true,
                "sessions": [{
                    "thread_id": "th-1",
                    "conversation_id": "c-1",
                    "session_id": "s-1",
                    "platform": "telegram",
                    "chat_name": "Team Ops",
                    "chat_kind": "group",
                    "synced": true
                }],
                "runs": []
            }));
        }
        if request.path.contains("/chat-apps/sessions/") && request.path.ends_with("/sync") {
            if *self.fail_sync.lock().unwrap() {
                return Err(Error::Status(500));
            }
            return Ok(json!({
                "thread_id": "th-1",
                "conversation_id": "c-1",
                "session_id": "s-1",
                "platform": "telegram",
                "chat_name": "Team Ops",
                "chat_kind": "group",
                "synced": false
            }));
        }
        if request.path.ends_with("/chat-apps/links") && request.method == reqwest::Method::POST {
            let platform = request
                .body
                .as_ref()
                .and_then(|b| b["platform"].as_str())
                .unwrap_or("telegram");
            if platform == "slack" {
                return Ok(json!({
                    "link": {
                        "id": "l-slack",
                        "purpose": "install",
                        "platform": "slack",
                        "expires_at": "2099-01-01T00:00:00Z",
                        "state": "waiting"
                    },
                    "install_url": "https://slack.com/oauth/v2/authorize?client_id=1"
                }));
            }
            return Ok(json!({
                "link": {
                    "id": "l-tg",
                    "purpose": "bind",
                    "platform": "telegram",
                    "expires_at": "2099-01-01T00:00:00Z",
                    "state": "waiting"
                },
                "links": {
                    "group": "https://t.me/PuppyBot?startgroup=123456",
                    "dm": "https://t.me/PuppyBot?start=123456"
                }
            }));
        }
        if request.path.contains("/chat-apps/links/") {
            let state = self.link_state.lock().unwrap().clone();
            let failure = self.link_failure.lock().unwrap().clone();
            return Ok(json!({
                "id": "l-slack",
                "purpose": "install",
                "platform": "slack",
                "expires_at": "2099-01-01T00:00:00Z",
                "state": state,
                "failure": failure,
                "failure_team": "Acme"
            }));
        }
        Ok(Value::Null)
    }
}

fn drive(core: &mut CloudChatsCore, mut fx: ChatsEffects, now_ms: i64) -> ChatsEffects {
    let mut combined = ChatsEffects::default();
    while !fx.jobs.is_empty() {
        let jobs = std::mem::take(&mut fx.jobs);
        combined.open_urls.extend(std::mem::take(&mut fx.open_urls));
        combined.activate_app |= fx.activate_app;
        for job in jobs {
            let next = core.finish(job.run(), now_ms);
            fx.merge(next);
        }
    }
    combined.merge(fx);
    combined
}

#[test]
fn a_legacy_slack_link_never_produces_a_sync_job() {
    let mut index = ChatSessionIndexCore::new();
    index.store_project(
        "p1",
        serde_json::from_value(json!({
            "can_manage": true, "sessions": [{
                "thread_id": "t", "conversation_id": "c", "session_id": "s",
                "platform": "slack", "chat_name": "#launch", "chat_kind": "group", "synced": false
            }]
        }))
        .unwrap(),
    );
    let (changed, job) = index.set_sync("p1", "s", true, None);
    assert!(!changed && job.is_none());
    assert!(!index.session_link("p1", "s").unwrap().synced);
}

#[test]
fn slack_install_failure_and_session_index_sync_rollback_work_without_gpui() {
    let server = Arc::new(ScriptedChatServer {
        link_state: Mutex::new("pending".into()),
        link_failure: Mutex::new(None),
        fail_sync: Mutex::new(true),
    });
    let client = Client::new(server.clone());
    let now = 1_700_000_000_000i64;

    let mut chats = CloudChatsCore::new();
    let fx = chats.attach(Some(ChatsScope {
        key: "test\np1".into(),
        project: "p1".into(),
        client: client.clone(),
        fixture: true,
    }));
    drive(&mut chats, fx, now);
    assert!(chats.available() && chats.can_manage);

    // Slack install opens trusted OAuth URL and moves to Stage::Installing.
    chats.open_add();
    chats.choose(Platform::Slack);
    let fx = chats.slack_add();
    let out = drive(&mut chats, fx, now);
    assert_eq!(
        out.open_urls,
        vec!["https://slack.com/oauth/v2/authorize?client_id=1"]
    );
    assert_eq!(chats.flow.as_ref().unwrap().stage, Stage::Installing);

    // Backend marks OAuth link failed(taken) -> app activates & stops waiting.
    *server.link_state.lock().unwrap() = "failed".into();
    *server.link_failure.lock().unwrap() = Some("taken".into());
    let fx = chats.refresh();
    let poll = drive(&mut chats, fx, now + 3000);
    assert!(poll.activate_app);
    assert_eq!(
        chats.flow.as_ref().unwrap().stage,
        Stage::InstallFailed(SlackInstallFailure::Taken {
            team: Some("Acme".into())
        })
    );

    // ChatSessionIndexCore loads project sessions and rolls back optimistic sync on error.
    let mut index = ChatSessionIndexCore::new();
    let opened = index
        .refresh_session("p1", "old", "acct-1", client.clone())
        .unwrap();
    assert!(index.finish(opened.run()));
    let job = index
        .refresh_project("p1", "acct-1", client.clone())
        .unwrap();
    assert!(index.finish(job.run()));
    assert!(index.session_link("p1", "s-1").unwrap().synced);

    assert_eq!(
        index.session_link("p1", "old").unwrap().platform,
        Platform::Slack
    );
    assert_eq!(
        index.run_origins_for_project("p1")["host-run-42"]
            .asker_label
            .as_deref(),
        Some("Mia")
    );
    let (notify, job) = index.set_sync("p1", "s-1", false, Some(client));
    assert!(notify);
    assert!(!index.session_link("p1", "s-1").unwrap().synced);
    assert!(index.finish(job.unwrap().run()));
    // Rolled back to true after 500 error.
    assert!(index.session_link("p1", "s-1").unwrap().synced);
}

#[test]
fn each_app_has_its_own_number_of_steps() {
    let steps = |p, ready| AddFlow::new(p).steps(ready);
    assert_eq!(steps(Platform::Telegram, false), 2);
    assert_eq!(steps(Platform::Slack, false), 3);
    assert_eq!(steps(Platform::Slack, true), 2);
    assert_eq!(steps(Platform::Wecom, false), 3);
}
