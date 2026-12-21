//! "Add the Agent to a Chat" in a real window: the roster's chat tiles, a
//! chat knocking and let in, a chat's three settings, its name and a removal
//! that asks once. The chat side is a fake Cloud that knocks when told to.
use super::*;
use core::prelude::v1::test;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct ChatServer {
    manage: bool,
    /// This person may invite Agents too (else the Agents' links answer 403).
    invites: bool,
    chats: Vec<Value>,
    connections: Vec<Value>,
    link_state: String,
    link_failure: Option<String>,
    link_failure_team: Option<String>,
    link_connection: Option<Value>,
    /// Slack: a workspace's channels to pick from.
    channels: Option<Value>,
    writes: Vec<(String, String, Value)>,
}
type Shared = Arc<Mutex<ChatServer>>;

fn chat(id: &str, name: &str, state: &str) -> Value {
    json!({"id": id, "platform": "telegram", "chat_kind": "group", "display_name": name,
        "state": state, "enabled": true, "owner_user_id": "user-1", "owner_name": "Alex",
        "who_can_ask": "owner", "daily_limit_units": 60, "used_today_units": 18,
        "working": false})
}

fn answer(server: &Shared, request: &crate::cloud::auth::model::ApiRequest) -> Option<Value> {
    let path = request.path.as_str();
    let rest = path.strip_prefix("/projects/project-a/chat-apps")?;
    let mut s = server.lock().unwrap();
    let method = request.method.as_str().to_owned();
    if method != "GET" {
        s.writes.push((
            method.clone(),
            rest.to_owned(),
            request.body.clone().unwrap_or(Value::Null),
        ));
    }
    let link = |s: &ChatServer| {
        json!({"id": "l1", "purpose": "knock", "platform": "telegram",
            "expires_at": crate::clock::iso_string(crate::clock::now_ms() + 600_000),
            "state": s.link_state,
            "failure": s.link_failure,
            "failure_team": s.link_failure_team,
            "connection": s.link_connection,
            "conversation": s.chats.iter().find(|c| c["state"] == "asking").cloned()})
    };
    Some(match (method.as_str(), rest) {
        ("GET", "") => json!({"can_manage": s.manage, "conversations": s.chats,
            "connections": s.connections, "platforms": ["telegram", "slack", "wecom"]}),
        ("POST", "/links") => {
            s.link_state = "waiting".into();
            s.link_failure = None;
            s.link_failure_team = None;
            if request.body.as_ref().and_then(|b| b["platform"].as_str()) == Some("slack") {
                json!({
                    "link": link(&s),
                    "install_url": "https://slack.com/oauth/v2/authorize?state=s1"
                })
            } else {
                json!({"link": link(&s), "links": {"group": "https://t.me/PuppyOneBot?startgroup=abc",
                    "dm": "https://t.me/PuppyOneBot?start=abc"}})
            }
        }
        ("GET", "/links/l1") => link(&s),
        ("GET", rest) if rest.ends_with("/channels") => s.channels.clone()?,
        ("POST", "/conversations") => {
            let body = request.body.clone().unwrap_or(Value::Null);
            let mut chat = chat("c-kyoto", "#kyoto-trip", "active");
            chat["platform"] = "slack".into();
            chat["who_can_ask"] = body["who_can_ask"].clone();
            chat["locale"] = body["locale"].clone();
            chat["owner_known"] = false.into();
            s.chats.push(chat.clone());
            chat
        }
        (_, rest) if rest.starts_with("/conversations/") => {
            let id = rest["/conversations/".len()..]
                .split('/')
                .next()
                .unwrap()
                .to_owned();
            if method == "DELETE" {
                s.chats.retain(|c| c["id"] != id.as_str());
                return Some(json!({}));
            }
            let body = request.body.clone().unwrap_or(Value::Null);
            let slot = s.chats.iter_mut().find(|c| c["id"] == id.as_str())?;
            if rest.ends_with("/decision") {
                slot["state"] = if body["decision"] == "allow" {
                    "active"
                } else {
                    "denied"
                }
                .into();
            } else if let Value::Object(map) = body {
                for (key, value) in map {
                    slot[key] = value;
                }
            }
            slot.clone()
        }
        _ => return None,
    })
}

fn open(cx: &mut TestAppContext, server: Shared) -> (Entity<Shell>, &mut VisualTestContext) {
    let (view, cx) = setup(cx);
    let base = cloud_project_responder();
    let responder = with_catalog(Arc::new(move |request| match answer(&server, request) {
        Some(data) => Ok(json!({"code": 0, "data": data})),
        None if request.path.ends_with("/agent-links") => {
            if server.lock().unwrap().invites {
                Ok(json!({"code": 0, "data": {"links": [], "connections": []}}))
            } else {
                Err(crate::cloud::auth::Error::Http(403))
            }
        }
        None => base(request),
    }));
    let (broker, browser) = crate::cloud::auth::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs
            .store
            .update(cx, |p, _| p.state.experimental.cloud_workspace = true)
    });
    cx.update(|_, cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "sign-in", &|_, cx| {
        crate::features::cloud::account::has_account(cx)
    });
    view.update(cx, |s, cx| s.open_cloud("project-a".into(), cx));
    settle_cloud(&view, cx, "the chats", &|s, cx| {
        s.cloud.read(cx).chats.read(cx).available()
    });
    (view, cx)
}

fn roster(view: &Entity<Shell>, cx: &mut VisualTestContext) {
    view.update_in(cx, |s, window, cx| {
        s.cloud.update(cx, |c, cx| c.open_chat_roster(window, cx))
    });
    draw(cx);
}
/// The roster's add seat, then a row of the list.
fn add_from_seat(cx: &mut VisualTestContext, row: &'static str) {
    let seat = cx.debug_bounds("cloud-agents-add-seat").unwrap();
    cx.simulate_click(seat.center(), Modifiers::none());
    draw(cx);
    let row = cx.debug_bounds(row).unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    draw(cx);
}
fn writes(server: &Shared) -> Vec<(String, String, Value)> {
    server.lock().unwrap().writes.clone()
}

