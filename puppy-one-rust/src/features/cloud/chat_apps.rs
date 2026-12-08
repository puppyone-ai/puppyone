//! A hosted Project's Agent in Telegram, Slack and WeCom chats, kept for the
//! Agents dialog and the Header ("Add the Agent to a Chat", puppy-issues
//! `document/puppy-one-rust/cloud/projects/chat-apps.md`). It shares the
//! Agents' scope: another Project, account, sign-in or host starts over.
//!
//! Telegram and WeCom add the same way: put it in the chat over there, the
//! chat knocks, and a manager lets it in here. Each wait lasts ten minutes
//! and is asked about every three seconds while it is on. Slack is picked
//! here instead: once the workspace is in, a channel is chosen from its list
//! and the Agent is in it at once (an older Cloud without the list keeps the
//! invite line and the knock).
use crate::{
    features::cloud::account,
    workspace::cloud::{
        chat_apps::{
            Change, Chat, ChatSessions, Chats, Client, Connection, Link, Platform, RunOrigin,
            SessionLink, SlackChannels, Started, WhoCanAsk,
        },
        services::{self, Error},
    },
};
use gpui::*;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

const REFRESH: Duration = Duration::from_secs(10);
/// While a chat may knock, or the dialog is open, it appears about at once.
const WAITING_REFRESH: Duration = Duration::from_secs(3);
/// A link and its code last ten minutes on the server.
const WAIT: Duration = Duration::from_secs(10 * 60);
pub const NAME_MAX: usize = 64;

/// Why a Slack OAuth install failed in the browser, written on the link by the
/// backend callback so Desktop stops waiting on the next poll and explains why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlackInstallFailure {
    /// The Slack workspace is already connected to another PuppyOne team.
    Taken { team: Option<String> },
    /// The user clicked Cancel on Slack's authorization page.
    Cancelled { team: Option<String> },
    /// The install link expired or was already used.
    Expired,
    /// Slack returned an error or failed to exchange the token.
    SlackError,
}

impl SlackInstallFailure {
    pub(crate) fn from_link(link: &Link) -> Self {
        let team = link
            .failure_team
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        match link.failure.as_deref() {
            Some("taken") => Self::Taken { team },
            Some("cancelled") => Self::Cancelled { team },
            Some("expired") => Self::Expired,
            _ => Self::SlackError,
        }
    }

    pub fn wire(&self) -> &'static str {
        match self {
            Self::Taken { .. } => "taken",
            Self::Cancelled { .. } => "cancelled",
            Self::Expired => "expired",
            Self::SlackError => "slack_error",
        }
    }
}

