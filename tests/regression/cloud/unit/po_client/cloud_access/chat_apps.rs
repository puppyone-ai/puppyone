use super::*;
use core::prelude::v1::test;
use std::sync::Mutex;

struct Recorded(Mutex<Vec<ApiRequest>>, Mutex<Vec<Value>>);
impl Transport for Recorded {
    fn request(&self, request: ApiRequest) -> Result<Value> {
        self.0.lock().unwrap().push(request);
        Ok(self.1.lock().unwrap().remove(0))
    }
}
fn chat() -> Value {
    json!({"id": "c1", "platform": "telegram", "chat_kind": "group",
               "display_name": "Design team", "state": "active", "enabled": true,
               "owner_user_id": "u1", "who_can_ask": "owner", "daily_limit_units": 60,
               "used_today_units": 60})
}

#[test]
fn requests_follow_the_contract() {
    let link = json!({"id": "l1", "purpose": "knock", "platform": "telegram",
                          "expires_at": "2026-11-25T12:10:00Z", "state": "waiting"});
    let transport = Arc::new(Recorded(
        Default::default(),
        Mutex::new(vec![
            json!({"can_manage": true, "conversations": [chat()], "platforms": ["telegram"]}),
            json!({"link": link, "links": {"group": "https://t.me/b?startgroup=x",
                                                "dm": "https://t.me/b?start=x"}}),
            chat(),
            chat(),
            json!({}),
        ]),
    ));
    let client = Client::new(transport.clone());
    let chats = client.chats("p1").unwrap();
    assert!(chats.can_manage && chats.conversations[0].limit_reached());
    let started = client.start("p1", Platform::Telegram, None).unwrap();
    assert_eq!(started.link.state, "waiting");
    client.decide("p1", "c1", true).unwrap();
    client
        .change(
            "p1",
            "c1",
            &Change {
                daily_limit_units: Some(None),
                display_name: Some(" Launch ".into()),
                ..Default::default()
            },
        )
        .unwrap();
    client.remove("p1", "c1").unwrap();
    let seen = transport.0.lock().unwrap();
    let calls: Vec<_> = seen
        .iter()
        .map(|r| (r.method.as_str().to_owned(), r.path.clone()))
        .collect();
    assert_eq!(
        calls,
        [
            ("GET", "/projects/p1/chat-apps"),
            ("POST", "/projects/p1/chat-apps/links"),
            ("POST", "/projects/p1/chat-apps/conversations/c1/decision"),
            ("PATCH", "/projects/p1/chat-apps/conversations/c1"),
            ("DELETE", "/projects/p1/chat-apps/conversations/c1"),
        ]
        .map(|(m, p)| (m.to_owned(), p.to_owned()))
    );
    assert_eq!(seen[1].body, Some(json!({"platform": "telegram"})));
    assert_eq!(seen[2].body, Some(json!({"decision": "allow"})));
    assert_eq!(
        seen[3].body,
        Some(json!({"daily_limit_units": null, "display_name": "Launch"}))
    );
}

#[test]
fn a_newer_cloud_does_not_break_the_list() {
    let mut later = chat();
    later["who_can_ask"] = json!("project");
    later["stopped_reason"] = json!("paused_by_admin");
    let mut other_app = chat();
    other_app["id"] = json!("c2");
    other_app["platform"] = json!("whatsapp");
    let chats: Chats = serde_json::from_value(json!({
        "conversations": [later, other_app],
        "connections": [{"id": "x1", "platform": "whatsapp", "display_name": "W",
                         "status": "active"}],
        "platforms": ["telegram", "whatsapp"],
        "mentions": {"telegram": "@PuppyOneBot", "whatsapp": "@P"},
        "required_scopes": {"slack": ["files:read"], "whatsapp": ["x"]},
    }))
    .unwrap();
    assert_eq!(chats.platforms, [Platform::Telegram]);
    assert_eq!(chats.conversations.len(), 1);
    let chat = &chats.conversations[0];
    assert_eq!(chat.who_can_ask, WhoCanAsk::Owner);
    assert_eq!(chat.stopped_reason, Some(Stopped::Other));
    assert!(chat.owner_known);
    assert!(chats.connections.is_empty());
    assert_eq!(chats.mentions.len(), 1);
    assert_eq!(chats.required_scopes.len(), 1);
}

