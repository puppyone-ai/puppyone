use super::*;
use crate::cloud::auth::model::ApiRequest;
use crate::workspace::cloud::services::Transport;
use core::prelude::v1::test;
use gpui::TestAppContext;
use serde_json::{Value, json};
use std::sync::Mutex;

/// A Cloud whose answers the test sets: the list, and each link's state.
#[derive(Default)]
struct Server {
    connections: Mutex<Value>,
    link: Mutex<Value>,
    started: Mutex<Vec<Value>>,
    patches: Mutex<Vec<Value>>,
    /// Chat apps are switched off on this Cloud.
    off: Mutex<bool>,
    /// A Cloud from before chat apps: the route does not exist.
    missing: Mutex<bool>,
    /// Slack's channel list: an answer, or a status (404: an older Cloud).
    channels: Mutex<Option<Result<Value, Error>>>,
    bound: Mutex<Vec<Value>>,
    /// What binding answers instead of the chat.
    bind_refusal: Mutex<Option<Error>>,
}
impl Transport for Server {
    fn request(&self, request: ApiRequest) -> services::Result<Value> {
        let path = request.path.as_str();
        let body = request.body.clone().unwrap_or(Value::Null);
        if path.ends_with("/chat-apps") {
            if *self.missing.lock().unwrap() {
                return Err(Error::Status(404));
            }
            let platforms = if *self.off.lock().unwrap() {
                json!([])
            } else {
                json!(["telegram", "slack", "wecom"])
            };
            return Ok(json!({"can_manage": true, "platforms": platforms,
                    "conversations": [], "connections": self.connections.lock().unwrap().clone()}));
        }
        if path.ends_with("/links") {
            self.started.lock().unwrap().push(body.clone());
            let mut link = self.link.lock().unwrap().clone();
            link["state"] = "waiting".into();
            let started = match body["platform"].as_str() {
                Some("slack") if body.get("connection_id").is_none() => {
                    let mut install = link.clone();
                    install["purpose"] = "slack_install".into();
                    json!({"link": install,
                               "install_url": "https://slack.com/oauth/v2/authorize?x"})
                }
                Some("slack") => json!({"link": link, "invite": "/invite @PuppyOne"}),
                Some("wecom") => json!({"link": link, "code": "482731"}),
                _ => json!({"link": link, "links": {"group": "https://t.me/b?startgroup=x",
                                                        "dm": "https://t.me/b?start=x"}}),
            };
            return Ok(started);
        }
        if path.contains("/links/") {
            return Ok(self.link.lock().unwrap().clone());
        }
        if path.ends_with("/channels") {
            return self
                .channels
                .lock()
                .unwrap()
                .clone()
                .unwrap_or(Err(Error::Status(404)));
        }
        if path.ends_with("/conversations") && request.method == reqwest::Method::POST {
            self.bound.lock().unwrap().push(body.clone());
            if let Some(error) = self.bind_refusal.lock().unwrap().clone() {
                return Err(error);
            }
            return Ok(
                json!({"id": "c9", "platform": "slack", "chat_kind": "group",
                    "display_name": "#kyoto-trip", "state": "active", "enabled": true,
                    "owner_user_id": "u1", "who_can_ask": body["who_can_ask"],
                    "locale": body["locale"]}),
            );
        }
        if path.ends_with("/connections") {
            return Ok(
                json!({"id": "bot", "platform": "wecom", "display_name": "Bot",
                    "status": "pending"}),
            );
        }
        if request.method == reqwest::Method::PATCH {
            self.patches.lock().unwrap().push(body);
        }
        Ok(Value::Null)
    }
}
fn link(state: &str, platform: &str) -> Value {
    json!({"id": "l1", "purpose": "knock", "platform": platform, "state": state,
               "expires_at": "2026-11-25T12:10:00Z"})
}
fn setup(cx: &mut TestAppContext) -> (Arc<Server>, Entity<CloudChats>) {
    let server = Arc::new(Server::default());
    *server.connections.lock().unwrap() = json!([]);
    *server.link.lock().unwrap() = link("waiting", "telegram");
    let chats = cx.new(|_| CloudChats::new());
    let client = Client::new(server.clone());
    chats.update(cx, |c, cx| c.attach_client("p1", client, cx));
    cx.run_until_parked();
    (server, chats)
}
fn stage(chats: &Entity<CloudChats>, cx: &mut TestAppContext) -> Stage {
    chats.read_with(cx, |c, _| c.flow.as_ref().unwrap().stage.clone())
}
fn poll(chats: &Entity<CloudChats>, cx: &mut TestAppContext) {
    chats.update(cx, |c, cx| c.refresh(cx));
    cx.run_until_parked();
}

