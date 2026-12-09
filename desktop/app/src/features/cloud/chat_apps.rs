//! GPUI shell for Telegram, Slack and WeCom chat integrations (`CloudChats`)
//! and the multi-project chat-session index (`ChatSessionIndex`), delegating
//! all state transitions and job descriptions to
//! `po_session::features::cloud::chat_apps_store`.
#[cfg(test)]
use crate::workspace::cloud::{chat_apps::Chat, services::Error};
use crate::{
    features::cloud::account,
    workspace::cloud::{
        chat_apps::{Change, ChatSessions, Client, Platform, SessionLink, WhoCanAsk},
        services,
    },
};
use gpui::*;
#[allow(unused_imports)]
pub use po_session::features::cloud::chat_apps_store::{
    AddFlow, ChatSessionIndexCore, ChatsEffects, ChatsScope, CloudChatsCore, FlowError, NAME_MAX,
    PollEffect, REFRESH, SlackInstallFailure, Stage, WAIT, WAITING_REFRESH,
};
use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
    time::Duration,
};

pub struct CloudChats {
    core: CloudChatsCore,
    poll: Option<Task<()>>,
    ticker: Option<Task<()>>,
}

impl Deref for CloudChats {
    type Target = CloudChatsCore;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl DerefMut for CloudChats {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}

impl CloudChats {
    pub fn new() -> Self {
        Self {
            core: CloudChatsCore::new(),
            poll: None,
            ticker: None,
        }
    }

    fn drive(&mut self, fx: ChatsEffects, cx: &mut Context<Self>) {
        if fx.activate_app {
            cx.activate(true);
        }
        for url in fx.open_urls {
            cx.open_url(&url);
        }
        if let Some((project, platforms)) = fx.set_index_platforms {
            global_sessions(cx).update(cx, |idx, cx| idx.set_platforms(&project, platforms, cx));
        }
        if let Some((project, data)) = fx.store_project_sessions {
            global_sessions(cx).update(cx, |idx, cx| idx.store_project(&project, data, cx));
        }
        if let Some((project, link)) = fx.upsert_project_session {
            global_sessions(cx).update(cx, |idx, cx| idx.upsert_session(&project, link, cx));
        }
        if let Some(poll) = fx.poll {
            match poll {
                PollEffect::Stop => self.poll = None,
                PollEffect::Reschedule(interval) => self.schedule_poll(interval, cx),
                PollEffect::ResumeIfStopped(interval) => {
                    if self.poll.is_none() {
                        self.schedule_poll(interval, cx);
                    }
                }
            }
        }
        if fx.sync_ticker {
            self.sync_ticker(cx);
        }
        for job in fx.jobs {
            let task = cx.background_spawn(async move { job.run() });
            cx.spawn(async move |this, cx| {
                let done = task.await;
                let _ = this.update(cx, |s, cx| {
                    let fx = s.core.finish(done, crate::clock::now_ms());
                    s.drive(fx, cx);
                });
            })
            .detach();
        }
        if fx.notify {
            cx.notify();
        }
    }