#[test]
fn slack_channels_are_listed_and_one_is_bound() {
    let transport = Arc::new(Recorded(
        Default::default(),
        Mutex::new(vec![
            json!({"connection_id": "w1", "workspace_name": "Acme", "complete": true,
            "missing_scopes": ["channels:join"],
            "channels": [
                {"id": "C1", "name": "kyoto-trip", "private": false, "member": false,
                 "members": 8, "bound": null},
                {"id": "C2", "name": "general", "private": false, "member": true,
                 "members": null,
                 "bound": {"here": false, "state": "active", "removed": true,
                           "conversation_id": "x"}}
            ]}),
            {
                let mut c = chat();
                c["platform"] = json!("slack");
                c["who_can_ask"] = json!("members");
                c["locale"] = json!("zh");
                c
            },
        ]),
    ));
    let client = Client::new(transport.clone());
    let listed = client.channels("p1", "w1").unwrap();
    assert_eq!(listed.workspace_name, "Acme");
    assert_eq!(listed.channels[0].members, Some(8));
    assert!(
        listed.channels[1]
            .bound
            .as_ref()
            .is_some_and(|b| !b.here && b.removed)
    );
    assert_eq!(listed.missing_scopes, ["channels:join"]);
    let chat = client
        .bind("p1", "w1", "C1", WhoCanAsk::Members, "zh-Hans")
        .unwrap();
    assert_eq!(chat.who_can_ask, WhoCanAsk::Members);
    assert_eq!(chat.locale.as_deref(), Some("zh"));
    assert!(client.channels("p1", "../w").is_err());
    let seen = transport.0.lock().unwrap();
    assert_eq!(
        seen[0].path,
        "/projects/p1/chat-apps/connections/w1/channels"
    );
    assert_eq!(seen[1].path, "/projects/p1/chat-apps/conversations");
    assert_eq!(
        seen[1].body,
        Some(
            json!({"platform": "slack", "connection_id": "w1", "channel_id": "C1",
                        "who_can_ask": "members", "locale": "zh"})
        )
    );
}

#[test]
fn the_chat_language_is_chinese_or_english() {
    assert_eq!(chat_locale("zh-Hans"), "zh");
    assert_eq!(chat_locale("en"), "en");
    assert_eq!(chat_locale("ja"), "en");
    assert_eq!(
        Change {
            locale: Some("zh"),
            ..Default::default()
        }
        .body(),
        json!({"locale": "zh"})
    );
}

#[test]
fn identifiers_never_escape_their_path_segment() {
    let client = Client::new(Arc::new(Recorded(Default::default(), Default::default())));
    assert!(client.chats("../x").is_err());
    assert!(client.remove("p1", "a/b").is_err());
}

#[test]
fn sessions_and_set_sync_follow_the_contract() {
    let link = json!({
        "thread_id": "t1",
        "conversation_id": "c1",
        "session_id": "sess-1",
        "platform": "slack",
        "chat_name": "#launch",
        "chat_kind": "group",
        "synced": true,
        "muted": false,
        "active": true
    });
    let updated = json!({
        "thread_id": "t1",
        "conversation_id": "c1",
        "session_id": "sess-1",
        "platform": "slack",
        "chat_name": "#launch",
        "chat_kind": "group",
        "synced": false,
        "muted": false,
        "active": true
    });
    let transport = Arc::new(Recorded(
        Default::default(),
        Mutex::new(vec![
            json!({
                "can_manage": true,
                "sessions": [link, {"thread_id": "t2", "conversation_id": "c2", "session_id": "sess-2", "platform": "whatsapp", "chat_name": "W", "chat_kind": "group", "synced": true}],
                "runs": [{"run_id": "r1", "session_id": "sess-1", "platform": "slack", "asker_label": "Alex", "chat_name": "#launch"}]
            }),
            updated,
        ]),
    ));
    let client = Client::new(transport.clone());
    let listed = client.sessions("p1").unwrap();
    assert!(listed.can_manage);
    assert_eq!(listed.sessions.len(), 1);
    assert_eq!(listed.sessions[0].platform, Platform::Slack);
    assert!(listed.sessions[0].synced);
    assert_eq!(listed.runs.len(), 1);
    assert_eq!(listed.runs[0].asker_label.as_deref(), Some("Alex"));
    let toggled = client.set_sync("p1", "sess-1", false).unwrap();
    assert!(!toggled.synced);
    assert!(client.set_sync("p1", "../bad", false).is_err());
    let seen = transport.0.lock().unwrap();
    assert_eq!(seen[0].path, "/projects/p1/chat-apps/sessions");
    assert_eq!(seen[1].path, "/projects/p1/chat-apps/sessions/sess-1/sync");
    assert_eq!(seen[1].body, Some(json!({"synced": false})));
}

#[test]
fn only_the_apps_own_pages_are_opened() {
    assert!(trusted_link("https://t.me/PuppyOneBot?startgroup=abc"));
    assert!(trusted_link("https://slack.com/oauth/v2/authorize?x=1"));
    assert!(!trusted_link("http://t.me/x"));
    assert!(trusted_link(
        "http://127.0.0.1:9911/oauth/v2/authorize?state=x"
    ));
    assert!(!trusted_link("http://10.0.0.1/oauth"));
    assert!(!trusted_link("https://evil.example/t.me"));
}