/// A Cloud with chat apps off, or without them, is not asked again every
/// ten seconds; once they are on, the ordinary pace resumes.
#[gpui::test]
fn a_cloud_without_chat_apps_is_not_polled(cx: &mut TestAppContext) {
    let (server, chats) = setup(cx);
    let state =
        |cx: &mut TestAppContext| chats.read_with(cx, |c, _| (c.poll.is_some(), c.available()));
    assert_eq!(state(cx), (true, true));
    *server.off.lock().unwrap() = true;
    poll(&chats, cx);
    assert_eq!(state(cx), (false, false));
    *server.off.lock().unwrap() = false;
    poll(&chats, cx);
    assert_eq!(state(cx), (true, true));
    *server.missing.lock().unwrap() = true;
    poll(&chats, cx);
    assert_eq!(state(cx), (false, false));
}

#[gpui::test]
fn a_telegram_wait_ends_on_the_knock_or_lapses(cx: &mut TestAppContext) {
    let (server, chats) = setup(cx);
    chats.update(cx, |c, cx| {
        c.open_add(cx);
        c.telegram_open(true, cx)
    });
    cx.run_until_parked();
    assert_eq!(stage(&chats, cx), Stage::Waiting);
    assert_eq!(
        server.started.lock().unwrap()[0],
        json!({"platform": "telegram"})
    );
    let mut knocked = link("knocked", "telegram");
    knocked["conversation"] = json!({"id": "c1", "platform": "telegram", "chat_kind": "group",
            "display_name": "Design team", "state": "asking", "enabled": true,
            "owner_user_id": "u1", "who_can_ask": "owner"});
    *server.link.lock().unwrap() = knocked;
    poll(&chats, cx);
    assert!(matches!(stage(&chats, cx), Stage::Knocked(c) if c.display_name == "Design team"));
    // A new wait that nobody answers in ten minutes lapses.
    chats.update(cx, |c, cx| c.add_another(cx));
    chats.update(cx, |c, cx| c.telegram_open(false, cx));
    cx.run_until_parked();
    *server.link.lock().unwrap() = link("expired", "telegram");
    poll(&chats, cx);
    assert_eq!(stage(&chats, cx), Stage::Lapsed);
}

fn acme_channels() -> Value {
    json!({"connection_id": "T1c", "workspace_name": "Acme", "complete": true,
               "missing_scopes": [],
               "channels": [
                   {"id": "C1", "name": "kyoto-trip", "private": false, "member": false,
                    "members": 8},
                   {"id": "C2", "name": "general", "private": false, "member": true,
                    "bound": {"here": false, "state": "active"}}]})
}