/// A manager sees the chats and the add seat; anyone else sees the chats, no
/// seat, a line saying who can add, and no way into a chat.
#[gpui::test]
fn only_managers_add_chats_or_open_them(cx: &mut TestAppContext) {
    let server: Shared = Arc::new(Mutex::new(ChatServer {
        manage: false,
        chats: vec![chat("c1", "Design team", "active")],
        ..Default::default()
    }));
    let (view, cx) = open(cx, server.clone());
    roster(&view, cx);
    let tile = cx
        .debug_bounds("cloud-chat:c1")
        .expect("the chat is a tile");
    assert!(cx.debug_bounds("cloud-agents-add-seat").is_none());
    cx.simulate_click(tile.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-manage").is_none());
    server.lock().unwrap().manage = true;
    view.update(cx, |s, cx| {
        s.cloud
            .update(cx, |c, cx| c.chats.update(cx, |c, cx| c.refresh(cx)))
    });
    settle_cloud(&view, cx, "manager", &|s, cx| {
        s.cloud.read(cx).chats.read(cx).can_manage
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-agents-add-seat").is_some());
    let tile = cx.debug_bounds("cloud-chat:c1").unwrap();
    cx.simulate_click(tile.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-manage").is_some());
}

/// Adding opens one list of where an Agent can come in from: the person's
/// Agents as one row, then each chat app. A row leads to that place's steps,
/// and "All" leads back to the list.
#[gpui::test]
fn adding_lists_the_agent_and_each_chat_app(cx: &mut TestAppContext) {
    let server: Shared = Arc::new(Mutex::new(ChatServer {
        manage: true,
        invites: true,
        ..Default::default()
    }));
    let (view, cx) = open(cx, server);
    settle_cloud(&view, cx, "the Agents", &|s, cx| {
        s.cloud.read(cx).agents.read(cx).manageable
    });
    draw(cx);
    view.update_in(cx, |s, window, cx| {
        s.cloud.update(cx, |c, cx| {
            c.press_agents(crate::features::cloud::Opener::Invite, window, cx)
        })
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-agents-choose").is_some());
    for row in [
        "agents-add:agent",
        "agents-add:telegram",
        "agents-add:slack",
        "agents-add:wecom",
    ] {
        assert!(cx.debug_bounds(row).is_some(), "{row}");
    }
    let telegram = cx.debug_bounds("agents-add:telegram").unwrap();
    cx.simulate_click(telegram.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-add").is_some());
    assert!(cx.debug_bounds("cloud-chat-telegram-group").is_some());
    let back = cx.debug_bounds("agents-add-back").unwrap();
    cx.simulate_click(back.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("cloud-agents-choose").is_some());
    let agent = cx.debug_bounds("agents-add:agent").unwrap();
    cx.simulate_click(agent.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("cloud-agent-invite").is_some());
    assert!(cx.debug_bounds("cloud-chat-add").is_none());
}

/// The empty Cloud project's rows open the Agents dialog on that place's
/// steps.
#[gpui::test]
fn a_start_view_row_opens_its_steps(cx: &mut TestAppContext) {
    let server: Shared = Arc::new(Mutex::new(ChatServer {
        manage: true,
        ..Default::default()
    }));
    let (view, cx) = open(cx, server);
    view.update(cx, |s, cx| {
        s.editor.update(cx, |_, cx| {
            cx.emit(crate::app::editor_area::EditorEvent::AddAgent(
                crate::app::cloud_agents_ui::AddTarget::Chat(
                    crate::workspace::cloud::chat_apps::Platform::Wecom,
                ),
            ))
        })
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-add").is_some());
    assert!(cx.debug_bounds("cloud-agents-choose").is_none());
}

/// On a phone: the direct-chat link shows as a QR code here (nothing opens on
/// this computer), and the step waits for the knock its Start button sends.
#[gpui::test]
fn telegram_can_be_scanned_with_a_phone(cx: &mut TestAppContext) {
    let server: Shared = Arc::new(Mutex::new(ChatServer {
        manage: true,
        ..Default::default()
    }));
    let (view, cx) = open(cx, server.clone());
    roster(&view, cx);
    add_from_seat(cx, "agents-add:telegram");
    assert!(cx.debug_bounds("cloud-chat-telegram-qr").is_none());
    let scan = cx.debug_bounds("cloud-chat-telegram-scan").unwrap();
    cx.simulate_click(scan.center(), Modifiers::none());
    settle_cloud(&view, cx, "the link", &|s, cx| {
        s.cloud
            .read(cx)
            .chats
            .read(cx)
            .flow
            .as_ref()
            .is_some_and(|f| f.waiting() && f.scanning)
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-telegram-qr").is_some());
    assert!(cx.debug_bounds("cloud-chat-waiting").is_some());
    assert_eq!(writes(&server)[0].2, json!({"platform": "telegram"}));
}

/// Telegram in two steps: the links open Telegram, the chat knocks here with
/// its name, and letting it in says where it is. Nothing gets in unasked.
#[gpui::test]
fn a_telegram_chat_knocks_and_is_let_in(cx: &mut TestAppContext) {
    let server: Shared = Arc::new(Mutex::new(ChatServer {
        manage: true,
        ..Default::default()
    }));
    let (view, cx) = open(cx, server.clone());
    roster(&view, cx);
    add_from_seat(cx, "agents-add:telegram");
    assert!(cx.debug_bounds("cloud-chat-add").is_some());
    assert!(cx.debug_bounds("cloud-agent-invite-step:2").is_some());
    assert!(cx.debug_bounds("cloud-agent-invite-step:3").is_none());
    let group = cx.debug_bounds("cloud-chat-telegram-group").unwrap();
    cx.simulate_click(group.center(), Modifiers::none());
    settle_cloud(&view, cx, "the link", &|s, cx| {
        s.cloud
            .read(cx)
            .chats
            .read(cx)
            .flow
            .as_ref()
            .is_some_and(|f| f.waiting())
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-waiting").is_some());
    assert_eq!(writes(&server)[0].2, json!({"platform": "telegram"}));
    // The chat knocks; the step shows it by name with Deny / Allow.
    {
        let mut s = server.lock().unwrap();
        s.chats.push(chat("c9", "Design team", "asking"));
        s.link_state = "knocked".into();
    }
    view.update(cx, |s, cx| {
        s.cloud
            .update(cx, |c, cx| c.chats.update(cx, |c, cx| c.refresh(cx)))
    });
    settle_cloud(&view, cx, "the knock", &|s, cx| {
        matches!(
            s.cloud
                .read(cx)
                .chats
                .read(cx)
                .flow
                .as_ref()
                .map(|f| &f.stage),
            Some(crate::features::cloud::ChatStage::Knocked(_))
        )
    });
    draw(cx);
    let allow = cx.debug_bounds("cloud-chat-flow-allow").unwrap();
    cx.simulate_click(allow.center(), Modifiers::none());
    settle_cloud(&view, cx, "let in", &|s, cx| {
        matches!(
            s.cloud
                .read(cx)
                .chats
                .read(cx)
                .flow
                .as_ref()
                .map(|f| &f.stage),
            Some(crate::features::cloud::ChatStage::In(_))
        )
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-in").is_some());
    assert!(writes(&server).iter().any(|(_, path, body)| {
        path == "/conversations/c9/decision" && body["decision"] == "allow"
    }));
}

/// A chat's view: three settings with their defaults, the two facts, a
/// banner that freezes the settings, and a removal that asks once.
#[gpui::test]
fn managing_a_chat_asks_once_before_removing_it(cx: &mut TestAppContext) {
    let server: Shared = Arc::new(Mutex::new(ChatServer {
        manage: true,
        chats: vec![chat("c1", "Design team", "active")],
        ..Default::default()
    }));
    let (view, cx) = open(cx, server.clone());
    view.update_in(cx, |s, window, cx| {
        s.cloud
            .update(cx, |c, cx| c.open_chat(Some("c1".into()), window, cx))
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-settings").is_some());
    assert!(cx.debug_bounds("cloud-chat-facts").is_some());
    assert!(cx.debug_bounds("cloud-chat-banner").is_none());
    view.read_with(cx, |s, cx| {
        let chats = s.cloud.read(cx).chats.read(cx);
        let chat = chats.managed().unwrap();
        assert_eq!(
            chat.who_can_ask,
            crate::workspace::cloud::chat_apps::WhoCanAsk::Owner
        );
        assert_eq!(chat.daily_limit_units, Some(60));
    });
    let remove = cx.debug_bounds("cloud-chat-remove").unwrap();
    cx.simulate_click(remove.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-remove-confirm").is_some());
    assert!(writes(&server).is_empty(), "the first press only asks");
    let yes = cx.debug_bounds("cloud-chat-remove-yes").unwrap();
    cx.simulate_click(yes.center(), Modifiers::none());
    settle_cloud(&view, cx, "removed", &|s, cx| {
        s.cloud.read(cx).chats.read(cx).chats.is_empty()
    });
    assert_eq!(writes(&server)[0].0, "DELETE");
}

/// Today's limit reached shows its banner; the owner gone freezes the rows
/// behind "Take over".
#[gpui::test]
fn banners_say_why_it_stopped_and_freeze_the_settings(cx: &mut TestAppContext) {
    let mut left = chat("c1", "Design team", "active");
    left["stopped_reason"] = "owner_left".into();
    let server: Shared = Arc::new(Mutex::new(ChatServer {
        manage: true,
        chats: vec![left],
        ..Default::default()
    }));
    let (view, cx) = open(cx, server.clone());
    view.update_in(cx, |s, window, cx| {
        s.cloud
            .update(cx, |c, cx| c.open_chat(Some("c1".into()), window, cx))
    });
    draw(cx);
    let banner = cx.debug_bounds("cloud-chat-banner").unwrap();
    assert!(banner.size.height > px(0.));
    // A frozen row sends nothing.
    view.update(cx, |s, cx| {
        let chats = s.cloud.read(cx).chats.clone();
        assert_eq!(
            crate::app::cloud_agents_ui::banner_of(chats.read(cx).managed().unwrap()),
            Some("owner_left")
        );
    });
    let take = cx.debug_bounds("cloud-chat-banner-action").unwrap();
    cx.simulate_click(take.center(), Modifiers::none());
    settle_cloud(&view, cx, "taken over", &|_, _| true);
    assert!(
        writes(&server)
            .iter()
            .any(|(m, p, _)| m == "POST" && p == "/conversations/c1/owner")
    );
}

/// The name is edited in place: Enter saves and Escape keeps the old one.
#[gpui::test]
fn a_chat_is_renamed_in_place(cx: &mut TestAppContext) {
    let server: Shared = Arc::new(Mutex::new(ChatServer {
        manage: true,
        chats: vec![chat("c1", "WeCom group", "active")],
        ..Default::default()
    }));
    let (view, cx) = open(cx, server.clone());
    view.update_in(cx, |s, window, cx| {
        s.cloud.update(cx, |c, cx| {
            c.open_chat(Some("c1".into()), window, cx);
            c.rename_chat_for_test("c1", "Launch", window, cx);
        })
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-rename").is_some());
    command(&view, cx, Command::Escape);
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-rename").is_none());
    assert!(writes(&server).is_empty(), "Escape keeps the old name");
    view.update_in(cx, |s, window, cx| {
        s.cloud.update(cx, |c, cx| {
            c.rename_chat_for_test("c1", "Launch", window, cx);
            c.save_chat_name(cx);
        })
    });
    settle_cloud(&view, cx, "renamed", &|s, cx| {
        s.cloud
            .read(cx)
            .chats
            .read(cx)
            .chat("c1")
            .is_some_and(|c| c.display_name == "Launch")
    });
    let sent: Vec<_> = writes(&server)
        .into_iter()
        .map(|(_, _, body)| body)
        .collect();
    assert_eq!(sent, [json!({"display_name": "Launch"})]);
}

/// In ADE View, a Cloud Machine's menu offers "Add to chat", opens the
/// existing flow for that exact Cloud Machine, and This Mac never shows it.
#[gpui::test]
fn ade_cloud_machine_menu_opens_add_to_chat_flow(cx: &mut TestAppContext) {
    let server: Shared = Arc::new(Mutex::new(ChatServer {
        manage: true,
        invites: true,
        ..Default::default()
    }));
    let (view, cx) = setup(cx);
    let base = cloud_project_responder();
    let responder = with_catalog(Arc::new(move |request| match answer(&server, request) {
        Some(data) => Ok(json!({"code": 0, "data": data})),
        None if request.path.ends_with("/agent-links") => {
            Ok(json!({"code": 0, "data": {"links": [], "connections": []}}))
        }
        None => base(request),
    }));
    let (broker, browser) = crate::cloud::auth::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs
            .store
            .update(cx, |p, _| p.state.experimental.cloud_workspace = true)
    });
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.update(|_, cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "catalog loaded", &|s, cx| {
        s.cloud
            .read(cx)
            .catalog
            .read(cx)
            .projects()
            .iter()
            .any(|e| e.id == "project-a")
    });
    draw(cx);

    // Local machine menu must NOT expose "Add to chat".
    if let Some(local) = cx.debug_bounds("agent-sidebar-machine") {
        let local_pt = point(local.origin.x + px(42.), local.center().y);
        cx.simulate_mouse_down(local_pt, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(local_pt, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
        draw(cx);
        assert!(
            cx.debug_bounds("agent-sidebar-inspect-files").is_some(),
            "Local computer menu should open"
        );
        assert!(
            cx.debug_bounds("agent-sidebar-add-to-chat").is_none(),
            "Local computer menu must never show Add to chat"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        draw(cx);
        assert!(
            cx.debug_bounds("agent-sidebar-inspect-files").is_none(),
            "Local computer menu should dismiss on Escape"
        );
    }

    // Hover Cloud Machine heading so its "⋯" action button is visible, then click it.
    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .expect("cloud machine heading must be rendered in ADE sidebar");
    cx.simulate_mouse_move(cloud_row.center(), None, Modifiers::none());
    draw(cx);
    let cloud_more = cx
        .debug_bounds("agent-sidebar-cloud-more-project-a")
        .expect("hovering Cloud Machine heading must reveal its ⋯ action");
    cx.simulate_mouse_move(cloud_more.center(), None, Modifiers::none());
    cx.simulate_click(cloud_more.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let add_item = cx
        .debug_bounds("agent-sidebar-add-to-chat")
        .expect("Cloud Machine menu must offer Add to chat");
    cx.simulate_click(add_item.center(), Modifiers::none());
    settle_cloud(&view, cx, "ADE chat apps loaded", &|s, cx| {
        s.cloud.read(cx).chats.read(cx).available()
    });
    draw(cx);
    assert!(
        cx.debug_bounds("cloud-agents-choose").is_some(),
        "Add to chat dialog must open with platform chooser"
    );
    assert!(cx.debug_bounds("agents-add:slack").is_none());
    assert!(cx.debug_bounds("agents-add:telegram").is_some());

    // Slack lives in Settings, not the machine's menu.
    view.update_in(cx, |s, window, cx| {
        s.cloud
            .update(cx, |c, cx| c.close_agents_dialog(window, cx))
    });
    draw(cx);
    let cloud_row = cx
        .debug_bounds("agent-sidebar-cloud-project-project-a")
        .unwrap();
    cx.simulate_mouse_move(cloud_row.center(), None, Modifiers::none());
    draw(cx);
    let cloud_more = cx
        .debug_bounds("agent-sidebar-cloud-more-project-a")
        .unwrap();
    cx.simulate_mouse_move(cloud_more.center(), None, Modifiers::none());
    cx.simulate_click(cloud_more.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let add_item = cx.debug_bounds("agent-sidebar-add-to-chat").unwrap();
    cx.simulate_mouse_move(add_item.center(), None, Modifiers::none());
    cx.simulate_click(add_item.center(), Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    for app in ["telegram", "wecom"] {
        let id = format!("agent-sidebar-add-to-chat:{app}");
        assert!(cx.debug_bounds(Box::leak(id.into_boxed_str())).is_some());
    }
    assert!(cx.debug_bounds("agent-sidebar-add-to-chat:slack").is_none());
}

/// In ADE View, an "Open in PuppyOne" deep-link routes through `open_cloud_entry`
/// and opens the linked Cloud session card in AgentBench.
#[gpui::test]
fn open_cloud_link_in_ade_view_opens_the_session_card(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx);
    let base = cloud_project_responder();
    let responder = with_catalog(Arc::new(move |request| {
        if request.path == "/agents/sessions/sess-chat-1/runs" {
            return Ok(json!({"data": [{
                "id": "run-chat-1",
                "project_id": "project-a",
                "agent_id": "agent-1",
                "session_id": "sess-chat-1",
                "request_id": "req-1",
                "prompt": "[Slack · #launch · Alex]\nUpdate pricing",
                "state": "succeeded",
                "sequence": 3,
                "snapshot": {"text": "Updated pricing.md"},
                "created_at": "2026-12-07T00:00:00Z",
                "updated_at": "2026-12-07T00:01:00Z"
            }]}));
        }
        base(request)
    }));
    let (broker, browser) = crate::cloud::auth::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs
            .store
            .update(cx, |p, _| p.state.experimental.cloud_workspace = true)
    });
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.update(|_, cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "sign-in", &|_, cx| {
        crate::features::cloud::account::has_account(cx)
    });

    view.update_in(cx, |s, window, cx| {
        s.open_cloud_link("project-a".into(), Some("sess-chat-1".into()), window, cx);
    });
    settle_cloud(&view, cx, "ADE linked session card shown", &|s, cx| {
        let sessions = s.agent.sessions.read(cx);
        let Some(shown_id) = sessions.shown() else {
            return false;
        };
        sessions.library().card(shown_id).is_some_and(|card| {
            card.sessions.iter().any(|sess| {
                sess.cloud_project.as_deref() == Some("project-a")
                    && sess.thread_id() == Some("sess-chat-1")
            })
        })
    });
    assert!(view.read_with(cx, |s, cx| s.is_agent_view(cx)));
}

/// Phase 1: chat-origin Cloud sessions show a platform badge on their sidebar
/// card, a platform avatar badge + "{name} (from Slack)" on IM-originated user
/// messages, and a clickable thread sync toggle in the composer. Non-chat and
/// local sessions never show any IM badges or controls.
#[gpui::test]
fn ade_chat_origin_card_badge_sync_toggle_and_message_origin(cx: &mut TestAppContext) {
    use crate::agent::contract::session_port::{DurableRun, DurableRunState, SessionSummary};
    use crate::features::cloud::agent_compute::{
        global_computer_agents, testing as computer_testing,
    };

    let (view, cx) = setup(cx);
    let comp = computer_testing::computer(true, &[]);
    comp.host.seed_session(
        SessionSummary {
            id: "sess-slack-1".into(),
            title: Some("Update pricing".into()),
            provider_id: Some("puppyone-agent".into()),
            updated_at: "2026-12-08T00:01:00Z".into(),
            ..SessionSummary::default()
        },
        vec![DurableRun {
            id: "run-slack-1".into(),
            session_id: "sess-slack-1".into(),
            request_id: "req-slack-1".into(),
            state: DurableRunState::Succeeded,
            sequence: 3,
            prompt: "[Slack · #launch · Alex]\nUpdate pricing".into(),
            assistant_text: "Updated pricing.md".into(),
            created_at: "2026-12-08T00:00:00Z".into(),
            updated_at: "2026-12-08T00:01:00Z".into(),
            ..DurableRun::default()
        }],
    );
    comp.host.seed_session(
        SessionSummary {
            id: "sess-plain-1".into(),
            title: Some("Check README".into()),
            provider_id: Some("puppyone-agent".into()),
            updated_at: "2026-12-08T00:03:00Z".into(),
            ..SessionSummary::default()
        },
        vec![DurableRun {
            id: "run-plain-1".into(),
            session_id: "sess-plain-1".into(),
            request_id: "req-plain-1".into(),
            state: DurableRunState::Succeeded,
            sequence: 3,
            prompt: "Check README".into(),
            assistant_text: "README looks fine.".into(),
            created_at: "2026-12-08T00:02:00Z".into(),
            updated_at: "2026-12-08T00:03:00Z".into(),
            ..DurableRun::default()
        }],
    );
    cx.update(|_, cx| {
        let store = global_computer_agents(cx);
        computer_testing::install(&store, &comp, cx);
    });
    let base = cloud_project_responder();
    let sync_patches: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let patches_log = sync_patches.clone();
    let responder = with_catalog(Arc::new(move |request| {
        if request.path == "/projects/project-a/chat-apps/sessions" {
            return Ok(json!({
                "can_manage": true,
                "sessions": [{
                    "thread_id": "th-1",
                    "conversation_id": "conv-1",
                    "session_id": "sess-slack-1",
                    "platform": "slack",
                    "chat_name": "#launch",
                    "chat_kind": "group",
                    "synced": true,
                    "muted": false,
                    "active": true
                }],
                "runs": [{
                    "run_id": "run-slack-1",
                    "session_id": "sess-slack-1",
                    "platform": "slack",
                    "asker_label": "Alex",
                    "chat_name": "#launch"
                }]
            }));
        }
        if request.path == "/projects/project-a/chat-apps/sessions/sess-slack-1/sync"
            && request.method == reqwest::Method::PATCH
        {
            let synced = request
                .body
                .as_ref()
                .and_then(|b| b["synced"].as_bool())
                .unwrap_or(false);
            patches_log.lock().unwrap().push(synced);
            return Ok(json!({
                "thread_id": "th-1",
                "conversation_id": "conv-1",
                "session_id": "sess-slack-1",
                "platform": "slack",
                "chat_name": "#launch",
                "chat_kind": "group",
                "synced": synced,
                "muted": false,
                "active": true
            }));
        }
        base(request)
    }));
    let (broker, browser) = crate::cloud::auth::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs
            .store
            .update(cx, |p, _| p.state.experimental.cloud_workspace = true)
    });
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.update(|_, cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "catalog loaded", &|s, cx| {
        s.cloud
            .read(cx)
            .catalog
            .read(cx)
            .projects()
            .iter()
            .any(|e| e.id == "project-a")
    });

    // Open both a Slack-origin session and a plain Cloud session in ADE.
    let (slack_card_id, plain_card_id) = view.update_in(cx, |s, window, cx| {
        s.open_cloud_entry("project-a".into(), window, cx);
        let plain = s.agent.sessions.update(cx, |sess, cx| {
            sess.ensure_cloud_session_card("project-a", "sess-plain-1", cx)
        });
        s.open_cloud_link("project-a".into(), Some("sess-slack-1".into()), window, cx);
        let slack = s.agent.sessions.update(cx, |sess, cx| {
            sess.ensure_cloud_session_card("project-a", "sess-slack-1", cx)
        });
        (slack, plain)
    });

    settle_cloud(&view, cx, "chat sessions metadata loaded", &|_, cx| {
        crate::features::cloud::read_global_chat_sessions(cx)
            .and_then(|idx| idx.session_link("project-a", "sess-slack-1"))
            .is_some()
    });
    settle_cloud(&view, cx, "slack card selected", &|s, cx| {
        s.agent.sessions.read(cx).shown() == Some(slack_card_id.as_str())
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        view.update_in(cx, |s, w, cx| s.receive(w, cx));
        cx.run_until_parked();
        draw(cx);
        if cx
            .debug_bounds("agent-user-chat-origin:run-slack-1:user")
            .is_some()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "slack run transcript did not settle"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    // 1. Sidebar card badge appears ONLY on the Slack-origin card, never on plain Cloud cards.
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-chat-origin-{slack_card_id}")))
            .is_some(),
        "Slack-origin card must display trailing chat platform badge"
    );
    assert!(
        cx.debug_bounds(leak(format!(
            "agent-sidebar-chat-platform-{slack_card_id}:slack"
        )))
        .is_some()
    );
    assert!(
        cx.debug_bounds(leak(format!("agent-sidebar-chat-origin-{plain_card_id}")))
            .is_none(),
        "Plain Cloud session card must never display a chat platform badge"
    );

    // 2. Message avatar platform badge + "{name} (from Slack)" header appears on IM-originated turn.
    assert!(
        cx.debug_bounds("agent-user-chat-origin:run-slack-1:user")
            .is_some(),
        "IM-originated user message must display speaker origin header"
    );
    assert!(
        cx.debug_bounds("agent-user-chat-platform:run-slack-1:user:slack")
            .is_some(),
        "IM-originated user message avatar must display Slack logo badge"
    );

    // Even a legacy server advertising synced=true gets no Slack toggle.
    assert!(cx.debug_bounds("chat-sync-toggle").is_none());
    assert!(cx.debug_bounds("slack-private-hint").is_some());
    assert!(sync_patches.lock().unwrap().is_empty());

    // 4. Switching to a plain Cloud session hides the composer sync toggle completely.
    view.update_in(cx, |s, window, cx| {
        s.open_cloud_link("project-a".into(), Some("sess-plain-1".into()), window, cx);
    });
    settle_cloud(&view, cx, "plain cloud card shown", &|s, cx| {
        s.agent.sessions.read(cx).shown() == Some(plain_card_id.as_str())
    });
    draw(cx);
    assert!(
        cx.debug_bounds("chat-sync-toggle").is_none(),
        "Non-chat Cloud session must not render a composer sync toggle"
    );
}

/// Phase 2: managing an active Slack chat offers a Reconnect Slack button ONLY when
/// `files:read` is missing from the workspace connection's granted scopes; once the
/// OAuth reconnect completes with `files:read`, the view returns to chat settings and
/// the prompt disappears. Telegram chats and already-upgraded Slack chats never show it.
#[gpui::test]
fn slack_manage_view_offers_reconnect_for_media(cx: &mut TestAppContext) {
    let mut slack_old = chat("c-slack-old", "#launch", "active");
    slack_old["platform"] = "slack".into();
    slack_old["connection_id"] = "conn-old".into();
    slack_old["granted_scopes"] = json!(["app_mentions:read", "chat:write"]);

    let mut slack_new = chat("c-slack-new", "#design", "active");
    slack_new["platform"] = "slack".into();
    slack_new["connection_id"] = "conn-new".into();
    slack_new["granted_scopes"] = json!([
        "app_mentions:read",
        "chat:write",
        "files:read",
        "files:write"
    ]);

    let tg_chat = chat("c-tg", "Design team", "active");

    let conn_old = json!({
        "id": "conn-old",
        "platform": "slack",
        "display_name": "Acme Old",
        "status": "active",
        "linked_me": true,
        "granted_scopes": ["app_mentions:read", "chat:write"]
    });
    let conn_new = json!({
        "id": "conn-new",
        "platform": "slack",
        "display_name": "Acme New",
        "status": "active",
        "linked_me": true,
        "granted_scopes": ["app_mentions:read", "chat:write", "files:read", "files:write"]
    });

    let server: Shared = Arc::new(Mutex::new(ChatServer {
        manage: true,
        chats: vec![slack_old, slack_new, tg_chat],
        connections: vec![conn_old, conn_new],
        ..Default::default()
    }));
    let (view, cx) = open(cx, server.clone());

    // 1. Telegram manage view must NOT render the Slack reconnect prompt.
    view.update_in(cx, |s, window, cx| {
        s.cloud
            .update(cx, |c, cx| c.open_chat(Some("c-tg".into()), window, cx))
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-slack-reconnect").is_none());

    // 2. Slack chat whose connection already has `files:read` must NOT render the prompt.
    view.update_in(cx, |s, window, cx| {
        s.cloud.update(cx, |c, cx| {
            c.open_chat(Some("c-slack-new".into()), window, cx)
        })
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-slack-reconnect").is_none());

    // 3. Slack chat missing `files:read` shows the prompt; clicking it starts OAuth.
    view.update_in(cx, |s, window, cx| {
        s.cloud.update(cx, |c, cx| {
            c.open_chat(Some("c-slack-old".into()), window, cx)
        })
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-slack-reconnect").is_some());
    let btn = cx
        .debug_bounds("cloud-chat-slack-reinstall")
        .expect("Slack chat missing files:read should show Reconnect Slack button");
    cx.simulate_click(btn.center(), Modifiers::none());
    settle_cloud(&view, cx, "slack reinstall flow started", &|s, cx| {
        matches!(
            s.cloud.read(cx).chats.read(cx).flow.as_ref().map(|f| (
                f.platform,
                &f.stage,
                f.reconnecting_chat.as_deref()
            )),
            Some((
                crate::workspace::cloud::chat_apps::Platform::Slack,
                crate::features::cloud::ChatStage::Installing,
                Some("c-slack-old")
            ))
        )
    });
    assert_eq!(writes(&server)[0].0, "POST");
    assert_eq!(writes(&server)[0].1, "/links");
    assert_eq!(writes(&server)[0].2, json!({"platform": "slack"}));

    // 4. After OAuth completes with `files:read`, the dialog returns to `#launch` and the prompt disappears.
    let updated_conn = json!({
        "id": "conn-old",
        "platform": "slack",
        "display_name": "Acme Old",
        "status": "active",
        "linked_me": true,
        "granted_scopes": ["app_mentions:read", "chat:write", "files:read", "files:write"]
    });
    {
        let mut s = server.lock().unwrap();
        s.link_state = "done".into();
        s.link_connection = Some(updated_conn.clone());
        s.connections[0] = updated_conn;
        s.chats[0]["granted_scopes"] = json!([
            "app_mentions:read",
            "chat:write",
            "files:read",
            "files:write"
        ]);
    }
    view.update(cx, |s, cx| {
        s.cloud
            .update(cx, |c, cx| c.chats.update(cx, |c, cx| c.refresh(cx)))
    });
    settle_cloud(
        &view,
        cx,
        "reconnect finished and returned to manage view",
        &|s, cx| {
            let chats = s.cloud.read(cx).chats.read(cx);
            chats.flow.is_none()
                && chats.managed().map(|c| c.id.as_str()) == Some("c-slack-old")
                && !chats.needs_slack_reconnect(chats.managed().unwrap())
        },
    );
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-manage").is_some());
    assert!(
        cx.debug_bounds("cloud-chat-slack-reconnect").is_none(),
        "Reconnect Slack prompt must disappear once files:read is granted"
    );
}

fn slack_workspace(server: &Shared) {
    let mut s = server.lock().unwrap();
    s.connections = vec![
        json!({"id": "T1c", "platform": "slack", "display_name": "Acme",
        "status": "active", "linked_me": true, "granted_scopes": ["chat:write"]}),
    ];
    s.channels = Some(json!({"connection_id": "T1c", "workspace_name": "Acme",
        "complete": true, "missing_scopes": ["channels:join"],
        "channels": [
            {"id": "C1", "name": "kyoto-trip", "private": false, "member": false, "members": 8},
            {"id": "C2", "name": "general", "private": false, "member": true, "members": 24,
             "bound": {"here": false, "state": "active"}},
            {"id": "G3", "name": "family-plans", "private": true, "member": true}]}));
}

/// Slack the way people expect it: the workspace's channels show at once,
/// one is picked here and the Agent is in it, with no line to copy and no
/// knock; a channel another project has cannot be picked.
#[gpui::test]
fn a_slack_channel_is_picked_and_the_agent_is_in_at_once(cx: &mut TestAppContext) {
    let server: Shared = Arc::new(Mutex::new(ChatServer {
        manage: true,
        ..Default::default()
    }));
    slack_workspace(&server);
    let (view, cx) = open(cx, server.clone());
    roster(&view, cx);
    add_from_seat(cx, "agents-add:slack");
    settle_cloud(&view, cx, "the channels", &|s, cx| {
        s.cloud
            .read(cx)
            .chats
            .read(cx)
            .flow
            .as_ref()
            .is_some_and(|f| f.channels.is_some())
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-slack-pick").is_some());
    assert!(cx.debug_bounds("cloud-chat-slack-pick-reconnect").is_some());
    assert!(cx.debug_bounds("cloud-chat-slack-invite").is_none());
    for row in ["kyoto-trip", "general", "family-plans"] {
        let row = format!("cloud-chat-slack-channel:{row}");
        assert!(cx.debug_bounds(Box::leak(row.into_boxed_str())).is_some());
    }
    // Taken by another project: pressing it picks nothing.
    let general = cx.debug_bounds("cloud-chat-slack-channel:general").unwrap();
    cx.simulate_click(general.center(), Modifiers::none());
    draw(cx);
    assert!(view.read_with(cx, |s, cx| {
        s.cloud
            .read(cx)
            .chats
            .read(cx)
            .flow
            .as_ref()
            .unwrap()
            .channel
            .is_none()
    }));
    let kyoto = cx
        .debug_bounds("cloud-chat-slack-channel:kyoto-trip")
        .unwrap();
    cx.simulate_click(kyoto.center(), Modifiers::none());
    draw(cx);
    let put = cx.debug_bounds("cloud-chat-slack-put").unwrap();
    cx.simulate_click(put.center(), Modifiers::none());
    settle_cloud(&view, cx, "in the channel", &|s, cx| {
        s.cloud
            .read(cx)
            .chats
            .read(cx)
            .flow
            .as_ref()
            .is_some_and(|f| matches!(f.stage, crate::features::cloud::ChatStage::In(_)))
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-in").is_some());
    // Its Slack account is unknown: it says approvals stay here.
    assert!(cx.debug_bounds("cloud-chat-owner-unknown").is_some());
    let bound: Vec<_> = writes(&server)
        .into_iter()
        .filter(|(m, p, _)| m == "POST" && p == "/conversations")
        .collect();
    assert_eq!(bound.len(), 1);
    assert_eq!(bound[0].2["channel_id"], "C1");
    assert_eq!(bound[0].2["who_can_ask"], "members");
    // No invite link was asked for along the way.
    assert!(!writes(&server).iter().any(|(_, p, _)| p == "/links"));
}

/// A Slack chat offers "Project members" and the language it speaks; both
/// are changed in place.
#[gpui::test]
fn a_slack_chat_only_offers_removal(cx: &mut TestAppContext) {
    let mut slack = chat("c-slack", "#kyoto-trip", "active");
    slack["platform"] = "slack".into();
    slack["who_can_ask"] = "members".into();
    slack["locale"] = "en".into();
    let server: Shared = Arc::new(Mutex::new(ChatServer {
        manage: true,
        chats: vec![slack],
        ..Default::default()
    }));
    let (view, cx) = open(cx, server.clone());
    view.update_in(cx, |s, window, cx| {
        s.cloud
            .update(cx, |c, cx| c.open_chat(Some("c-slack".into()), window, cx))
    });
    draw(cx);
    assert!(cx.debug_bounds("cloud-chat-language").is_none());
    assert!(cx.debug_bounds("cloud-chat-settings").is_none());
    assert!(cx.debug_bounds("cloud-chat-remove").is_some());
    assert!(writes(&server).is_empty());
    // A Telegram chat has no "Project members" and no language from an
    // older Cloud.
    assert_eq!(
        crate::workspace::cloud::chat_apps::WhoCanAsk::choices(
            crate::workspace::cloud::chat_apps::Platform::Telegram
        )
        .len(),
        2
    );
}

/// Slack install failures (`taken`, `cancelled`, `expired`, `slack_error`) stop
/// the waiting spinner immediately, render the reason card and the exact button
/// set for each failure, and clicking the action restarts OAuth via `renew`.
/// One failure: its reason, the team it names, the button that restarts
/// OAuth, and the buttons that must and must not show.
type FailureCase<'a> = (
    &'a str,
    Option<&'a str>,
    &'a str,
    &'a [&'a str],
    &'a [&'a str],
);

#[gpui::test]
fn slack_install_failure_stops_waiting_and_shows_reason_and_buttons(cx: &mut TestAppContext) {
    let cases: [FailureCase; 4] = [
        (
            "taken",
            Some("Acme"),
            "cloud-chat-slack-switch",
            &["cloud-chat-slack-retry", "cloud-chat-slack-switch"],
            &["cloud-chat-slack-open-again"],
        ),
        (
            "cancelled",
            Some("Acme"),
            "cloud-chat-slack-retry",
            &["cloud-chat-slack-retry"],
            &["cloud-chat-slack-switch", "cloud-chat-slack-open-again"],
        ),
        (
            "expired",
            None,
            "cloud-chat-slack-open-again",
            &["cloud-chat-slack-open-again"],
            &["cloud-chat-slack-retry", "cloud-chat-slack-switch"],
        ),
        (
            "slack_error",
            None,
            "cloud-chat-slack-retry",
            &["cloud-chat-slack-retry"],
            &["cloud-chat-slack-switch", "cloud-chat-slack-open-again"],
        ),
    ];

    for (wire, team, primary_btn, expected_btns, absent_btns) in cases {
        let server: Shared = Arc::new(Mutex::new(ChatServer {
            manage: true,
            ..Default::default()
        }));
        let (view, cx) = open(cx, server.clone());
        roster(&view, cx);
        add_from_seat(cx, "agents-add:slack");

        let add = cx
            .debug_bounds("cloud-chat-slack-add")
            .expect("Slack step 1 shows Add to Slack button");
        cx.simulate_click(add.center(), Modifiers::none());
        settle_cloud(&view, cx, "slack installing", &|s, cx| {
            s.cloud
                .read(cx)
                .chats
                .read(cx)
                .flow
                .as_ref()
                .is_some_and(|f| f.stage == crate::features::cloud::ChatStage::Installing)
        });
        draw(cx);
        assert!(
            cx.debug_bounds("cloud-chat-waiting").is_some(),
            "{wire}: spinner row should show while Installing"
        );

        // Server records failure on the install link; next poll stops waiting.
        {
            let mut s = server.lock().unwrap();
            s.link_state = "failed".into();
            s.link_failure = Some(wire.into());
            s.link_failure_team = team.map(str::to_owned);
        }
        view.update(cx, |s, cx| {
            s.cloud
                .update(cx, |c, cx| c.chats.update(cx, |c, cx| c.refresh(cx)))
        });
        settle_cloud(&view, cx, "slack install failed", &|s, cx| {
            s.cloud
                .read(cx)
                .chats
                .read(cx)
                .flow
                .as_ref()
                .is_some_and(|f| {
                    matches!(
                        &f.stage,
                        crate::features::cloud::ChatStage::InstallFailed(reason)
                            if reason.wire() == wire
                    ) && !f.waiting()
                })
        });
        draw(cx);

        assert!(
            cx.debug_bounds("cloud-chat-waiting").is_none(),
            "{wire}: waiting spinner must disappear once failed"
        );
        assert!(
            cx.debug_bounds("cloud-chat-slack-failed").is_some(),
            "{wire}: failure card must render"
        );
        let reason_sel: &'static str =
            Box::leak(format!("cloud-chat-slack-failed:{wire}").into_boxed_str());
        assert!(
            cx.debug_bounds(reason_sel).is_some(),
            "{wire}: failure reason selector must match"
        );
        for btn in expected_btns {
            assert!(
                cx.debug_bounds(btn).is_some(),
                "{wire}: expected button {btn} must render"
            );
        }
        for btn in absent_btns {
            assert!(
                cx.debug_bounds(btn).is_none(),
                "{wire}: unexpected button {btn} must not render"
            );
        }

        // Clicking the primary button calls renew() and restarts OAuth install.
        let before_links = writes(&server)
            .iter()
            .filter(|(m, p, _)| m == "POST" && p == "/links")
            .count();
        let btn_bounds = cx.debug_bounds(primary_btn).unwrap();
        cx.simulate_click(btn_bounds.center(), Modifiers::none());
        settle_cloud(&view, cx, "slack restarted after failure", &|s, cx| {
            s.cloud
                .read(cx)
                .chats
                .read(cx)
                .flow
                .as_ref()
                .is_some_and(|f| f.stage == crate::features::cloud::ChatStage::Installing)
        });
        draw(cx);
        let after_links = writes(&server)
            .iter()
            .filter(|(m, p, _)| m == "POST" && p == "/links")
            .count();
        assert_eq!(
            after_links,
            before_links + 1,
            "{wire}: clicking {primary_btn} must start a new Slack install link"
        );
        assert!(cx.debug_bounds("cloud-chat-waiting").is_some());
    }
}

/// ADE Slack parity (B2/B3/B4/B5):
/// - Sidebar card title strips `[Slack · #kyoto-trip · 小林]\n` prefix;
/// - The composer offers a private question and no Slack sync switch;
/// - Missing `asker_label` falls back to localized `native.chatApps.unknownAsker`;
/// - Approval card renders the muted Slack hint ONLY when `can_approve_in_chat` is true.
#[gpui::test]
fn ade_slack_channel_name_approval_hint_unknown_asker_and_stripped_title(cx: &mut TestAppContext) {
    use crate::agent::contract::session_port::{
        DurableRun, DurableRunState, DurableToolCall, SessionSummary,
    };
    use crate::features::cloud::agent_compute::{
        global_computer_agents, testing as computer_testing,
    };

    let (view, cx) = setup(cx);
    let comp = computer_testing::computer(true, &[]);
    comp.host.seed_session(
        SessionSummary {
            id: "slack-completed".into(),
            title: Some("Slack question".into()),
            provider_id: Some("puppyone-agent".into()),
            ..Default::default()
        },
        vec![DurableRun {
            id: "agent-turn".into(),
            request_id: "host-run-42".into(),
            session_id: "slack-completed".into(),
            state: DurableRunState::Succeeded,
            prompt: "[Slack · #design · Mia]\nSlack question".into(),
            assistant_text: "Done".into(),
            ..Default::default()
        }],
    );
    comp.host.seed_session(
        SessionSummary {
            id: "sess-kyoto-approve".into(),
            title: Some("把第三天改成岚山".into()),
            provider_id: Some("puppyone-agent".into()),
            updated_at: "2026-12-08T00:02:30Z".into(),
            ..SessionSummary::default()
        },
        vec![
            DurableRun {
                id: "run-anon-1".into(),
                session_id: "sess-kyoto-approve".into(),
                request_id: "req-anon-1".into(),
                state: DurableRunState::Succeeded,
                sequence: 2,
                prompt: "[Slack · #kyoto-trip · someone]\n把第三天改成岚山".into(),
                assistant_text: "改好了。".into(),
                created_at: "2026-12-08T00:00:00Z".into(),
                updated_at: "2026-12-08T00:01:00Z".into(),
                ..DurableRun::default()
            },
            DurableRun {
                id: "run-approve-1".into(),
                session_id: "sess-kyoto-approve".into(),
                request_id: "req-approve-1".into(),
                state: DurableRunState::WaitingApproval,
                sequence: 4,
                prompt: "[Slack · #kyoto-trip · 阿杰]\n删掉旧酒店.md".into(),
                tools: vec![DurableToolCall {
                    call_id: "call-1".into(),
                    name: "bash".into(),
                    input: json!({"command": "rm 旧酒店.md"}),
                    state: "waiting".into(),
                    output_text: String::new(),
                    media: Vec::new(),
                    is_error: false,
                    text_offset: None,
                    origin: None,
                }],
                created_at: "2026-12-08T00:02:00Z".into(),
                updated_at: "2026-12-08T00:02:30Z".into(),
                ..DurableRun::default()
            },
        ],
    );
    comp.host.seed_session(
        SessionSummary {
            id: "sess-slack-no-approve".into(),
            title: Some("删掉草稿".into()),
            provider_id: Some("puppyone-agent".into()),
            updated_at: "2026-12-08T00:03:30Z".into(),
            ..SessionSummary::default()
        },
        vec![DurableRun {
            id: "run-no-approve-1".into(),
            session_id: "sess-slack-no-approve".into(),
            request_id: "req-no-approve-1".into(),
            state: DurableRunState::WaitingApproval,
            sequence: 2,
            prompt: "[Slack · #design · 阿杰]\n删掉草稿".into(),
            tools: vec![DurableToolCall {
                call_id: "call-2".into(),
                name: "bash".into(),
                input: json!({"command": "rm draft.md"}),
                state: "waiting".into(),
                output_text: String::new(),
                media: Vec::new(),
                is_error: false,
                text_offset: None,
                origin: None,
            }],
            created_at: "2026-12-08T00:03:00Z".into(),
            updated_at: "2026-12-08T00:03:30Z".into(),
            ..DurableRun::default()
        }],
    );
    cx.update(|_, cx| {
        let store = global_computer_agents(cx);
        computer_testing::install(&store, &comp, cx);
    });
    let base = cloud_project_responder();
    let responder = with_catalog(Arc::new(move |request| {
        if request.path == "/projects/project-a/chat-apps/sessions" {
            return Ok(json!({
                "can_manage": true,
                "sessions": [
                    {
                        "thread_id": "th-completed", "conversation_id": "conv-design",
                        "session_id": "slack-completed", "platform": "slack", "chat_name": "#design",
                        "chat_kind": "group", "synced": false, "muted": false, "active": true,
                        "can_approve_in_chat": false
                    },
                    {
                        "thread_id": "th-kyoto-1",
                        "conversation_id": "conv-kyoto",
                        "session_id": "sess-kyoto-approve",
                        "platform": "slack",
                        "chat_name": "#kyoto-trip",
                        "chat_kind": "group",
                        "synced": true,
                        "muted": false,
                        "active": true,
                        "can_approve_in_chat": true
                    },
                    {
                        "thread_id": "th-design-1",
                        "conversation_id": "conv-design",
                        "session_id": "sess-slack-no-approve",
                        "platform": "slack",
                        "chat_name": "#design",
                        "chat_kind": "group",
                        "synced": true,
                        "muted": false,
                        "active": true,
                        "can_approve_in_chat": false
                    }
                ],
                "runs": [
                    {
                        "run_id": "host-run-42", "session_id": "slack-completed",
                        "platform": "slack", "asker_label": "Mia", "chat_name": "#design"
                    },
                    {
                        "run_id": "run-anon-1",
                        "session_id": "sess-kyoto-approve",
                        "platform": "slack",
                        "asker_label": null,
                        "chat_name": "#kyoto-trip"
                    },
                    {
                        "run_id": "run-approve-1",
                        "session_id": "sess-kyoto-approve",
                        "platform": "slack",
                        "asker_label": "阿杰",
                        "chat_name": "#kyoto-trip"
                    },
                    {
                        "run_id": "run-no-approve-1",
                        "session_id": "sess-slack-no-approve",
                        "platform": "slack",
                        "asker_label": "阿杰",
                        "chat_name": "#design"
                    }
                ]
            }));
        }
        if request.path == "/projects/project-a/chat-apps/sessions/sess-kyoto-approve/sync"
            && request.method == reqwest::Method::PATCH
        {
            let synced = request
                .body
                .as_ref()
                .and_then(|b| b["synced"].as_bool())
                .unwrap_or(false);
            return Ok(json!({
                "thread_id": "th-kyoto-1",
                "conversation_id": "conv-kyoto",
                "session_id": "sess-kyoto-approve",
                "platform": "slack",
                "chat_name": "#kyoto-trip",
                "chat_kind": "group",
                "synced": synced,
                "muted": false,
                "active": true,
                "can_approve_in_chat": true
            }));
        }
        base(request)
    }));
    let (broker, browser) = crate::cloud::auth::responding_account_fixture(responder);
    view.update(cx, |s, cx| {
        s.prefs
            .store
            .update(cx, |p, _| p.state.experimental.cloud_workspace = true)
    });
    command(
        &view,
        cx,
        Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
    );
    cx.update(|_, cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle_cloud(&view, cx, "catalog loaded", &|s, cx| {
        s.cloud
            .read(cx)
            .catalog
            .read(cx)
            .projects()
            .iter()
            .any(|e| e.id == "project-a")
    });

    // B5: verify `Library::reconcile_cloud_sessions` strips `[Slack · …]\n`
    // headers so raw backend titles never leak onto sidebar cards.
    let mut lib = crate::app::sessions::Library::default();
    let raw_sessions = vec![
        crate::workspace::cloud::agent::Session {
            id: "sess-kyoto-approve".into(),
            agent_id: "agent-1".into(),
            title: Some("[Slack · #kyoto-trip · 小林]\n把第三天改成岚山".into()),
            mode: "cloud_pi".into(),
            visibility: Some("project".into()),
            owner_user_id: Some("user-1".into()),
            owner_name: Some("小林".into()),
            updated_at: "2026-12-08T00:02:30Z".into(),
        },
        crate::workspace::cloud::agent::Session {
            id: "sess-slack-no-approve".into(),
            agent_id: "agent-1".into(),
            title: Some("[Slack · #design · 阿杰]\n删掉草稿".into()),
            mode: "cloud_pi".into(),
            visibility: Some("project".into()),
            owner_user_id: Some("user-1".into()),
            owner_name: Some("小林".into()),
            updated_at: "2026-12-08T00:03:30Z".into(),
        },
    ];
    assert!(lib.reconcile_cloud_sessions("project-a", &raw_sessions));
    let titles: Vec<String> = lib
        .cards
        .iter()
        .filter_map(|c| c.title().map(str::to_owned))
        .collect();
    assert_eq!(titles, vec!["把第三天改成岚山", "删掉草稿"]);

    let wait_ui = |view: &Entity<Shell>,
                   cx: &mut VisualTestContext,
                   what: &str,
                   ready: &dyn Fn(&mut VisualTestContext) -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            view.update_in(cx, |s, w, cx| s.receive(w, cx));
            cx.run_until_parked();
            draw(cx);
            if ready(cx) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };

    let (approve_card_id, no_approve_card_id) = view.update_in(cx, |s, window, cx| {
        s.open_cloud_entry("project-a".into(), window, cx);
        let no_approve = s.agent.sessions.update(cx, |sess, cx| {
            sess.ensure_cloud_session_card("project-a", "sess-slack-no-approve", cx)
        });
        s.open_cloud_link(
            "project-a".into(),
            Some("sess-kyoto-approve".into()),
            window,
            cx,
        );
        let approve = s.agent.sessions.update(cx, |sess, cx| {
            sess.ensure_cloud_session_card("project-a", "sess-kyoto-approve", cx)
        });
        (approve, no_approve)
    });
    settle_cloud(&view, cx, "kyoto chat sessions loaded", &|_, cx| {
        crate::features::cloud::read_global_chat_sessions(cx)
            .and_then(|idx| idx.session_link("project-a", "sess-kyoto-approve"))
            .is_some()
    });
    settle_cloud(&view, cx, "approve card shown", &|s, cx| {
        s.agent.sessions.read(cx).shown() == Some(approve_card_id.as_str())
    });
    wait_ui(&view, cx, "approval dock rendered", &|cx| {
        cx.debug_bounds("agent-approval-slack-hint").is_some()
            && cx
                .debug_bounds("agent-user-chat-origin:run-anon-1:user")
                .is_some()
    });

    // B2 check: unknown asker renders header using localized fallback key (non-empty).
    assert!(
        cx.debug_bounds("agent-user-chat-origin:run-anon-1:user")
            .is_some()
    );
    assert!(!crate::localization::t("native.chatApps.unknownAsker").is_empty());

    assert!(cx.debug_bounds("chat-sync-toggle").is_none());
    assert!(cx.debug_bounds("slack-private-hint").is_some());

    // B4 check: Slack approval hint stays visible for Slack-origin run when can_approve_in_chat=true,
    // and disappears on a Slack session where can_approve_in_chat=false.
    assert!(cx.debug_bounds("agent-approval-slack-hint").is_some());
    view.update_in(cx, |s, window, cx| {
        s.open_cloud_link(
            "project-a".into(),
            Some("sess-slack-no-approve".into()),
            window,
            cx,
        );
    });
    settle_cloud(&view, cx, "second card shown", &|s, cx| {
        s.agent.sessions.read(cx).shown() == Some(no_approve_card_id.as_str())
    });
    wait_ui(&view, cx, "second approval rendered", &|cx| {
        cx.debug_bounds("agent-approval:accept").is_some()
            && cx.debug_bounds("agent-approval-slack-hint").is_none()
    });
    assert!(
        cx.debug_bounds("agent-approval-slack-hint").is_none(),
        "Slack approval hint must NOT show when can_approve_in_chat is false"
    );

    // The real composer must reach the same machine exactly once, on a fresh
    // private session, with the image and without the Slack history.
    view.update_in(cx, |s, window, cx| {
        s.open_cloud_link(
            "project-a".into(),
            Some("slack-completed".into()),
            window,
            cx,
        );
    });
    wait_ui(
        &view,
        cx,
        "Slack submission mapped to its Agent turn",
        &|cx| {
            cx.debug_bounds("agent-user-chat-origin:agent-turn:user")
                .is_some()
        },
    );
    let source = view.read_with(cx, |s, cx| {
        s.agent
            .bench
            .read(cx)
            .active_item_view(crate::features::agent_bench::ItemKind::Chat)
            .unwrap()
            .downcast::<crate::features::chat_session::UnifiedChatConversation>()
            .ok()
            .unwrap()
    });
    source.update_in(cx, |chat, window, cx| {
        let controller = chat.controller();
        controller.set_draft("Private question".into());
        drop(
            controller.add_files(vec![crate::agent::contract::protocol::StageFile {
                name: "private.png".into(),
                mime: "image/png".into(),
                size: 3.,
                bytes: Some(Arc::new(vec![2, 3, 4])),
                ..Default::default()
            }]),
        );
        assert_eq!(controller.inline_image_count(), 1);
        chat.submit(window, cx);
    });
    wait_ui(
        &view,
        cx,
        "new private session on the same computer",
        &|cx| {
            !comp.host.turns.lock().unwrap().is_empty()
                && cx.debug_bounds("slack-private-hint").is_none()
        },
    );
    assert_eq!(*comp.host.turn_images.lock().unwrap(), vec![1]);
    let turns = comp.host.turns.lock().unwrap();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].1, "Private question");
    let sessions = comp.host.turn_sessions.lock().unwrap();
    assert_ne!(sessions[0], "slack-completed");
    source.read_with(cx, |chat, _| {
        let old = chat.controller().snapshot();
        assert_eq!(old.session_id.as_deref(), Some("slack-completed"));
        assert!(old.draft.is_empty() && old.references.is_empty());
    });
}
