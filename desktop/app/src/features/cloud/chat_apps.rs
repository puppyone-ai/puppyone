//! GPUI shell for Telegram, Slack and WeCom chat integrations (`CloudChats`)
//! and the multi-project chat-session index (`ChatSessionIndex`), delegating
//! all state transitions and job descriptions to
//! `po_client::application::account::chat_apps_store`.
use crate::features::cloud::account;
use gpui::*;
#[allow(unused_imports)]
pub use po_client::application::account::chat_apps_store::{
    AddFlow, ChatSessionIndexCore, ChatsEffects, ChatsScope, CloudChatsCore, FlowError, NAME_MAX,
    PollEffect, REFRESH, SlackInstallFailure, Stage, WAIT, WAITING_REFRESH,
};
#[cfg(test)]
use po_client::cloud_access::{chat_apps::Chat, services::Error};
use po_client::cloud_access::{
    chat_apps::{Change, ChatSessions, Client, Platform, SessionLink, WhoCanAsk},
    services,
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

    fn key(binding: &po_client::cloud_access::account::model::Binding, project: &str) -> String {
        format!(
            "{}\n{}\n{}\n{project}",
            binding.environment.api(),
            binding.user,
            binding.epoch
        )
    }

    pub fn matches_project(&self, project: &str, cx: &App) -> bool {
        account::broker_and_binding(cx).is_some_and(|(_, binding)| {
            self.core.scope_key() == Some(Self::key(&binding, project).as_str())
        })
    }

    pub fn sync(&mut self, project: Option<&str>, dialog_open: bool, cx: &mut Context<Self>) {
        if self.core.is_fixture() {
            self.set_dialog_open(dialog_open, cx);
            return;
        }
        let target = project.and_then(|project| {
            let (broker, binding) = account::broker_and_binding(cx)?;
            let key = Self::key(&binding, project);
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
        self.refresh_origin(project_id, None, cx);
    }

    pub fn refresh_origin(
        &mut self,
        project_id: &str,
        session: Option<&str>,
        cx: &mut Context<Self>,
    ) {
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
        let job = match session {
            Some(sid) => self.core.refresh_session(project_id, sid, &key, client),
            None => self.core.refresh_project(project_id, &key, client),
        };
        let Some(job) = job else { return };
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
    use po_client::cloud_access::{account::model::ApiRequest, services::Transport};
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
#[path = "../../../../../tests/regression/cloud/component/po_app/cloud/chat_apps.rs"]
mod component_tests;