/// Slack, the first time: install in the browser, then the workspace's
/// channels; picking one puts the Agent in at once, in this language.
#[gpui::test]
fn slack_installs_once_then_a_channel_is_picked(cx: &mut TestAppContext) {
    let (server, chats) = setup(cx);
    *server.channels.lock().unwrap() = Some(Ok(acme_channels()));
    chats.update(cx, |c, cx| {
        c.open_add(cx);
        c.choose(Platform::Slack, cx);
        c.slack_add(cx)
    });
    cx.run_until_parked();
    assert_eq!(stage(&chats, cx), Stage::Installing);
    let mut done = link("done", "slack");
    done["connection"] = json!({"id": "T1c", "platform": "slack", "display_name": "Acme",
            "status": "active", "linked_me": true});
    *server.link.lock().unwrap() = done;
    poll(&chats, cx);
    cx.run_until_parked();
    assert_eq!(stage(&chats, cx), Stage::Pick);
    chats.read_with(cx, |c, _| {
        let flow = c.flow.as_ref().unwrap();
        let listed = flow.channels.as_ref().unwrap();
        assert_eq!(listed.workspace_name, "Acme");
        assert_eq!(listed.channels.len(), 2);
        assert_eq!(flow.who, WhoCanAsk::Members);
        // Only the install link: no invite wait in the workspace.
        assert_eq!(server.started.lock().unwrap().len(), 1);
    });
    chats.update(cx, |c, cx| {
        c.select_channel("C1", cx);
        c.pick_who(WhoCanAsk::Anyone, cx);
        c.bind(cx)
    });
    cx.run_until_parked();
    assert!(matches!(stage(&chats, cx), Stage::In(c) if c.display_name == "#kyoto-trip"));
    let bound = server.bound.lock().unwrap().clone();
    let locale =
        crate::workspace::cloud::chat_apps::chat_locale(&crate::localization::current_code());
    assert_eq!(
        bound,
        [
            json!({"platform": "slack", "connection_id": "T1c", "channel_id": "C1",
                    "who_can_ask": "anyone", "locale": locale})
        ]
    );
}

/// Each refusal to put it in a channel says its own thing; a channel
/// taken meanwhile reads as taken from then on.
#[gpui::test]
fn a_refused_channel_says_why(cx: &mut TestAppContext) {
    let (server, chats) = setup(cx);
    *server.connections.lock().unwrap() = json!([{"id": "T1c", "platform": "slack",
            "display_name": "Acme", "status": "active", "linked_me": true}]);
    *server.channels.lock().unwrap() = Some(Ok(acme_channels()));
    poll(&chats, cx);
    chats.update(cx, |c, cx| {
        c.open_add(cx);
        c.choose(Platform::Slack, cx)
    });
    cx.run_until_parked();
    assert_eq!(stage(&chats, cx), Stage::Pick);
    let refused = |code: &'static str, status: u16| Error::Detailed {
        status,
        code: Some(code),
        stage: None,
        retryable: None,
        request_id: None,
    };
    for (error, expected) in [
        (
            refused("chat_app_channel_private", 409),
            FlowError::ChannelPrivate,
        ),
        (
            refused("chat_app_reconnect_needed", 409),
            FlowError::SlackReconnect,
        ),
        (refused("chat_app_rate_limited", 429), FlowError::SlackBusy),
        (Error::Status(403), FlowError::NotManager),
        (
            refused("chat_app_channel_taken", 409),
            FlowError::ChannelTaken,
        ),
    ] {
        *server.bind_refusal.lock().unwrap() = Some(error);
        chats.update(cx, |c, cx| {
            c.select_channel("C1", cx);
            c.bind(cx)
        });
        cx.run_until_parked();
        chats.read_with(cx, |c, _| {
            let flow = c.flow.as_ref().unwrap();
            assert_eq!(
                (flow.stage.clone(), flow.error),
                (Stage::Pick, Some(expected))
            );
        });
    }
    chats.read_with(cx, |c, _| {
        let row = &c.flow.as_ref().unwrap().channels.as_ref().unwrap().channels[0];
        assert!(row.bound.as_ref().is_some_and(|b| !b.here));
    });
}

/// Reconnect is offered for every scope the Cloud requires; an older
/// Cloud that names none keeps the `files:read` rule.
#[gpui::test]
fn reconnect_follows_the_scopes_the_cloud_requires(cx: &mut TestAppContext) {
    let (_, chats) = setup(cx);
    let chat: Chat = serde_json::from_value(json!({"id": "c1", "platform": "slack",
            "chat_kind": "group", "display_name": "#a", "state": "active", "enabled": true,
            "owner_user_id": "u1", "who_can_ask": "members",
            "granted_scopes": ["files:read", "chat:write"]}))
    .unwrap();
    chats.update(cx, |c, _| {
        assert!(!c.needs_slack_reconnect(&chat));
        c.required_scopes.insert(
            Platform::Slack,
            vec!["files:read".into(), "channels:join".into()],
        );
        assert!(c.needs_slack_reconnect(&chat));
    });
}