/// Where adding stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// The first step's actions; nothing sent yet.
    Add,
    /// Slack's browser install is under way.
    Installing,
    /// Slack's browser install failed with a known reason; stop waiting at once.
    InstallFailed(SlackInstallFailure),
    /// WeCom's ID and secret were sent; the bot is connecting.
    Connecting,
    /// The link or code is out; the chat may knock.
    Waiting,
    /// Slack: the workspace is in; a channel is picked from its list.
    Pick,
    Knocked(Chat),
    In(Chat),
    /// Ten minutes passed without a chat.
    Lapsed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowError {
    Failed,
    WeComRejected,
    /// Another process or place connected the same bot; one bot, one place.
    WeComElsewhere,
    /// The bot belongs to another space.
    WeComTaken,
    SlackNotAdded,
    NotManager,
    /// Slack: the app is not in this private channel (`/invite` it there).
    ChannelPrivate,
    /// Slack: another project has this channel.
    ChannelTaken,
    ChannelArchived,
    /// Slack: the workspace has to grant more (reconnect it).
    SlackReconnect,
    /// Slack asked to slow down.
    SlackBusy,
}
impl FlowError {
    /// What a refusal to read or pick a channel says.
    fn of_pick(error: &Error) -> Self {
        match (error.code(), error.status_code()) {
            (Some("chat_app_channel_private"), _) => Self::ChannelPrivate,
            (Some("chat_app_channel_taken"), _) => Self::ChannelTaken,
            (Some("chat_app_channel_archived" | "chat_app_channel_not_found"), _) => {
                Self::ChannelArchived
            }
            (Some("chat_app_reconnect_needed"), _) => Self::SlackReconnect,
            (Some("chat_app_rate_limited"), _) | (_, Some(429)) => Self::SlackBusy,
            (_, Some(403)) => Self::NotManager,
            _ => Self::Failed,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AddFlow {
    pub platform: Platform,
    pub stage: Stage,
    pub started: Option<Started>,
    /// The WeCom bot or Slack workspace this wait belongs to.
    pub connection: Option<Connection>,
    /// The Telegram links were opened at least once.
    pub opened: bool,
    /// Telegram: the direct-chat link is shown as a QR code for a phone.
    pub scanning: bool,
    pub busy: bool,
    pub error: Option<FlowError>,
    /// The chat a manager just turned away.
    pub turned_away: Option<String>,
    /// Chat id being reconnected (e.g. refreshing Slack OAuth scopes from chat settings).
    pub reconnecting_chat: Option<String>,
    /// Slack: the workspace's channels, once read.
    pub channels: Option<SlackChannels>,
    /// Slack: the channel picked (its id).
    pub channel: Option<String>,
    /// Slack: who may ask in the channel picked.
    pub who: WhoCanAsk,
    /// Slack: this Cloud has no channel list; the invite line and the knock.
    pub legacy: bool,
    deadline_ms: i64,
}
impl AddFlow {
    fn new(platform: Platform) -> Self {
        Self {
            platform,
            stage: Stage::Add,
            started: None,
            connection: None,
            opened: false,
            scanning: false,
            busy: false,
            error: None,
            turned_away: None,
            reconnecting_chat: None,
            channels: None,
            channel: None,
            who: WhoCanAsk::Members,
            legacy: false,
            deadline_ms: 0,
        }
    }
    /// Steps on the page: Telegram 2; Slack 3 the first time, 2 once this
    /// person's workspace is in; WeCom 3.
    pub fn steps(&self, slack_ready: bool) -> usize {
        match self.platform {
            Platform::Telegram => 2,
            Platform::Slack if slack_ready => 2,
            Platform::Slack | Platform::Wecom => 3,
        }
    }
    pub fn waiting(&self) -> bool {
        matches!(
            self.stage,
            Stage::Installing | Stage::Connecting | Stage::Waiting
        )
    }
    pub fn remaining_secs(&self) -> u64 {
        ((self.deadline_ms - crate::clock::now_ms()).max(0) / 1000) as u64
    }
}

struct Scope {
    key: String,
    project: String,
    client: Client,
    fixture: bool,
}

pub struct CloudChats {
    scope: Option<Scope>,
    pub chats: Vec<Chat>,
    pub connections: Vec<Connection>,
    pub platforms: Vec<Platform>,
    pub mentions: HashMap<Platform, String>,
    /// What a workspace must have granted (Slack); empty from an older Cloud.
    pub required_scopes: HashMap<Platform, Vec<String>>,
    /// Cloud Agent sessions that came from a chat thread (`session_id -> link`).
    pub session_links: HashMap<String, SessionLink>,
    /// Runs submitted from a chat app (`run_id -> origin`).
    pub run_origins: HashMap<String, RunOrigin>,
    pub can_manage: bool,
    pub known: bool,
    latest: u64,
    visible: bool,
    dialog_open: bool,
    poll: Option<Task<()>>,
    ticker: Option<Task<()>>,
    pub flow: Option<AddFlow>,
    /// The chat whose management view is open.
    pub managing: Option<String>,
    pub confirming_remove: bool,
    /// Requests and changes on their way; each control waits for its answer.
    pub pending: HashSet<String>,
    pub change_failed: bool,
    /// Telegram opens once its first link exists: in a group, or alone.
    pending_open: Option<bool>,
}

impl CloudChats {
    pub fn new() -> Self {
        Self {
            scope: None,
            chats: vec![],
            connections: vec![],
            platforms: vec![],
            mentions: Default::default(),
            required_scopes: Default::default(),
            session_links: HashMap::new(),
            run_origins: HashMap::new(),
            can_manage: false,
            known: false,
            latest: 0,
            visible: true,
            dialog_open: false,
            poll: None,
            ticker: None,
            flow: None,
            managing: None,
            confirming_remove: false,
            pending: HashSet::new(),
            change_failed: false,
            pending_open: None,
        }
    }

    // --- scope ------------------------------------------------------------
    /// The same target the Agents follow (`CloudAgents::sync`).
    pub fn sync(&mut self, project: Option<&str>, dialog_open: bool, cx: &mut Context<Self>) {
        if self.scope.as_ref().is_some_and(|s| s.fixture) {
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
        if key.as_deref() != self.scope.as_ref().map(|s| s.key.as_str()) {
            let scope = target.map(|(key, project, broker, binding)| Scope {
                key,
                project,
                fixture: false,
                client: Client::new(Arc::new(services::BrokerTransport {
                    broker,
                    binding,
                    cancel: Default::default(),
                })),
            });
            self.attach(scope, cx);
        }
        self.set_dialog_open(dialog_open, cx);
    }
    /// Tests and captures: a Project's chats read through `client`.
    #[cfg(any(test, feature = "dev-capture"))]
    pub fn attach_client(&mut self, project: &str, client: Client, cx: &mut Context<Self>) {
        self.attach(
            Some(Scope {
                key: format!("fixture\n{project}"),
                project: project.into(),
                client,
                fixture: true,
            }),
            cx,
        );
    }
    fn attach(&mut self, scope: Option<Scope>, cx: &mut Context<Self>) {
        let (dialog_open, visible) = (self.dialog_open, self.visible);
        *self = Self::new();
        self.dialog_open = dialog_open;
        self.visible = visible;
        self.scope = scope;
        if self.scope.is_some() {
            self.refresh(cx);
            self.schedule(cx);
        }
        cx.notify();
    }
    pub fn scope_key(&self) -> Option<&str> {
        self.scope.as_ref().map(|s| s.key.as_str())
    }
    /// Apps are on in this deployment and this person may see the chats.
    pub fn available(&self) -> bool {
        !self.platforms.is_empty()
    }
    fn set_dialog_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.dialog_open == open {
            return;
        }
        let fast = self.fast();
        self.dialog_open = open;
        if !open {
            // The dialog's own state goes with it; a chat may still knock.
            self.managing = None;
            self.confirming_remove = false;
            self.change_failed = false;
            if self.flow.as_ref().is_some_and(|f| !f.waiting()) {
                self.flow = None;
            }
        }
        if fast != self.fast() {
            self.schedule(cx);
        }
        self.tick(cx);
        cx.notify();
    }
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible != visible {
            self.visible = visible;
            if visible {
                self.refresh(cx);
            }
        }
    }
    fn fast(&self) -> bool {
        self.dialog_open || self.flow.as_ref().is_some_and(AddFlow::waiting)
    }
    fn schedule(&mut self, cx: &mut Context<Self>) {
        if self.scope.is_none() {
            self.poll = None;
            return;
        }
        let interval = if self.fast() {
            WAITING_REFRESH
        } else {
            REFRESH
        };
        self.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                let alive = this.update(cx, |s, cx| {
                    if s.visible {
                        s.refresh(cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        }));
    }
    /// The countdown redraws each second while a wait is on screen.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let on = self.dialog_open && self.flow.as_ref().is_some_and(AddFlow::waiting);
        if !on {
            self.ticker = None;
            return;
        }
        if self.ticker.is_none() {
            self.ticker = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |s, cx| s.expire(cx)).is_err() {
                        break;
                    }
                }
            }));
        }
    }
    fn expire(&mut self, cx: &mut Context<Self>) {
        if let Some(flow) = &mut self.flow
            && flow.waiting()
            && flow.deadline_ms > 0
            && crate::clock::now_ms() >= flow.deadline_ms
        {
            flow.stage = Stage::Lapsed;
            self.end_wait(cx);
        }
        cx.notify();
    }
    fn end_wait(&mut self, cx: &mut Context<Self>) {
        self.ticker = None;
        self.schedule(cx);
    }

    // --- reading ----------------------------------------------------------
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(scope) = &self.scope else {
            return;
        };
        self.latest += 1;
        let request = self.latest;
        let (client, project) = (scope.client.clone(), scope.project.clone());
        let link = self
            .flow
            .as_ref()
            .filter(|f| f.waiting())
            .and_then(|f| f.started.as_ref())
            .map(|s| s.link.id.clone());
        let task = cx.background_spawn(async move {
            let chats = client.chats(&project);
            let sessions = if chats.is_ok() {
                client.sessions(&project).ok()
            } else {
                None
            };
            let link = link.map(|id| client.link(&project, &id));
            (chats, sessions, link)
        });
        cx.spawn(async move |this, cx| {
            let (chats, sessions, link) = task.await;
            let _ = this.update(cx, |s, cx| {
                if request == s.latest {
                    s.receive(chats, sessions, link, cx);
                }
            });
        })
        .detach();
    }
    fn receive(
        &mut self,
        chats: services::Result<Chats>,
        sessions: Option<ChatSessions>,
        link: Option<services::Result<Link>>,
        cx: &mut Context<Self>,
    ) {
        match chats {
            Ok(chats) => {
                self.can_manage = chats.can_manage;
                self.platforms = chats.platforms;
                self.mentions = chats.mentions;
                self.required_scopes = chats.required_scopes;
                self.connections = chats.connections;
                if let Some(project) = self.scope.as_ref().map(|s| s.project.clone()) {
                    let platforms = self.platforms.clone();
                    global_sessions(cx)
                        .update(cx, |idx, cx| idx.set_platforms(&project, platforms, cx));
                }
                self.chats = chats.conversations;
                self.known = true;
                if let Some(data) = sessions {
                    self.apply_sessions(data, cx);
                }
                let ids: HashSet<&str> = self.chats.iter().map(|c| c.id.as_str()).collect();
                self.pending
                    .retain(|id| !id.starts_with("decide:") || ids.contains(&id[7..]));
                if self
                    .managing
                    .as_ref()
                    .is_some_and(|id| !ids.contains(id.as_str()))
                {
                    self.managing = None;
                    self.confirming_remove = false;
                }
                // Off on this Cloud: nothing to follow until the window shows
                // again; on again, the ordinary pace resumes.
                if self.platforms.is_empty() {
                    self.poll = None;
                } else if self.poll.is_none() {
                    self.schedule(cx);
                }
            }
            // Not allowed, or a Cloud without chat apps: stop asking.
            Err(Error::Status(403 | 404)) => {
                self.chats.clear();
                self.connections.clear();
                self.platforms.clear();
                self.session_links.clear();
                self.run_origins.clear();
                self.can_manage = false;
                self.known = true;
                self.poll = None;
            }
            Err(_) => {}
        }
        if let Some(Ok(link)) = link {
            self.follow(link, cx);
        }
        self.follow_connection(cx);
        self.slack_start_when_ready(cx);
        cx.notify();
    }
    /// Slack already in a workspace: its channels are the first thing to
    /// see (an older Cloud: the invite line), so they are read on their own
    /// (a failure leaves the button).
    fn slack_start_when_ready(&mut self, cx: &mut Context<Self>) {
        let ready = self.slack_workspace().is_some();
        let fresh = self.flow.as_ref().is_some_and(|f| {
            f.platform == Platform::Slack
                && f.stage == Stage::Add
                && f.started.is_none()
                && f.error.is_none()
                && !f.busy
                && f.reconnecting_chat.is_none()
        });
        if ready && fresh {
            self.slack_add(cx);
        }
    }
    /// The wait moves on with what the server says about its link.
    fn follow(&mut self, link: Link, cx: &mut Context<Self>) {
        let Some(flow) = &mut self.flow else {
            return;
        };
        match (link.state.as_str(), &flow.stage) {
            ("knocked", Stage::Waiting) => {
                if let Some(chat) = link.conversation {
                    flow.stage = Stage::Knocked(chat);
                    self.end_wait(cx);
                }
            }
            ("done", Stage::Installing) => {
                // Allowed in the browser: PuppyOne comes back to the front on
                // the next step, so nobody has to find their way back.
                cx.activate(true);
                if let Some(chat_id) = flow.reconnecting_chat.take() {
                    if let Some(conn) = link.connection {
                        let conn_id = conn.id.clone();
                        let scopes = conn.granted_scopes.clone();
                        if let Some(existing) =
                            self.connections.iter_mut().find(|c| c.id == conn_id)
                        {
                            *existing = conn;
                        } else {
                            self.connections.push(conn);
                        }
                        for chat in &mut self.chats {
                            if chat.connection_id.as_deref() == Some(conn_id.as_str())
                                || chat.id == chat_id
                            {
                                chat.granted_scopes = scopes.clone();
                            }
                        }
                    }
                    self.flow = None;
                    self.managing = Some(chat_id);
                    self.end_wait(cx);
                    self.refresh(cx);
                    return;
                }
                // Slack is in this workspace now: pick a channel from it.
                if let Some(conn) = &link.connection {
                    match self.connections.iter_mut().find(|c| c.id == conn.id) {
                        Some(slot) => *slot = conn.clone(),
                        None => self.connections.push(conn.clone()),
                    }
                }
                flow.connection = link.connection;
                flow.started = None;
                self.end_wait(cx);
                self.pick(cx);
            }
            ("failed", Stage::Installing) => {
                // Failed in the browser: bring PuppyOne back to the front, stop
                // polling immediately, and show the reason and next-step buttons.
                cx.activate(true);
                flow.stage = Stage::InstallFailed(SlackInstallFailure::from_link(&link));
                flow.error = None;
                flow.started = None;
                self.end_wait(cx);
            }
            ("expired", Stage::Waiting | Stage::Installing) => {
                if flow.stage == Stage::Installing {
                    flow.error = Some(FlowError::SlackNotAdded);
                }
                flow.stage = Stage::Lapsed;
                self.end_wait(cx);
            }
            _ => {}
        }
    }
    /// WeCom: the bot connects in the gateway; the wait for a group starts once it has.
    fn follow_connection(&mut self, cx: &mut Context<Self>) {
        let Some(flow) = &mut self.flow else {
            return;
        };
        // While connecting, and while the code is out: a bot that drops out
        // sends the person back to connect it, saying why.
        let waiting_on_bot = flow.platform == Platform::Wecom && flow.stage == Stage::Waiting;
        if flow.stage != Stage::Connecting && !waiting_on_bot {
            return;
        }
        let Some(id) = flow.connection.as_ref().map(|c| c.id.clone()) else {
            return;
        };
        let Some(now) = self.connections.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        match now.status.as_str() {
            "active" if waiting_on_bot => {}
            "active" => {
                flow.connection = Some(now);
                self.begin(Some(id), cx);
            }
            "failed" => {
                flow.stage = Stage::Add;
                flow.error = Some(FlowError::WeComRejected);
                self.end_wait(cx);
            }
            "displaced" => {
                flow.stage = Stage::Add;
                flow.error = Some(FlowError::WeComElsewhere);
                self.end_wait(cx);
            }
            _ => {}
        }
    }

    // --- what the Header and roster show ----------------------------------
    pub fn knocking(&self) -> impl Iterator<Item = &Chat> {
        self.chats.iter().filter(|c| c.asking())
    }
    pub fn active(&self) -> impl Iterator<Item = &Chat> {
        self.chats.iter().filter(|c| !c.asking())
    }
    pub fn working(&self) -> impl Iterator<Item = &Chat> {
        self.active().filter(|c| c.working)
    }
    pub fn chat(&self, id: &str) -> Option<&Chat> {
        self.chats.iter().find(|c| c.id == id)
    }
    /// The installed Slack workspace this person can add channels from.
    pub fn slack_ready(&self) -> Option<&Connection> {
        self.connections
            .iter()
            .find(|c| c.platform == Platform::Slack && c.status == "active" && c.linked_me)
    }
    /// The Slack workspace channels are picked from: the one this person
    /// installed, else any this space has.
    pub fn slack_workspace(&self) -> Option<&Connection> {
        self.slack_ready().or_else(|| {
            self.connections
                .iter()
                .find(|c| c.platform == Platform::Slack && c.status == "active")
        })
    }
    /// Every Slack workspace this space has, to switch between.
    pub fn slack_workspaces(&self) -> impl Iterator<Item = &Connection> {
        self.connections
            .iter()
            .filter(|c| c.platform == Platform::Slack && c.status == "active")
    }
    /// How people call it in `platform` (Telegram: the bot's username).
    pub fn mention(&self, platform: Platform) -> &str {
        self.mentions
            .get(&platform)
            .map(String::as_str)
            .unwrap_or("@PuppyOne")
    }
    pub fn wecom_bot(&self) -> Option<&Connection> {
        self.connections
            .iter()
            .find(|c| c.platform == Platform::Wecom && c.status == "active")
    }
    /// The scopes a Slack workspace must have granted: what the Cloud says,
    /// or (an older Cloud) only `files:read`.
    fn slack_required(&self) -> Vec<&str> {
        match self.required_scopes.get(&Platform::Slack) {
            Some(scopes) if !scopes.is_empty() => scopes.iter().map(String::as_str).collect(),
            _ => vec!["files:read"],
        }
    }
    /// True when an active Slack chat's workspace lacks any scope it needs.
    pub fn needs_slack_reconnect(&self, chat: &Chat) -> bool {
        if chat.platform != Platform::Slack || chat.stopped_reason.is_some() {
            return false;
        }
        let required = self.slack_required();
        if let Some(conn) = chat
            .connection_id
            .as_deref()
            .and_then(|cid| self.connections.iter().find(|c| c.id == cid))
        {
            return required.iter().any(|scope| !conn.has_scope(scope));
        }
        required.iter().any(|scope| !chat.has_scope(scope))
    }

    // --- adding -----------------------------------------------------------
    pub fn open_add(&mut self, cx: &mut Context<Self>) {
        let platform = self
            .platforms
            .first()
            .copied()
            .unwrap_or(Platform::Telegram);
        self.managing = None;
        self.flow = Some(AddFlow::new(platform));
        self.slack_start_when_ready(cx);
        cx.notify();
    }
    pub fn close_add(&mut self, cx: &mut Context<Self>) {
        self.flow = None;
        self.end_wait(cx);
        cx.notify();
    }
    /// The app chosen at the top; a wait in another app ends.
    pub fn choose(&mut self, platform: Platform, cx: &mut Context<Self>) {
        if self.flow.as_ref().is_some_and(|f| f.platform == platform) {
            return;
        }
        self.flow = Some(AddFlow::new(platform));
        self.end_wait(cx);
        self.slack_start_when_ready(cx);
        cx.notify();
    }
    /// Starts a fresh Slack OAuth install flow (without an existing connection_id)
    /// so an already-connected workspace refreshes its bot token with updated file scopes,
    /// then returns to `chat_id`'s management view once OAuth completes.
    pub fn reinstall_slack(&mut self, chat_id: &str, cx: &mut Context<Self>) {
        self.managing = None;
        self.confirming_remove = false;
        self.end_wait(cx);
        let mut flow = AddFlow::new(Platform::Slack);
        flow.reconnecting_chat = Some(chat_id.to_owned());
        self.flow = Some(flow);
        self.begin(None, cx);
    }
    /// Starts (or restarts) the wait: a new link or code, ten minutes.
    fn begin(&mut self, connection: Option<String>, cx: &mut Context<Self>) {
        let (Some(scope), Some(flow)) = (&self.scope, &mut self.flow) else {
            return;
        };
        let platform = flow.platform;
        flow.busy = true;
        flow.error = None;
        let (client, project) = (scope.client.clone(), scope.project.clone());
        let task =
            cx.background_spawn(
                async move { client.start(&project, platform, connection.as_deref()) },
            );
        cx.spawn(async move |this, cx| {
            let started = task.await;
            let _ = this.update(cx, |s, cx| s.started(platform, started, cx));
        })
        .detach();
        cx.notify();
    }
    fn started(
        &mut self,
        platform: Platform,
        started: services::Result<Started>,
        cx: &mut Context<Self>,
    ) {
        let open_telegram = self.pending_open.take();
        let Some(flow) = self.flow.as_mut().filter(|f| f.platform == platform) else {
            return;
        };
        flow.busy = false;
        if let (
            Some(group),
            Ok(Started {
                links: Some(links), ..
            }),
        ) = (open_telegram, &started)
        {
            let url = if group { &links.group } else { &links.dm };
            if crate::workspace::cloud::chat_apps::trusted_link(url) {
                cx.open_url(url);
            }
        }
        match started {
            Ok(started) => {
                flow.stage = if started.install_url.is_some() {
                    Stage::Installing
                } else {
                    Stage::Waiting
                };
                flow.deadline_ms = crate::clock::now_ms() + WAIT.as_millis() as i64;
                flow.turned_away = None;
                let open = started.install_url.clone();
                flow.started = Some(started);
                if let Some(url) =
                    open.filter(|u| crate::workspace::cloud::chat_apps::trusted_link(u))
                {
                    cx.open_url(&url);
                }
            }
            Err(Error::Status(403)) => flow.error = Some(FlowError::NotManager),
            // WeCom: the bot is no longer connected here.
            Err(Error::Status(409)) if flow.platform == Platform::Wecom => {
                flow.stage = Stage::Add;
                flow.error = Some(FlowError::WeComElsewhere);
            }
            Err(_) => flow.error = Some(FlowError::Failed),
        }
        self.schedule(cx);
        self.tick(cx);
        cx.notify();
    }
    /// Telegram: "Add to a group" / "Chat with it yourself" open Telegram on
    /// a link that carries the code; the first press makes the link.
    pub fn telegram_open(&mut self, group: bool, cx: &mut Context<Self>) {
        let Some(flow) = &mut self.flow else {
            return;
        };
        if let Some(links) = flow.started.as_ref().and_then(|s| s.links.clone())
            && flow.stage == Stage::Waiting
        {
            let url = if group { links.group } else { links.dm };
            flow.opened = true;
            if crate::workspace::cloud::chat_apps::trusted_link(&url) {
                cx.open_url(&url);
            }
            cx.notify();
            return;
        }
        flow.opened = true;
        self.pending_open = Some(group);
        self.begin(None, cx);
    }
    /// Telegram: show the direct-chat link as a QR code. Scanning it opens
    /// the bot on the phone, whose Start button knocks with the code.
    pub fn telegram_scan(&mut self, cx: &mut Context<Self>) {
        let Some(flow) = &mut self.flow else {
            return;
        };
        flow.scanning = true;
        flow.opened = true;
        if flow.started.as_ref().is_some_and(|s| s.links.is_some()) && flow.stage == Stage::Waiting
        {
            cx.notify();
            return;
        }
        self.begin(None, cx);
    }
    /// Slack: install in a workspace, or pick a channel in the one already in
    /// (an older Cloud: wait in it for the invite).
    pub fn slack_add(&mut self, cx: &mut Context<Self>) {
        let ready = self.slack_workspace().cloned();
        let Some(flow) = &mut self.flow else {
            return;
        };
        match ready {
            Some(connection) if !flow.legacy => {
                flow.connection = Some(connection);
                self.pick(cx);
            }
            Some(connection) => {
                let id = connection.id.clone();
                flow.connection = Some(connection);
                self.begin(Some(id), cx);
            }
            None => self.begin(None, cx),
        }
    }
    /// Slack: install in another workspace (or the same one again, for the
    /// scopes it lacks); its channels follow.
    pub fn slack_install(&mut self, cx: &mut Context<Self>) {
        let Some(flow) = self.flow.as_mut().filter(|f| f.platform == Platform::Slack) else {
            return;
        };
        flow.stage = Stage::Add;
        flow.channels = None;
        flow.channel = None;
        self.begin(None, cx);
    }
    /// Slack: the channels of another workspace this space has.
    pub fn slack_switch(&mut self, connection: &str, cx: &mut Context<Self>) {
        let found = self
            .slack_workspaces()
            .find(|c| c.id == connection)
            .cloned();
        if let (Some(flow), Some(found)) = (&mut self.flow, found) {
            flow.connection = Some(found);
            flow.channel = None;
            self.pick(cx);
        }
    }
    /// Slack: reads the workspace's channels (again, after an `/invite`).
    pub fn pick(&mut self, cx: &mut Context<Self>) {
        let (Some(scope), Some(flow)) = (&self.scope, &mut self.flow) else {
            return;
        };
        let Some(connection) = flow.connection.as_ref().map(|c| c.id.clone()) else {
            return;
        };
        flow.stage = Stage::Pick;
        flow.busy = true;
        flow.error = None;
        let (client, project) = (scope.client.clone(), scope.project.clone());
        let asked = connection.clone();
        let task = cx.background_spawn(async move { client.channels(&project, &asked) });
        cx.spawn(async move |this, cx| {
            let listed = task.await;
            let _ = this.update(cx, |s, cx| s.listed(&connection, listed, cx));
        })
        .detach();
        cx.notify();
    }
    fn listed(
        &mut self,
        connection: &str,
        listed: services::Result<SlackChannels>,
        cx: &mut Context<Self>,
    ) {
        let Some(flow) = self.flow.as_mut().filter(|f| {
            f.stage == Stage::Pick && f.connection.as_ref().is_some_and(|c| c.id == connection)
        }) else {
            return;
        };
        flow.busy = false;
        match listed {
            Ok(listed) => {
                if flow
                    .channel
                    .as_ref()
                    .is_some_and(|id| !listed.channels.iter().any(|c| &c.id == id))
                {
                    flow.channel = None;
                }
                flow.channels = Some(listed);
            }
            // A Cloud from before the channel list: the invite line instead.
            Err(Error::Status(404 | 405)) => {
                flow.legacy = true;
                flow.stage = Stage::Add;
                self.begin(Some(connection.to_owned()), cx);
            }
            Err(error) => flow.error = Some(FlowError::of_pick(&error)),
        }
        cx.notify();
    }
    pub fn select_channel(&mut self, channel: &str, cx: &mut Context<Self>) {
        if let Some(flow) = &mut self.flow {
            flow.channel = Some(channel.to_owned());
            flow.error = None;
        }
        cx.notify();
    }
    pub fn pick_who(&mut self, who: WhoCanAsk, cx: &mut Context<Self>) {
        if let Some(flow) = &mut self.flow {
            flow.who = who;
        }
        cx.notify();
    }
    /// Slack: the Agent joins the channel picked and is in it at once, and
    /// speaks this window's language there.
    pub fn bind(&mut self, cx: &mut Context<Self>) {
        let (Some(scope), Some(flow)) = (&self.scope, &mut self.flow) else {
            return;
        };
        let (Some(connection), Some(channel)) = (
            flow.connection.as_ref().map(|c| c.id.clone()),
            flow.channel.clone(),
        ) else {
            return;
        };
        if flow.busy || flow.stage != Stage::Pick {
            return;
        }
        flow.busy = true;
        flow.error = None;
        let who = flow.who;
        let locale = crate::localization::current_code();
        let (client, project) = (scope.client.clone(), scope.project.clone());
        let task = cx.background_spawn(async move {
            client.bind(&project, &connection, &channel, who, &locale)
        });
        cx.spawn(async move |this, cx| {
            let bound = task.await;
            let _ = this.update(cx, |s, cx| {
                let Some(flow) = s.flow.as_mut().filter(|f| f.stage == Stage::Pick) else {
                    return;
                };
                flow.busy = false;
                match bound {
                    Ok(chat) => {
                        flow.stage = Stage::In(chat.clone());
                        s.upsert(chat);
                        s.refresh(cx);
                    }
                    Err(error) => {
                        let error = FlowError::of_pick(&error);
                        // Taken meanwhile: the list says so from now on.
                        if error == FlowError::ChannelTaken
                            && let (Some(list), Some(id)) = (&mut flow.channels, &flow.channel)
                            && let Some(row) = list.channels.iter_mut().find(|c| &c.id == id)
                        {
                            row.bound = Some(crate::workspace::cloud::chat_apps::Bound {
                                here: false,
                                state: Some("active".into()),
                                removed: false,
                                conversation_id: None,
                            });
                        }
                        flow.error = Some(error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    /// WeCom: the bot's ID and secret, then the six-digit code once it connects.
    pub fn wecom_connect(&mut self, bot_id: String, secret: String, cx: &mut Context<Self>) {
        let (Some(scope), Some(flow)) = (&self.scope, &mut self.flow) else {
            return;
        };
        if bot_id.trim().is_empty() || secret.trim().is_empty() {
            return;
        }
        flow.busy = true;
        flow.error = None;
        let (client, project) = (scope.client.clone(), scope.project.clone());
        let task = cx.background_spawn(async move { client.connect(&project, &bot_id, &secret) });
        cx.spawn(async move |this, cx| {
            let connected = task.await;
            let _ = this.update(cx, |s, cx| {
                let Some(flow) = s.flow.as_mut().filter(|f| f.platform == Platform::Wecom) else {
                    return;
                };
                flow.busy = false;
                match connected {
                    Ok(connection) => {
                        flow.stage = Stage::Connecting;
                        flow.deadline_ms = crate::clock::now_ms() + WAIT.as_millis() as i64;
                        flow.connection = Some(connection);
                        s.schedule(cx);
                        s.tick(cx);
                    }
                    Err(Error::Status(403)) => flow.error = Some(FlowError::NotManager),
                    Err(Error::Status(409)) => flow.error = Some(FlowError::WeComTaken),
                    Err(_) => flow.error = Some(FlowError::Failed),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    /// WeCom with a bot already connected: straight to the code.
    pub fn wecom_use_bot(&mut self, cx: &mut Context<Self>) {
        let bot = self.wecom_bot().cloned();
        if let (Some(flow), Some(bot)) = (&mut self.flow, bot) {
            let id = bot.id.clone();
            flow.connection = Some(bot);
            self.begin(Some(id), cx);
        }
    }
    /// "Get a new link" / "Keep waiting": the same first step again.
    pub fn renew(&mut self, cx: &mut Context<Self>) {
        let connection = self
            .flow
            .as_ref()
            .and_then(|f| f.connection.as_ref())
            .map(|c| c.id.clone());
        if let Some(flow) = &mut self.flow
            && flow.platform == Platform::Slack
            && matches!(flow.stage, Stage::InstallFailed(_))
        {
            flow.error = None;
            flow.started = None;
            flow.connection = None;
            flow.stage = Stage::Add;
            self.begin(None, cx);
            return;
        }
        if let Some(flow) = &mut self.flow
            && flow.platform == Platform::Slack
            && connection.is_none()
        {
            flow.stage = Stage::Add;
            cx.notify();
            return;
        }
        self.begin(connection, cx);
    }
    /// Dev captures (`slack-fail:<reason>`): places the Slack add flow directly
    /// into an install-failure state, matching what `follow()` produces when the
    /// server reports `state = "failed"`.
    #[cfg(feature = "dev-capture")]
    pub fn capture_slack_fail(&mut self, reason: SlackInstallFailure, cx: &mut Context<Self>) {
        self.managing = None;
        let mut flow = AddFlow::new(Platform::Slack);
        flow.stage = Stage::InstallFailed(reason);
        self.flow = Some(flow);
        self.end_wait(cx);
        cx.notify();
    }
    /// "Add another chat": back to the start in the same app.
    pub fn add_another(&mut self, cx: &mut Context<Self>) {
        if let Some(flow) = &self.flow {
            self.flow = Some(AddFlow::new(flow.platform));
        }
        self.slack_start_when_ready(cx);
        cx.notify();
    }

    // --- answering a knock and managing a chat ----------------------------
    pub fn decide(&mut self, chat: &str, allow: bool, cx: &mut Context<Self>) {
        let Some(scope) = &self.scope else {
            return;
        };
        let key = format!("decide:{chat}");
        if !self.pending.insert(key.clone()) {
            return;
        }
        self.change_failed = false;
        let (client, project, id) = (scope.client.clone(), scope.project.clone(), chat.to_owned());
        let task = cx.background_spawn(async move { client.decide(&project, &id, allow) });
        let name = self.chat(chat).map(|c| c.display_name.clone());
        cx.spawn(async move |this, cx| {
            let decided = task.await;
            let _ = this.update(cx, |s, cx| {
                s.pending.remove(&key);
                match decided {
                    Ok(chat) => {
                        s.upsert(chat.clone());
                        if let Some(flow) = &mut s.flow
                            && matches!(&flow.stage, Stage::Knocked(k) if k.id == chat.id)
                        {
                            if allow {
                                flow.stage = Stage::In(chat.clone());
                            } else {
                                *flow = AddFlow::new(flow.platform);
                                flow.turned_away = name;
                            }
                        }
                        if !allow {
                            s.chats.retain(|c| c.id != chat.id);
                        }
                    }
                    Err(_) => s.change_failed = true,
                }
                s.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub fn manage(&mut self, chat: Option<String>, cx: &mut Context<Self>) {
        self.managing = chat;
        self.flow = None;
        self.confirming_remove = false;
        self.change_failed = false;
        cx.notify();
    }
    pub fn managed(&self) -> Option<&Chat> {
        self.managing.as_deref().and_then(|id| self.chat(id))
    }
    fn upsert(&mut self, chat: Chat) {
        match self.chats.iter_mut().find(|c| c.id == chat.id) {
            Some(slot) => *slot = chat,
            None => self.chats.push(chat),
        }
    }
    /// One setting or the name; the row waits for the server, then shows it.
    pub fn change(&mut self, chat: &str, change: Change, cx: &mut Context<Self>) {
        let Some(scope) = &self.scope else {
            return;
        };
        if let Some(name) = &change.display_name {
            let name = name.trim();
            if name.is_empty() || name.chars().count() > NAME_MAX {
                return;
            }
        }
        let key = format!("change:{chat}");
        if !self.pending.insert(key.clone()) {
            return;
        }
        self.change_failed = false;
        let (client, project, id) = (scope.client.clone(), scope.project.clone(), chat.to_owned());
        let task = cx.background_spawn(async move { client.change(&project, &id, &change) });
        cx.spawn(async move |this, cx| {
            let changed = task.await;
            let _ = this.update(cx, |s, cx| {
                s.pending.remove(&key);
                match changed {
                    Ok(chat) => s.upsert(chat),
                    Err(_) => s.change_failed = true,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub fn set_who_can_ask(&mut self, chat: &str, who: WhoCanAsk, cx: &mut Context<Self>) {
        self.change(
            chat,
            Change {
                who_can_ask: Some(who),
                ..Default::default()
            },
            cx,
        );
    }
    pub fn take_over(&mut self, chat: &str, cx: &mut Context<Self>) {
        self.act(chat, "owner", cx, |client, project, id| {
            client.take_over(project, id).map(Some)
        });
    }
    pub fn confirm_remove(&mut self, confirming: bool, cx: &mut Context<Self>) {
        self.confirming_remove = confirming;
        cx.notify();
    }
    /// Two presses: the second leaves the chat and closes its view.
    pub fn remove(&mut self, chat: &str, cx: &mut Context<Self>) {
        if !self.confirming_remove {
            self.confirm_remove(true, cx);
            return;
        }
        self.act(chat, "remove", cx, |client, project, id| {
            client.remove(project, id).map(|_| None)
        });
    }
    fn act(
        &mut self,
        chat: &str,
        what: &str,
        cx: &mut Context<Self>,
        call: impl FnOnce(&Client, &str, &str) -> services::Result<Option<Chat>> + Send + 'static,
    ) {
        let Some(scope) = &self.scope else {
            return;
        };
        let key = format!("{what}:{chat}");
        if !self.pending.insert(key.clone()) {
            return;
        }
        self.change_failed = false;
        let (client, project, id) = (scope.client.clone(), scope.project.clone(), chat.to_owned());
        let task = cx.background_spawn(async move { call(&client, &project, &id) });
        let removed = what == "remove";
        let target = chat.to_owned();
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = this.update(cx, |s, cx| {
                s.pending.remove(&key);
                match done {
                    Ok(Some(chat)) => s.upsert(chat),
                    Ok(None) if removed => {
                        s.chats.retain(|c| c.id != target);
                        s.managing = None;
                        s.confirming_remove = false;
                    }
                    Ok(None) => {}
                    Err(_) => s.change_failed = true,
                }
                s.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn apply_sessions(&mut self, data: ChatSessions, cx: &mut Context<Self>) {
        self.session_links = data
            .sessions
            .iter()
            .cloned()
            .map(|s| (s.session_id.clone(), s))
            .collect();
        self.run_origins = data
            .runs
            .iter()
            .cloned()
            .map(|r| (r.run_id.clone(), r))
            .collect();
        if let Some(project) = self.scope.as_ref().map(|s| s.project.clone()) {
            let index = global_sessions(cx);
            index.update(cx, |idx, cx| idx.store_project(&project, data, cx));
        }
    }

    #[allow(dead_code)]
    pub fn session_link(&self, session_id: &str) -> Option<&SessionLink> {
        self.session_links.get(session_id)
    }

    #[allow(dead_code)]
    pub fn run_origin(&self, run_id: &str) -> Option<&RunOrigin> {
        self.run_origins.get(run_id)
    }

    #[allow(dead_code)]
    pub fn set_session_sync(&mut self, session_id: &str, synced: bool, cx: &mut Context<Self>) {
        let Some(scope) = &self.scope else {
            return;
        };
        let (client, project) = (scope.client.clone(), scope.project.clone());
        let sid = session_id.to_owned();
        let previous = self.session_links.get(&sid).map(|s| s.synced);
        if let Some(link) = self.session_links.get_mut(&sid) {
            link.synced = synced;
            cx.notify();
        }
        let sid_req = sid.clone();
        let proj_req = project.clone();
        let task = cx.background_spawn(async move { client.set_sync(&proj_req, &sid_req, synced) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                match result {
                    Ok(updated) => {
                        s.session_links.insert(sid.clone(), updated.clone());
                        global_sessions(cx)
                            .update(cx, |idx, cx| idx.upsert_session(&project, updated, cx));
                    }
                    Err(_) => {
                        if let (Some(prev), Some(link)) = (previous, s.session_links.get_mut(&sid))
                        {
                            link.synced = prev;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Default for CloudChats {
    fn default() -> Self {
        Self::new()
    }
}

/// Account-scoped multi-project index of chat-origin Cloud sessions and IM run
/// attributions so ADE's sidebar (which shows all Cloud Computers at once) and
/// active Cloud conversations can read platform badges and toggle thread sync
/// without switching IDE's single `WindowCloud` hosted project.
#[derive(Default)]
struct ProjectChatSessions {
    can_manage: bool,
    sessions: HashMap<String, SessionLink>,
    runs: HashMap<String, RunOrigin>,
}

pub struct ChatSessionIndex {
    account_key: Option<String>,
    projects: HashMap<String, ProjectChatSessions>,
    /// The chat apps this Cloud offers, last read (the same for every
    /// Project), for menus that open straight on one.
    platforms: Vec<Platform>,
    in_flight: HashSet<String>,
    #[cfg(any(test, feature = "dev-capture"))]
    fixture_projects: HashSet<String>,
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
        account_key: None,
        projects: HashMap::new(),
        platforms: Vec::new(),
        in_flight: HashSet::new(),
        #[cfg(any(test, feature = "dev-capture"))]
        fixture_projects: HashSet::new(),
    });
    cx.set_global(ChatSessionIndexGlobal(entity.clone()));
    entity
}

pub fn read_global_sessions(cx: &App) -> Option<&ChatSessionIndex> {
    cx.try_global::<ChatSessionIndexGlobal>()
        .map(|g| g.0.read(cx))
}

impl ChatSessionIndex {
    fn sync_account(&mut self, key: &str) {
        if self.account_key.as_deref() != Some(key) {
            self.account_key = Some(key.to_owned());
            self.projects.clear();
            self.platforms.clear();
            self.in_flight.clear();
        }
    }

    /// The chat apps this Cloud offers, as a Project's chats last said.
    pub fn platforms(&self) -> &[Platform] {
        &self.platforms
    }
    pub fn set_platforms(
        &mut self,
        _project: &str,
        platforms: Vec<Platform>,
        cx: &mut Context<Self>,
    ) {
        if self.platforms != platforms {
            self.platforms = platforms;
            cx.notify();
        }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.account_key = None;
        self.projects.clear();
        self.platforms.clear();
        self.in_flight.clear();
        #[cfg(any(test, feature = "dev-capture"))]
        self.fixture_projects.clear();
        cx.notify();
    }

    pub fn session_link(&self, project_id: &str, session_id: &str) -> Option<&SessionLink> {
        self.projects
            .get(project_id)
            .and_then(|p| p.sessions.get(session_id))
    }

    pub fn can_manage(&self, project_id: &str) -> bool {
        self.projects.get(project_id).is_some_and(|p| p.can_manage)
    }

    pub fn run_origins_for_project(&self, project_id: &str) -> HashMap<String, RunOrigin> {
        self.projects
            .get(project_id)
            .map(|p| p.runs.clone())
            .unwrap_or_default()
    }

    pub fn store_project(&mut self, project_id: &str, data: ChatSessions, cx: &mut Context<Self>) {
        let entry = ProjectChatSessions {
            can_manage: data.can_manage,
            sessions: data
                .sessions
                .into_iter()
                .map(|s| (s.session_id.clone(), s))
                .collect(),
            runs: data
                .runs
                .into_iter()
                .map(|r| (r.run_id.clone(), r))
                .collect(),
        };
        self.projects.insert(project_id.to_owned(), entry);
        cx.notify();
    }

    pub fn upsert_session(&mut self, project_id: &str, link: SessionLink, cx: &mut Context<Self>) {
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.sessions.insert(link.session_id.clone(), link);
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
        self.fixture_projects.insert(project_id.to_owned());
        self.store_project(project_id, data, cx);
    }

    /// Fetches `/projects/{project_id}/chat-apps/sessions` in the background.
    /// Silently ignores 403/404 or network failures (e.g. older Cloud deployments).
    pub fn refresh_project(&mut self, project_id: &str, cx: &mut Context<Self>) {
        #[cfg(any(test, feature = "dev-capture"))]
        if self.fixture_projects.contains(project_id) {
            return;
        }
        let Some((broker, binding)) = account::broker_and_binding(cx) else {
            return;
        };
        let key = format!(
            "{}\n{}\n{}",
            binding.environment.api(),
            binding.user,
            binding.epoch
        );
        self.sync_account(&key);
        if !self.in_flight.insert(project_id.to_owned()) {
            return;
        }
        let client = Client::new(Arc::new(services::BrokerTransport {
            broker,
            binding,
            cancel: Default::default(),
        }));
        let pid = project_id.to_owned();
        let pid_req = pid.clone();
        let expected_key = key;
        let task = cx.background_spawn(async move { client.sessions(&pid_req) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.in_flight.remove(&pid);
                if s.account_key.as_deref() != Some(expected_key.as_str()) {
                    return;
                }
                if let Ok(data) = result {
                    s.store_project(&pid, data, cx);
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
        let previous = self
            .projects
            .get(project_id)
            .and_then(|p| p.sessions.get(session_id))
            .map(|s| s.synced);
        if let Some(link) = self
            .projects
            .get_mut(project_id)
            .and_then(|p| p.sessions.get_mut(session_id))
        {
            link.synced = synced;
            cx.notify();
        }
        #[cfg(any(test, feature = "dev-capture"))]
        if self.fixture_projects.contains(project_id) {
            return;
        }
        let Some((broker, binding)) = account::broker_and_binding(cx) else {
            return;
        };
        let client = Client::new(Arc::new(services::BrokerTransport {
            broker,
            binding,
            cancel: Default::default(),
        }));
        let pid = project_id.to_owned();
        let sid = session_id.to_owned();
        let (pid_req, sid_req) = (pid.clone(), sid.clone());
        let task = cx.background_spawn(async move { client.set_sync(&pid_req, &sid_req, synced) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| match result {
                Ok(updated) => s.upsert_session(&pid, updated, cx),
                Err(_) => {
                    if let (Some(prev), Some(link)) = (
                        previous,
                        s.projects
                            .get_mut(&pid)
                            .and_then(|p| p.sessions.get_mut(&sid)),
                    ) {
                        link.synced = prev;
                        cx.notify();
                    }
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