    fn schedule_poll(&mut self, interval: Duration, cx: &mut Context<Self>) {
        self.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                let alive = this.update(cx, |s, cx| {
                    if s.core.is_visible() {
                        s.refresh(cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        }));
    }

    fn sync_ticker(&mut self, cx: &mut Context<Self>) {
        if !self.core.needs_ticker() {
            self.ticker = None;
            return;
        }
        if self.ticker.is_none() {
            self.ticker = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this
                        .update(cx, |s, cx| {
                            let fx = s.core.expire(crate::clock::now_ms());
                            s.drive(fx, cx);
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
    }

    pub fn sync(&mut self, project: Option<&str>, dialog_open: bool, cx: &mut Context<Self>) {
        if self.core.is_fixture() {
            self.set_dialog_open(dialog_open, cx);
            return;
        }
        let target = project.and_then(|project| {
            let (broker, binding) = account::broker_and_binding(cx)?;
            let key = format!(
                "{}\n{}\n{}\n{project}",
                binding.environment.api(),
                binding.user,
                binding.epoch
            );
            Some((key, project.to_owned(), broker, binding))
        });
        let key = target.as_ref().map(|t| t.0.clone());
        if key.as_deref() != self.core.scope_key() {
            let scope = target.map(|(key, project, broker, binding)| ChatsScope {
                key,
                project,
                fixture: false,
                client: Client::new(Arc::new(services::BrokerTransport {
                    broker,
                    binding,
                    cancel: Default::default(),
                })),
            });
            let fx = self.core.attach(scope);
            self.drive(fx, cx);
        }
        self.set_dialog_open(dialog_open, cx);
    }

    #[cfg(any(test, feature = "dev-capture"))]
    pub fn attach_client(&mut self, project: &str, client: Client, cx: &mut Context<Self>) {
        let fx = self.core.attach(Some(ChatsScope {
            key: format!("fixture\n{project}"),
            project: project.into(),
            client,
            fixture: true,
        }));
        self.drive(fx, cx);
    }

    fn set_dialog_open(&mut self, open: bool, cx: &mut Context<Self>) {
        let fx = self.core.set_dialog_open(open);
        self.drive(fx, cx);
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        let fx = self.core.set_visible(visible);
        self.drive(fx, cx);
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.refresh();
        self.drive(fx, cx);
    }

    pub fn open_add(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.open_add();
        self.drive(fx, cx);
    }

    pub fn close_add(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.close_add();
        self.drive(fx, cx);
    }

    pub fn choose(&mut self, platform: Platform, cx: &mut Context<Self>) {
        let fx = self.core.choose(platform);
        self.drive(fx, cx);
    }

    pub fn reinstall_slack(&mut self, chat_id: &str, cx: &mut Context<Self>) {
        let fx = self.core.reinstall_slack(chat_id);
        self.drive(fx, cx);
    }

    pub fn telegram_open(&mut self, group: bool, cx: &mut Context<Self>) {
        let fx = self.core.telegram_open(group);
        self.drive(fx, cx);
    }

    pub fn telegram_scan(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.telegram_scan();
        self.drive(fx, cx);
    }

    pub fn slack_add(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.slack_add();
        self.drive(fx, cx);
    }

    pub fn slack_install(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.slack_install();
        self.drive(fx, cx);
    }

    pub fn slack_switch(&mut self, connection: &str, cx: &mut Context<Self>) {
        let fx = self.core.slack_switch(connection);
        self.drive(fx, cx);
    }

    pub fn pick(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.pick();
        self.drive(fx, cx);
    }

    pub fn select_channel(&mut self, channel: &str, cx: &mut Context<Self>) {
        let fx = self.core.select_channel(channel);
        self.drive(fx, cx);
    }

    pub fn pick_who(&mut self, who: WhoCanAsk, cx: &mut Context<Self>) {
        let fx = self.core.pick_who(who);
        self.drive(fx, cx);
    }

    pub fn bind(&mut self, cx: &mut Context<Self>) {
        let fx = self
            .core
            .bind(crate::localization::current_code().to_owned());
        self.drive(fx, cx);
    }

    pub fn wecom_connect(&mut self, bot_id: String, secret: String, cx: &mut Context<Self>) {
        let fx = self.core.wecom_connect(bot_id, secret);
        self.drive(fx, cx);
    }

    pub fn wecom_use_bot(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.wecom_use_bot();
        self.drive(fx, cx);
    }

    pub fn renew(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.renew();
        self.drive(fx, cx);
    }

    #[cfg(feature = "dev-capture")]
    pub fn capture_slack_fail(&mut self, reason: SlackInstallFailure, cx: &mut Context<Self>) {
        let fx = self.core.capture_slack_fail(reason);
        self.drive(fx, cx);
    }

    pub fn add_another(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.add_another();
        self.drive(fx, cx);
    }

    pub fn decide(&mut self, chat: &str, allow: bool, cx: &mut Context<Self>) {
        let fx = self.core.decide(chat, allow);
        self.drive(fx, cx);
    }

    pub fn manage(&mut self, chat: Option<String>, cx: &mut Context<Self>) {
        let fx = self.core.manage(chat);
        self.drive(fx, cx);
    }

    pub fn change(&mut self, chat: &str, change: Change, cx: &mut Context<Self>) {
        let fx = self.core.change(chat, change);
        self.drive(fx, cx);
    }

    pub fn set_who_can_ask(&mut self, chat: &str, who: WhoCanAsk, cx: &mut Context<Self>) {
        let fx = self.core.set_who_can_ask(chat, who);
        self.drive(fx, cx);
    }

    pub fn take_over(&mut self, chat: &str, cx: &mut Context<Self>) {
        let fx = self.core.take_over(chat);
        self.drive(fx, cx);
    }

    pub fn confirm_remove(&mut self, confirming: bool, cx: &mut Context<Self>) {
        let fx = self.core.confirm_remove(confirming);
        self.drive(fx, cx);
    }

    pub fn remove(&mut self, chat: &str, cx: &mut Context<Self>) {
        let fx = self.core.remove(chat);
        self.drive(fx, cx);
    }

    #[allow(dead_code)]
    pub fn set_session_sync(&mut self, session_id: &str, synced: bool, cx: &mut Context<Self>) {
        let fx = self.core.set_session_sync(session_id, synced);
        self.drive(fx, cx);
    }
}

impl Default for CloudChats {
    fn default() -> Self {
        Self::new()
    }
}

pub struct ChatSessionIndex {
    core: ChatSessionIndexCore,
}

impl Deref for ChatSessionIndex {
    type Target = ChatSessionIndexCore;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl DerefMut for ChatSessionIndex {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}

struct ChatSessionIndexGlobal(Entity<ChatSessionIndex>);
impl Global for ChatSessionIndexGlobal {}

/// Localized display name for a chat platform (WeCom is 企业微信 in Chinese).
pub fn platform_name(platform: Platform) -> String {
    match platform {
        Platform::Wecom => crate::localization::t("native.chatApps.wecomName").to_owned(),
        other => other.name().to_owned(),
    }
}

/// Official bundled asset path and whether it fills a circular badge.
pub fn platform_logo(platform: Platform) -> (&'static str, bool) {
    match platform {
        Platform::Telegram => ("integrations/telegram.svg", true),
        Platform::Slack => ("integrations/slack.png", false),
        Platform::Wecom => ("integrations/wecom.png", false),
    }
}

pub fn global_sessions(cx: &mut App) -> Entity<ChatSessionIndex> {
    if let Some(g) = cx.try_global::<ChatSessionIndexGlobal>() {
        return g.0.clone();
    }
    let entity = cx.new(|_| ChatSessionIndex {
        core: ChatSessionIndexCore::new(),
    });
    cx.set_global(ChatSessionIndexGlobal(entity.clone()));
    entity
}

pub fn read_global_sessions(cx: &App) -> Option<&ChatSessionIndex> {
    cx.try_global::<ChatSessionIndexGlobal>()
        .map(|g| g.0.read(cx))
}

impl ChatSessionIndex {
    pub fn set_platforms(
        &mut self,
        _project: &str,
        platforms: Vec<Platform>,
        cx: &mut Context<Self>,
    ) {
        if self.core.set_platforms(platforms) {
            cx.notify();
        }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.core.clear();
        cx.notify();
    }

    pub fn store_project(&mut self, project_id: &str, data: ChatSessions, cx: &mut Context<Self>) {
        self.core.store_project(project_id, data);
        cx.notify();
    }

    pub fn upsert_session(&mut self, project_id: &str, link: SessionLink, cx: &mut Context<Self>) {
        self.core.upsert_session(project_id, link);
        cx.notify();
    }

    #[cfg(any(test, feature = "dev-capture"))]
    #[allow(dead_code)]
    pub fn set_fixture_sessions(
        &mut self,
        project_id: &str,
        data: ChatSessions,
        cx: &mut Context<Self>,
    ) {
        self.core.set_fixture_sessions(project_id, data);
        cx.notify();
    }

    /// Fetches `/projects/{project_id}/chat-apps/sessions` in the background.
    /// Silently ignores 403/404 or network failures (e.g. older Cloud deployments).
    pub fn refresh_project(&mut self, project_id: &str, cx: &mut Context<Self>) {
        let Some((broker, binding)) = account::broker_and_binding(cx) else {
            return;
        };
        let key = format!(
            "{}\n{}\n{}",
            binding.environment.api(),
            binding.user,
            binding.epoch
        );
        let client = Client::new(Arc::new(services::BrokerTransport {
            broker,
            binding,
            cancel: Default::default(),
        }));
        let Some(job) = self.core.refresh_project(project_id, &key, client) else {
            return;
        };
        let task = cx.background_spawn(async move { job.run() });
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.core.finish(done) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Toggles bidirectional thread sync for a chat-origin Cloud session.
    pub fn set_sync(
        &mut self,
        project_id: &str,
        session_id: &str,
        synced: bool,
        cx: &mut Context<Self>,
    ) {
        let client = account::broker_and_binding(cx).map(|(broker, binding)| {
            Client::new(Arc::new(services::BrokerTransport {
                broker,
                binding,
                cancel: Default::default(),
            }))
        });
        let (notify, job) = self.core.set_sync(project_id, session_id, synced, client);
        if notify {
            cx.notify();
        }
        let Some(job) = job else {
            return;
        };
        let task = cx.background_spawn(async move { job.run() });
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.core.finish(done) {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// Captures: a Project whose Cloud offers Telegram, Slack and WeCom, with
/// no chat added yet, for a person who may add one; `slack`: a Slack
/// workspace already in, whose channels are picked from.
#[cfg(feature = "dev-capture")]
pub fn lab_client(slack: bool) -> Client {
    use crate::{cloud::auth::model::ApiRequest, workspace::cloud::services::Transport};
    use serde_json::{Value, json};
    struct Lab {
        slack: bool,
    }
    impl Transport for Lab {
        fn request(&self, request: ApiRequest) -> services::Result<Value> {
            let get = request.method == reqwest::Method::GET;
            let path = request.path.as_str();
            let connections = if self.slack {
                json!([{"id": "lab-acme", "platform": "slack", "display_name": "Acme",
                        "status": "active", "linked_me": true}])
            } else {
                json!([])
            };
            Ok(if get && path.ends_with("/chat-apps") {
                json!({"can_manage": true, "conversations": [], "connections": connections,
                    "platforms": ["telegram", "slack", "wecom"]})
            } else if get && path.ends_with("/channels") {
                json!({"connection_id": "lab-acme", "workspace_name": "Acme", "complete": true,
                    "missing_scopes": [],
                    "channels": [
                        {"id": "C01DESIGN", "name": "design", "members": 6,
                         "bound": {"here": true, "state": "active"}},
                        {"id": "C01FAMILY", "name": "family-plans", "private": true,
                         "member": true, "members": 4},
                        {"id": "C01GENERAL", "name": "general", "members": 24,
                         "bound": {"here": false, "state": "active"}},
                        {"id": "C01KYOTO", "name": "kyoto-trip", "members": 8},
                        {"id": "C01RANDOM", "name": "random", "members": 24}]})
            } else {
                json!({})
            })
        }
    }
    Client::new(Arc::new(Lab { slack }))
}

#[cfg(test)]
mod component_tests {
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

    #[test]
    fn each_app_has_its_own_number_of_steps() {
        let steps = |p, ready| AddFlow::new(p).steps(ready);
        assert_eq!(steps(Platform::Telegram, false), 2);
        assert_eq!(steps(Platform::Slack, false), 3);
        assert_eq!(steps(Platform::Slack, true), 2);
        assert_eq!(steps(Platform::Wecom, false), 3);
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
        *server.connections.lock().unwrap() = json!([{"id": "bot", "platform": "wecom", "display_name": "Bot", "status": "displaced"}]);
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
}