/// An older Cloud (no channel list): after the install, the invite line.
#[gpui::test]
fn slack_installs_once_then_waits_for_the_channel(cx: &mut TestAppContext) {
    let (server, chats) = setup(cx);
    chats.update(cx, |c, cx| {
        c.open_add(cx);
        c.choose(Platform::Slack, cx);
        c.slack_add(cx)
    });
    cx.run_until_parked();
    assert_eq!(stage(&chats, cx), Stage::Installing);
    let mut done = link("done", "slack");
    done["connection"] = json!({"id": "T1c", "platform": "slack", "display_name": "Acme",
            "status": "active", "linked_me": true});
    *server.link.lock().unwrap() = done;
    poll(&chats, cx);
    cx.run_until_parked();
    assert_eq!(stage(&chats, cx), Stage::Waiting);
    let started = server.started.lock().unwrap().clone();
    assert_eq!(
        started[1],
        json!({"platform": "slack", "connection_id": "T1c"})
    );
    chats.read_with(cx, |c, _| {
        assert_eq!(
            c.flow
                .as_ref()
                .unwrap()
                .started
                .as_ref()
                .unwrap()
                .invite
                .as_deref(),
            Some("/invite @PuppyOne")
        )
    });
}

/// An older Cloud, with Slack already in the workspace: choosing Slack
/// shows the invite line straight away, no press before the line.
#[gpui::test]
fn slack_already_installed_shows_the_invite_line_at_once(cx: &mut TestAppContext) {
    let (server, chats) = setup(cx);
    *server.connections.lock().unwrap() = json!([{"id": "T1c", "platform": "slack",
            "display_name": "Acme", "status": "active", "linked_me": true}]);
    *server.link.lock().unwrap() = link("waiting", "slack");
    poll(&chats, cx);
    cx.run_until_parked();
    chats.update(cx, |c, cx| {
        c.open_add(cx);
        c.choose(Platform::Slack, cx)
    });
    cx.run_until_parked();
    assert_eq!(stage(&chats, cx), Stage::Waiting);
    chats.read_with(cx, |c, _| assert!(c.flow.as_ref().unwrap().legacy));
    let started = server.started.lock().unwrap().clone();
    assert_eq!(
        started.last().unwrap(),
        &json!({"platform": "slack", "connection_id": "T1c"})
    );
}

#[gpui::test]
fn wecom_shows_the_code_once_the_bot_connects_and_says_when_refused(cx: &mut TestAppContext) {
    let (server, chats) = setup(cx);
    chats.update(cx, |c, cx| {
        c.open_add(cx);
        c.choose(Platform::Wecom, cx);
        c.wecom_connect("bot".into(), "secret-placeholder".into(), cx)
    });
    cx.run_until_parked();
    assert_eq!(stage(&chats, cx), Stage::Connecting);
    *server.connections.lock().unwrap() =
        json!([{"id": "bot", "platform": "wecom", "display_name": "Bot", "status": "active"}]);
    *server.link.lock().unwrap() = link("waiting", "wecom");
    poll(&chats, cx);
    cx.run_until_parked();
    assert_eq!(stage(&chats, cx), Stage::Waiting);
    chats.read_with(cx, |c, _| {
        assert_eq!(
            c.flow
                .as_ref()
                .unwrap()
                .started
                .as_ref()
                .unwrap()
                .code
                .as_deref(),
            Some("482731")
        )
    });
    // Another try with a bot WeCom refuses goes back to the first step.
    chats.update(cx, |c, cx| {
        c.add_another(cx);
        c.wecom_connect("bad".into(), "secret-placeholder".into(), cx)
    });
    cx.run_until_parked();
    *server.connections.lock().unwrap() =
        json!([{"id": "bot", "platform": "wecom", "display_name": "Bot", "status": "failed"}]);
    poll(&chats, cx);
    chats.read_with(cx, |c, _| {
        let flow = c.flow.as_ref().unwrap();
        assert_eq!(
            (flow.stage.clone(), flow.error),
            (Stage::Add, Some(FlowError::WeComRejected))
        );
    });
}

/// One bot works in one place: when it connects somewhere else, the code
/// on screen is dead, so the flow goes back to connecting and says why.
#[gpui::test]
fn a_wecom_bot_taken_elsewhere_while_waiting_asks_to_connect_again(cx: &mut TestAppContext) {
    let (server, chats) = setup(cx);
    chats.update(cx, |c, cx| {
        c.open_add(cx);
        c.choose(Platform::Wecom, cx);
        c.wecom_connect("bot".into(), "secret-placeholder".into(), cx)
    });
    cx.run_until_parked();
    *server.connections.lock().unwrap() =
        json!([{"id": "bot", "platform": "wecom", "display_name": "Bot", "status": "active"}]);
    *server.link.lock().unwrap() = link("waiting", "wecom");
    poll(&chats, cx);
    cx.run_until_parked();
    assert_eq!(stage(&chats, cx), Stage::Waiting);
    *server.connections.lock().unwrap() =
        json!([{"id": "bot", "platform": "wecom", "display_name": "Bot", "status": "displaced"}]);
    poll(&chats, cx);
    chats.read_with(cx, |c, _| {
        let flow = c.flow.as_ref().unwrap();
        assert_eq!(
            (flow.stage.clone(), flow.error),
            (Stage::Add, Some(FlowError::WeComElsewhere))
        );
    });
}

#[gpui::test]
fn a_name_over_64_characters_is_not_sent(cx: &mut TestAppContext) {
    let (server, chats) = setup(cx);
    chats.update(cx, |c, cx| {
        let long = Change {
            display_name: Some("x".repeat(65)),
            ..Default::default()
        };
        c.change("c1", long, cx);
        let blank = Change {
            display_name: Some("  ".into()),
            ..Default::default()
        };
        c.change("c1", blank, cx);
    });
    cx.run_until_parked();
    assert!(server.patches.lock().unwrap().is_empty());
}

#[gpui::test]
fn another_project_or_account_starts_over(cx: &mut TestAppContext) {
    let (_, chats) = setup(cx);
    chats.update(cx, |c, cx| c.open_add(cx));
    let other = Client::new(Arc::new(Server::default()));
    chats.update(cx, |c, cx| c.attach_client("p2", other, cx));
    chats.read_with(cx, |c, _| assert!(c.flow.is_none() && c.chats.is_empty()));
}

#[gpui::test]
fn slack_install_failure_stops_waiting_and_renew_restarts_oauth(cx: &mut TestAppContext) {
    let cases = [
        (
            "taken",
            Some("Acme"),
            SlackInstallFailure::Taken {
                team: Some("Acme".into()),
            },
        ),
        (
            "cancelled",
            Some("Acme"),
            SlackInstallFailure::Cancelled {
                team: Some("Acme".into()),
            },
        ),
        ("expired", None, SlackInstallFailure::Expired),
        ("slack_error", None, SlackInstallFailure::SlackError),
    ];
    for (wire, team, expected) in cases {
        let (server, chats) = setup(cx);
        chats.update(cx, |c, cx| {
            c.open_add(cx);
            c.choose(Platform::Slack, cx);
            c.slack_add(cx);
        });
        cx.run_until_parked();
        assert_eq!(stage(&chats, cx), Stage::Installing);
        assert!(chats.read_with(cx, |c, _| c.flow.as_ref().unwrap().waiting()));

        let mut failed = link("failed", "slack");
        failed["purpose"] = "slack_install".into();
        failed["failure"] = wire.into();
        if let Some(team_name) = team {
            failed["failure_team"] = team_name.into();
        }
        *server.link.lock().unwrap() = failed;
        poll(&chats, cx);

        chats.read_with(cx, |c, _| {
            let flow = c.flow.as_ref().unwrap();
            assert_eq!(flow.stage, Stage::InstallFailed(expected.clone()));
            assert!(!flow.waiting());
            assert!(flow.error.is_none());
        });

        // Renew restarts a fresh OAuth install right away.
        chats.update(cx, |c, cx| c.renew(cx));
        cx.run_until_parked();
        assert_eq!(stage(&chats, cx), Stage::Installing);
        assert_eq!(server.started.lock().unwrap().len(), 2);
        assert_eq!(
            server.started.lock().unwrap()[1],
            json!({"platform": "slack"})
        );
    }
}
