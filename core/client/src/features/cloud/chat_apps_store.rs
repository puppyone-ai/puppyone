//! A hosted Project's Agent in Telegram, Slack and WeCom chats: sans-IO state
//! machines for [`CloudChatsCore`] (per-project add/knock/manage flow) and
//! [`ChatSessionIndexCore`] (account-scoped multi-project chat-origin index),
//! without any UI runtime dependency.
use crate::workspace::cloud::{
    chat_apps::{
        self, Bound, Change, Chat, ChatSessions, Chats, Client, Connection, Link, Platform,
        RunOrigin, SessionLink, SlackChannels, Started, WhoCanAsk,
    },
    services::{self, Error},
};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

pub const REFRESH: Duration = Duration::from_secs(10);
/// While a chat may knock, or the dialog is open, it appears about at once.
pub const WAITING_REFRESH: Duration = Duration::from_secs(3);
/// A link and its code last ten minutes on the server.
pub const WAIT: Duration = Duration::from_secs(10 * 60);
pub const NAME_MAX: usize = 64;

/// Why a Slack OAuth install failed in the browser, written on the link by the
/// backend callback so the app stops waiting on the next poll and explains why.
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
    pub fn from_link(link: &Link) -> Self {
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
    pub fn new(platform: Platform) -> Self {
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
        self.remaining_secs_at(crate::clock::now_ms())
    }

    pub fn remaining_secs_at(&self, now_ms: i64) -> u64 {
        ((self.deadline_ms - now_ms).max(0) / 1000) as u64
    }
}

/// Scope attached to a [`CloudChatsCore`] instance.
pub struct ChatsScope {
    pub key: String,
    pub project: String,
    pub client: Client,
    pub fixture: bool,
}

/// Blocking work requested by [`CloudChatsCore`].
pub enum ChatsJob {
    Refresh {
        request: u64,
        client: Client,
        project: String,
        link_id: Option<String>,
    },
    Start {
        client: Client,
        project: String,
        platform: Platform,
        connection: Option<String>,
    },
    Channels {
        client: Client,
        project: String,
        connection: String,
    },
    Bind {
        client: Client,
        project: String,
        connection: String,
        channel: String,
        who: WhoCanAsk,
        locale: String,
    },
    WeComConnect {
        client: Client,
        project: String,
        bot_id: String,
        secret: String,
    },
    Decide {
        client: Client,
        project: String,
        chat_id: String,
        key: String,
        name: Option<String>,
        allow: bool,
    },
    Change {
        client: Client,
        project: String,
        chat_id: String,
        key: String,
        change: Change,
    },
    TakeOver {
        client: Client,
        project: String,
        chat_id: String,
        key: String,
    },
    Remove {
        client: Client,
        project: String,
        chat_id: String,
        key: String,
    },
    SetSessionSync {
        client: Client,
        project: String,
        session_id: String,
        synced: bool,
        previous: Option<bool>,
    },
}

impl ChatsJob {
    pub fn run(self) -> ChatsDone {
        match self {
            Self::Refresh {
                request,
                client,
                project,
                link_id,
            } => {
                let chats = client.chats(&project);
                let sessions = if chats.is_ok() {
                    client.sessions(&project).ok()
                } else {
                    None
                };
                let link = link_id.map(|id| client.link(&project, &id));
                ChatsDone::Refresh {
                    request,
                    chats,
                    sessions,
                    link,
                }
            }
            Self::Start {
                client,
                project,
                platform,
                connection,
            } => ChatsDone::Start {
                platform,
                started: client.start(&project, platform, connection.as_deref()),
            },
            Self::Channels {
                client,
                project,
                connection,
            } => ChatsDone::Channels {
                connection: connection.clone(),
                listed: client.channels(&project, &connection),
            },
            Self::Bind {
                client,
                project,
                connection,
                channel,
                who,
                locale,
            } => ChatsDone::Bind {
                bound: client.bind(&project, &connection, &channel, who, &locale),
            },
            Self::WeComConnect {
                client,
                project,
                bot_id,
                secret,
            } => ChatsDone::WeComConnect {
                connected: client.connect(&project, &bot_id, &secret),
            },
            Self::Decide {
                client,
                project,
                chat_id,
                key,
                name,
                allow,
            } => ChatsDone::Decide {
                key,
                name,
                allow,
                decided: client.decide(&project, &chat_id, allow),
            },
            Self::Change {
                client,
                project,
                chat_id,
                key,
                change,
            } => ChatsDone::Change {
                key,
                changed: client.change(&project, &chat_id, &change),
            },
            Self::TakeOver {
                client,
                project,
                chat_id,
                key,
            } => ChatsDone::Action {
                key,
                target: chat_id.clone(),
                removed: false,
                result: client.take_over(&project, &chat_id).map(Some),
            },
            Self::Remove {
                client,
                project,
                chat_id,
                key,
            } => ChatsDone::Action {
                key,
                target: chat_id.clone(),
                removed: true,
                result: client.remove(&project, &chat_id).map(|_| None),
            },
            Self::SetSessionSync {
                client,
                project,
                session_id,
                synced,
                previous,
            } => ChatsDone::SetSessionSync {
                project: project.clone(),
                session_id: session_id.clone(),
                previous,
                result: client.set_sync(&project, &session_id, synced),
            },
        }
    }
}

/// Completed [`ChatsJob`] handed back to [`CloudChatsCore::finish`].
pub enum ChatsDone {
    Refresh {
        request: u64,
        chats: services::Result<Chats>,
        sessions: Option<ChatSessions>,
        link: Option<services::Result<Link>>,
    },
    Start {
        platform: Platform,
        started: services::Result<Started>,
    },
    Channels {
        connection: String,
        listed: services::Result<SlackChannels>,
    },
    Bind {
        bound: services::Result<Chat>,
    },
    WeComConnect {
        connected: services::Result<Connection>,
    },
    Decide {
        key: String,
        name: Option<String>,
        allow: bool,
        decided: services::Result<Chat>,
    },
    Change {
        key: String,
        changed: services::Result<Chat>,
    },
    Action {
        key: String,
        target: String,
        removed: bool,
        result: services::Result<Option<Chat>>,
    },
    SetSessionSync {
        project: String,
        session_id: String,
        previous: Option<bool>,
        result: services::Result<SessionLink>,
    },
}

/// Polling change requested by [`CloudChatsCore`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollEffect {
    Stop,
    Reschedule(Duration),
    /// Start polling at this interval only if polling is currently stopped.
    ResumeIfStopped(Duration),
}

/// Side effects returned by [`CloudChatsCore`] transitions.
#[derive(Default)]
pub struct ChatsEffects {
    pub jobs: Vec<ChatsJob>,
    pub open_urls: Vec<String>,
    pub activate_app: bool,
    pub set_index_platforms: Option<(String, Vec<Platform>)>,
    pub store_project_sessions: Option<(String, ChatSessions)>,
    pub upsert_project_session: Option<(String, SessionLink)>,
    pub poll: Option<PollEffect>,
    pub sync_ticker: bool,
    pub notify: bool,
}

impl ChatsEffects {
    fn merge(&mut self, other: Self) {
        self.jobs.extend(other.jobs);
        self.open_urls.extend(other.open_urls);
        self.activate_app |= other.activate_app;
        if other.set_index_platforms.is_some() {
            self.set_index_platforms = other.set_index_platforms;
        }
        if other.store_project_sessions.is_some() {
            self.store_project_sessions = other.store_project_sessions;
        }
        if other.upsert_project_session.is_some() {
            self.upsert_project_session = other.upsert_project_session;
        }
        if other.poll.is_some() {
            self.poll = other.poll;
        }
        self.sync_ticker |= other.sync_ticker;
        self.notify |= other.notify;
    }
}

/// Sans-IO state machine for a Project's Telegram / Slack / WeCom chat integrations.
pub struct CloudChatsCore {
    scope: Option<ChatsScope>,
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

impl Default for CloudChatsCore {
    fn default() -> Self {
        Self::new()
    }
}

impl CloudChatsCore {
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
            flow: None,
            managing: None,
            confirming_remove: false,
            pending: HashSet::new(),
            change_failed: false,
            pending_open: None,
        }
    }

    pub fn is_fixture(&self) -> bool {
        self.scope.as_ref().is_some_and(|s| s.fixture)
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn attach(&mut self, scope: Option<ChatsScope>) -> ChatsEffects {
        let (dialog_open, visible) = (self.dialog_open, self.visible);
        *self = Self::new();
        self.dialog_open = dialog_open;
        self.visible = visible;
        self.scope = scope;
        let mut fx = ChatsEffects {
            sync_ticker: true,
            notify: true,
            ..Default::default()
        };
        if self.scope.is_some() {
            fx.merge(self.refresh());
            fx.poll = Some(PollEffect::Reschedule(self.poll_interval()));
        } else {
            fx.poll = Some(PollEffect::Stop);
        }
        fx
    }

    pub fn scope_key(&self) -> Option<&str> {
        self.scope.as_ref().map(|s| s.key.as_str())
    }

    /// Apps are on in this deployment and this person may see the chats.
    pub fn available(&self) -> bool {
        !self.platforms.is_empty()
    }

    pub fn set_dialog_open(&mut self, open: bool) -> ChatsEffects {
        if self.dialog_open == open {
            return ChatsEffects::default();
        }
        let fast = self.fast();
        self.dialog_open = open;
        if !open {
            self.managing = None;
            self.confirming_remove = false;
            self.change_failed = false;
            if self.flow.as_ref().is_some_and(|f| !f.waiting()) {
                self.flow = None;
            }
        }
        let mut fx = ChatsEffects {
            sync_ticker: true,
            notify: true,
            ..Default::default()
        };
        if fast != self.fast() {
            fx.poll = Some(self.poll_effect());
        }
        fx
    }

    pub fn set_visible(&mut self, visible: bool) -> ChatsEffects {
        if self.visible != visible {
            self.visible = visible;
            if visible {
                return self.refresh();
            }
        }
        ChatsEffects::default()
    }

    fn fast(&self) -> bool {
        self.dialog_open || self.flow.as_ref().is_some_and(AddFlow::waiting)
    }

    pub fn poll_interval(&self) -> Duration {
        if self.fast() {
            WAITING_REFRESH
        } else {
            REFRESH
        }
    }

    fn poll_effect(&self) -> PollEffect {
        if self.scope.is_none() {
            PollEffect::Stop
        } else {
            PollEffect::Reschedule(self.poll_interval())
        }
    }

    pub fn needs_ticker(&self) -> bool {
        self.dialog_open && self.flow.as_ref().is_some_and(AddFlow::waiting)
    }

    pub fn expire(&mut self, now_ms: i64) -> ChatsEffects {
        let mut fx = ChatsEffects {
            notify: true,
            ..Default::default()
        };
        if let Some(flow) = &mut self.flow
            && flow.waiting()
            && flow.deadline_ms > 0
            && now_ms >= flow.deadline_ms
        {
            flow.stage = Stage::Lapsed;
            fx.merge(self.end_wait());
        }
        fx
    }

    fn end_wait(&mut self) -> ChatsEffects {
        ChatsEffects {
            sync_ticker: true,
            poll: Some(self.poll_effect()),
            ..Default::default()
        }
    }

    pub fn refresh(&mut self) -> ChatsEffects {
        let Some(scope) = &self.scope else {
            return ChatsEffects::default();
        };
        self.latest += 1;
        let link_id = self
            .flow
            .as_ref()
            .filter(|f| f.waiting())
            .and_then(|f| f.started.as_ref())
            .map(|s| s.link.id.clone());
        ChatsEffects {
            jobs: vec![ChatsJob::Refresh {
                request: self.latest,
                client: scope.client.clone(),
                project: scope.project.clone(),
                link_id,
            }],
            ..Default::default()
        }
    }

    pub fn finish(&mut self, done: ChatsDone, now_ms: i64) -> ChatsEffects {
        match done {
            ChatsDone::Refresh {
                request,
                chats,
                sessions,
                link,
            } => {
                if request == self.latest {
                    self.receive(chats, sessions, link)
                } else {
                    ChatsEffects::default()
                }
            }
            ChatsDone::Start { platform, started } => self.started(platform, started, now_ms),
            ChatsDone::Channels { connection, listed } => self.listed(&connection, listed),
            ChatsDone::Bind { bound } => {
                let Some(flow) = self.flow.as_mut().filter(|f| f.stage == Stage::Pick) else {
                    return ChatsEffects::default();
                };
                flow.busy = false;
                let mut fx = ChatsEffects {
                    notify: true,
                    ..Default::default()
                };
                match bound {
                    Ok(chat) => {
                        flow.stage = Stage::In(chat.clone());
                        self.upsert(chat);
                        fx.merge(self.refresh());
                    }
                    Err(error) => {
                        let error = FlowError::of_pick(&error);
                        if error == FlowError::ChannelTaken
                            && let (Some(list), Some(id)) = (&mut flow.channels, &flow.channel)
                            && let Some(row) = list.channels.iter_mut().find(|c| &c.id == id)
                        {
                            row.bound = Some(Bound {
                                here: false,
                                state: Some("active".into()),
                                removed: false,
                                conversation_id: None,
                            });
                        }
                        flow.error = Some(error);
                    }
                }
                fx
            }
            ChatsDone::WeComConnect { connected } => {
                let Some(flow) = self.flow.as_mut().filter(|f| f.platform == Platform::Wecom)
                else {
                    return ChatsEffects::default();
                };
                flow.busy = false;
                let mut fx = ChatsEffects {
                    notify: true,
                    ..Default::default()
                };
                match connected {
                    Ok(connection) => {
                        flow.stage = Stage::Connecting;
                        flow.deadline_ms = now_ms + WAIT.as_millis() as i64;
                        flow.connection = Some(connection);
                        fx.poll = Some(self.poll_effect());
                        fx.sync_ticker = true;
                    }
                    Err(Error::Status(403)) => flow.error = Some(FlowError::NotManager),
                    Err(Error::Status(409)) => flow.error = Some(FlowError::WeComTaken),
                    Err(_) => flow.error = Some(FlowError::Failed),
                }
                fx
            }
            ChatsDone::Decide {
                key,
                name,
                allow,
                decided,
            } => {
                self.pending.remove(&key);
                match decided {
                    Ok(chat) => {
                        self.upsert(chat.clone());
                        if let Some(flow) = &mut self.flow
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
                            self.chats.retain(|c| c.id != chat.id);
                        }
                    }
                    Err(_) => self.change_failed = true,
                }
                let mut fx = self.refresh();
                fx.notify = true;
                fx
            }
            ChatsDone::Change { key, changed } => {
                self.pending.remove(&key);
                match changed {
                    Ok(chat) => self.upsert(chat),
                    Err(_) => self.change_failed = true,
                }
                ChatsEffects {
                    notify: true,
                    ..Default::default()
                }
            }
            ChatsDone::Action {
                key,
                target,
                removed,
                result,
            } => {
                self.pending.remove(&key);
                match result {
                    Ok(Some(chat)) => self.upsert(chat),
                    Ok(None) if removed => {
                        self.chats.retain(|c| c.id != target);
                        self.managing = None;
                        self.confirming_remove = false;
                    }
                    Ok(None) => {}
                    Err(_) => self.change_failed = true,
                }
                let mut fx = self.refresh();
                fx.notify = true;
                fx
            }
            ChatsDone::SetSessionSync {
                project,
                session_id,
                previous,
                result,
            } => {
                let mut fx = ChatsEffects {
                    notify: true,
                    ..Default::default()
                };
                match result {
                    Ok(updated) => {
                        self.session_links.insert(session_id, updated.clone());
                        fx.upsert_project_session = Some((project, updated));
                    }
                    Err(_) => {
                        if let (Some(prev), Some(link)) =
                            (previous, self.session_links.get_mut(&session_id))
                        {
                            link.synced = prev;
                        }
                    }
                }
                fx
            }
        }
    }

    fn receive(
        &mut self,
        chats: services::Result<Chats>,
        sessions: Option<ChatSessions>,
        link: Option<services::Result<Link>>,
    ) -> ChatsEffects {
        let mut fx = ChatsEffects {
            notify: true,
            ..Default::default()
        };
        match chats {
            Ok(chats) => {
                self.can_manage = chats.can_manage;
                self.platforms = chats.platforms;
                self.mentions = chats.mentions;
                self.required_scopes = chats.required_scopes;
                self.connections = chats.connections;
                if let Some(project) = self.scope.as_ref().map(|s| s.project.clone()) {
                    fx.set_index_platforms = Some((project, self.platforms.clone()));
                }
                self.chats = chats.conversations;
                self.known = true;
                if let Some(data) = sessions {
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
                        fx.store_project_sessions = Some((project, data));
                    }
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
                if self.platforms.is_empty() {
                    fx.poll = Some(PollEffect::Stop);
                } else {
                    fx.poll = Some(PollEffect::ResumeIfStopped(self.poll_interval()));
                }
            }
            Err(Error::Status(403 | 404)) => {
                self.chats.clear();
                self.connections.clear();
                self.platforms.clear();
                self.session_links.clear();
                self.run_origins.clear();
                self.can_manage = false;
                self.known = true;
                fx.poll = Some(PollEffect::Stop);
            }
            Err(_) => {}
        }
        if let Some(Ok(link)) = link {
            fx.merge(self.follow(link));
        }
        fx.merge(self.follow_connection());
        fx.merge(self.slack_start_when_ready());
        fx
    }

    fn slack_start_when_ready(&mut self) -> ChatsEffects {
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
            return self.slack_add();
        }
        ChatsEffects::default()
    }

    fn follow(&mut self, link: Link) -> ChatsEffects {
        let Some(flow) = &mut self.flow else {
            return ChatsEffects::default();
        };
        let mut fx = ChatsEffects::default();
        match (link.state.as_str(), &flow.stage) {
            ("knocked", Stage::Waiting) => {
                if let Some(chat) = link.conversation {
                    flow.stage = Stage::Knocked(chat);
                    fx.merge(self.end_wait());
                }
            }
            ("done", Stage::Installing) => {
                fx.activate_app = true;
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
                    fx.merge(self.end_wait());
                    fx.merge(self.refresh());
                    return fx;
                }
                if let Some(conn) = &link.connection {
                    match self.connections.iter_mut().find(|c| c.id == conn.id) {
                        Some(slot) => *slot = conn.clone(),
                        None => self.connections.push(conn.clone()),
                    }
                }
                flow.connection = link.connection;
                flow.started = None;
                fx.merge(self.end_wait());
                fx.merge(self.pick());
            }
            ("failed", Stage::Installing) => {
                fx.activate_app = true;
                flow.stage = Stage::InstallFailed(SlackInstallFailure::from_link(&link));
                flow.error = None;
                flow.started = None;
                fx.merge(self.end_wait());
            }
            ("expired", Stage::Waiting | Stage::Installing) => {
                if flow.stage == Stage::Installing {
                    flow.error = Some(FlowError::SlackNotAdded);
                }
                flow.stage = Stage::Lapsed;
                fx.merge(self.end_wait());
            }
            _ => {}
        }
        fx
    }

    fn follow_connection(&mut self) -> ChatsEffects {
        let Some(flow) = &mut self.flow else {
            return ChatsEffects::default();
        };
        let waiting_on_bot = flow.platform == Platform::Wecom && flow.stage == Stage::Waiting;
        if flow.stage != Stage::Connecting && !waiting_on_bot {
            return ChatsEffects::default();
        }
        let Some(id) = flow.connection.as_ref().map(|c| c.id.clone()) else {
            return ChatsEffects::default();
        };
        let Some(now) = self.connections.iter().find(|c| c.id == id).cloned() else {
            return ChatsEffects::default();
        };
        match now.status.as_str() {
            "active" if waiting_on_bot => ChatsEffects::default(),
            "active" => {
                flow.connection = Some(now);
                self.begin(Some(id))
            }
            "failed" => {
                flow.stage = Stage::Add;
                flow.error = Some(FlowError::WeComRejected);
                self.end_wait()
            }
            "displaced" => {
                flow.stage = Stage::Add;
                flow.error = Some(FlowError::WeComElsewhere);
                self.end_wait()
            }
            _ => ChatsEffects::default(),
        }
    }

    // --- Queries ----------------------------------------------------------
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

    pub fn slack_ready(&self) -> Option<&Connection> {
        self.connections
            .iter()
            .find(|c| c.platform == Platform::Slack && c.status == "active" && c.linked_me)
    }

    pub fn slack_workspace(&self) -> Option<&Connection> {
        self.slack_ready().or_else(|| {
            self.connections
                .iter()
                .find(|c| c.platform == Platform::Slack && c.status == "active")
        })
    }

    pub fn slack_workspaces(&self) -> impl Iterator<Item = &Connection> {
        self.connections
            .iter()
            .filter(|c| c.platform == Platform::Slack && c.status == "active")
    }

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

    fn slack_required(&self) -> Vec<&str> {
        match self.required_scopes.get(&Platform::Slack) {
            Some(scopes) if !scopes.is_empty() => scopes.iter().map(String::as_str).collect(),
            _ => vec!["files:read"],
        }
    }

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

    // --- Adding -----------------------------------------------------------
    pub fn open_add(&mut self) -> ChatsEffects {
        let platform = self
            .platforms
            .first()
            .copied()
            .unwrap_or(Platform::Telegram);
        self.managing = None;
        self.flow = Some(AddFlow::new(platform));
        let mut fx = self.slack_start_when_ready();
        fx.notify = true;
        fx
    }

    pub fn close_add(&mut self) -> ChatsEffects {
        self.flow = None;
        let mut fx = self.end_wait();
        fx.notify = true;
        fx
    }

    pub fn choose(&mut self, platform: Platform) -> ChatsEffects {
        if self.flow.as_ref().is_some_and(|f| f.platform == platform) {
            return ChatsEffects::default();
        }
        self.flow = Some(AddFlow::new(platform));
        let mut fx = self.end_wait();
        fx.merge(self.slack_start_when_ready());
        fx.notify = true;
        fx
    }

    pub fn reinstall_slack(&mut self, chat_id: &str) -> ChatsEffects {
        self.managing = None;
        self.confirming_remove = false;
        let mut fx = self.end_wait();
        let mut flow = AddFlow::new(Platform::Slack);
        flow.reconnecting_chat = Some(chat_id.to_owned());
        self.flow = Some(flow);
        fx.merge(self.begin(None));
        fx
    }

    fn begin(&mut self, connection: Option<String>) -> ChatsEffects {
        let (Some(scope), Some(flow)) = (&self.scope, &mut self.flow) else {
            return ChatsEffects::default();
        };
        let platform = flow.platform;
        flow.busy = true;
        flow.error = None;
        ChatsEffects {
            jobs: vec![ChatsJob::Start {
                client: scope.client.clone(),
                project: scope.project.clone(),
                platform,
                connection,
            }],
            notify: true,
            ..Default::default()
        }
    }

    fn started(
        &mut self,
        platform: Platform,
        started: services::Result<Started>,
        now_ms: i64,
    ) -> ChatsEffects {
        let open_telegram = self.pending_open.take();
        let Some(flow) = self.flow.as_mut().filter(|f| f.platform == platform) else {
            return ChatsEffects::default();
        };
        flow.busy = false;
        let mut fx = ChatsEffects {
            notify: true,
            ..Default::default()
        };
        if let (
            Some(group),
            Ok(Started {
                links: Some(links), ..
            }),
        ) = (open_telegram, &started)
        {
            let url = if group { &links.group } else { &links.dm };
            if chat_apps::trusted_link(url) {
                fx.open_urls.push(url.clone());
            }
        }
        match started {
            Ok(started) => {
                flow.stage = if started.install_url.is_some() {
                    Stage::Installing
                } else {
                    Stage::Waiting
                };
                flow.deadline_ms = now_ms + WAIT.as_millis() as i64;
                flow.turned_away = None;
                let open = started.install_url.clone();
                flow.started = Some(started);
                if let Some(url) = open.filter(|u| chat_apps::trusted_link(u)) {
                    fx.open_urls.push(url);
                }
            }
            Err(Error::Status(403)) => flow.error = Some(FlowError::NotManager),
            Err(Error::Status(409)) if flow.platform == Platform::Wecom => {
                flow.stage = Stage::Add;
                flow.error = Some(FlowError::WeComElsewhere);
            }
            Err(_) => flow.error = Some(FlowError::Failed),
        }
        fx.poll = Some(self.poll_effect());
        fx.sync_ticker = true;
        fx
    }

    pub fn telegram_open(&mut self, group: bool) -> ChatsEffects {
        let Some(flow) = &mut self.flow else {
            return ChatsEffects::default();
        };
        if let Some(links) = flow.started.as_ref().and_then(|s| s.links.clone())
            && flow.stage == Stage::Waiting
        {
            let url = if group { links.group } else { links.dm };
            flow.opened = true;
            let mut fx = ChatsEffects {
                notify: true,
                ..Default::default()
            };
            if chat_apps::trusted_link(&url) {
                fx.open_urls.push(url);
            }
            return fx;
        }
        flow.opened = true;
        self.pending_open = Some(group);
        self.begin(None)
    }

    pub fn telegram_scan(&mut self) -> ChatsEffects {
        let Some(flow) = &mut self.flow else {
            return ChatsEffects::default();
        };
        flow.scanning = true;
        flow.opened = true;
        if flow.started.as_ref().is_some_and(|s| s.links.is_some()) && flow.stage == Stage::Waiting
        {
            return ChatsEffects {
                notify: true,
                ..Default::default()
            };
        }
        self.begin(None)
    }

    pub fn slack_add(&mut self) -> ChatsEffects {
        let ready = self.slack_workspace().cloned();
        let Some(flow) = &mut self.flow else {
            return ChatsEffects::default();
        };
        match ready {
            Some(connection) if !flow.legacy => {
                flow.connection = Some(connection);
                self.pick()
            }
            Some(connection) => {
                let id = connection.id.clone();
                flow.connection = Some(connection);
                self.begin(Some(id))
            }
            None => self.begin(None),
        }
    }

    pub fn slack_install(&mut self) -> ChatsEffects {
        let Some(flow) = self.flow.as_mut().filter(|f| f.platform == Platform::Slack) else {
            return ChatsEffects::default();
        };
        flow.stage = Stage::Add;
        flow.channels = None;
        flow.channel = None;
        self.begin(None)
    }

    pub fn slack_switch(&mut self, connection: &str) -> ChatsEffects {
        let found = self
            .slack_workspaces()
            .find(|c| c.id == connection)
            .cloned();
        if let (Some(flow), Some(found)) = (&mut self.flow, found) {
            flow.connection = Some(found);
            flow.channel = None;
            return self.pick();
        }
        ChatsEffects::default()
    }

    pub fn pick(&mut self) -> ChatsEffects {
        let (Some(scope), Some(flow)) = (&self.scope, &mut self.flow) else {
            return ChatsEffects::default();
        };
        let Some(connection) = flow.connection.as_ref().map(|c| c.id.clone()) else {
            return ChatsEffects::default();
        };
        flow.stage = Stage::Pick;
        flow.busy = true;
        flow.error = None;
        ChatsEffects {
            jobs: vec![ChatsJob::Channels {
                client: scope.client.clone(),
                project: scope.project.clone(),
                connection,
            }],
            notify: true,
            ..Default::default()
        }
    }

    fn listed(
        &mut self,
        connection: &str,
        listed: services::Result<SlackChannels>,
    ) -> ChatsEffects {
        let Some(flow) = self.flow.as_mut().filter(|f| {
            f.stage == Stage::Pick && f.connection.as_ref().is_some_and(|c| c.id == connection)
        }) else {
            return ChatsEffects::default();
        };
        flow.busy = false;
        let mut fx = ChatsEffects {
            notify: true,
            ..Default::default()
        };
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
            Err(Error::Status(404 | 405)) => {
                flow.legacy = true;
                flow.stage = Stage::Add;
                fx.merge(self.begin(Some(connection.to_owned())));
            }
            Err(error) => flow.error = Some(FlowError::of_pick(&error)),
        }
        fx
    }

    pub fn select_channel(&mut self, channel: &str) -> ChatsEffects {
        if let Some(flow) = &mut self.flow {
            flow.channel = Some(channel.to_owned());
            flow.error = None;
        }
        ChatsEffects {
            notify: true,
            ..Default::default()
        }
    }

    pub fn pick_who(&mut self, who: WhoCanAsk) -> ChatsEffects {
        if let Some(flow) = &mut self.flow {
            flow.who = who;
        }
        ChatsEffects {
            notify: true,
            ..Default::default()
        }
    }

    pub fn bind(&mut self, locale: String) -> ChatsEffects {
        let (Some(scope), Some(flow)) = (&self.scope, &mut self.flow) else {
            return ChatsEffects::default();
        };
        let (Some(connection), Some(channel)) = (
            flow.connection.as_ref().map(|c| c.id.clone()),
            flow.channel.clone(),
        ) else {
            return ChatsEffects::default();
        };
        if flow.busy || flow.stage != Stage::Pick {
            return ChatsEffects::default();
        }
        flow.busy = true;
        flow.error = None;
        ChatsEffects {
            jobs: vec![ChatsJob::Bind {
                client: scope.client.clone(),
                project: scope.project.clone(),
                connection,
                channel,
                who: flow.who,
                locale,
            }],
            notify: true,
            ..Default::default()
        }
    }

    pub fn wecom_connect(&mut self, bot_id: String, secret: String) -> ChatsEffects {
        let (Some(scope), Some(flow)) = (&self.scope, &mut self.flow) else {
            return ChatsEffects::default();
        };
        if bot_id.trim().is_empty() || secret.trim().is_empty() {
            return ChatsEffects::default();
        }
        flow.busy = true;
        flow.error = None;
        ChatsEffects {
            jobs: vec![ChatsJob::WeComConnect {
                client: scope.client.clone(),
                project: scope.project.clone(),
                bot_id,
                secret,
            }],
            notify: true,
            ..Default::default()
        }
    }

    pub fn wecom_use_bot(&mut self) -> ChatsEffects {
        let bot = self.wecom_bot().cloned();
        if let (Some(flow), Some(bot)) = (&mut self.flow, bot) {
            let id = bot.id.clone();
            flow.connection = Some(bot);
            return self.begin(Some(id));
        }
        ChatsEffects::default()
    }

    pub fn renew(&mut self) -> ChatsEffects {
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
            return self.begin(None);
        }
        if let Some(flow) = &mut self.flow
            && flow.platform == Platform::Slack
            && connection.is_none()
        {
            flow.stage = Stage::Add;
            return ChatsEffects {
                notify: true,
                ..Default::default()
            };
        }
        self.begin(connection)
    }

    #[cfg(feature = "dev-capture")]
    pub fn capture_slack_fail(&mut self, reason: SlackInstallFailure) -> ChatsEffects {
        self.managing = None;
        let mut flow = AddFlow::new(Platform::Slack);
        flow.stage = Stage::InstallFailed(reason);
        self.flow = Some(flow);
        let mut fx = self.end_wait();
        fx.notify = true;
        fx
    }

    pub fn add_another(&mut self) -> ChatsEffects {
        if let Some(flow) = &self.flow {
            self.flow = Some(AddFlow::new(flow.platform));
        }
        let mut fx = self.slack_start_when_ready();
        fx.notify = true;
        fx
    }

    // --- Answering a knock and managing a chat ----------------------------
    pub fn decide(&mut self, chat: &str, allow: bool) -> ChatsEffects {
        let Some(scope) = &self.scope else {
            return ChatsEffects::default();
        };
        let key = format!("decide:{chat}");
        if !self.pending.insert(key.clone()) {
            return ChatsEffects::default();
        }
        self.change_failed = false;
        let name = self.chat(chat).map(|c| c.display_name.clone());
        ChatsEffects {
            jobs: vec![ChatsJob::Decide {
                client: scope.client.clone(),
                project: scope.project.clone(),
                chat_id: chat.to_owned(),
                key,
                name,
                allow,
            }],
            notify: true,
            ..Default::default()
        }
    }

    pub fn manage(&mut self, chat: Option<String>) -> ChatsEffects {
        self.managing = chat;
        self.flow = None;
        self.confirming_remove = false;
        self.change_failed = false;
        ChatsEffects {
            notify: true,
            ..Default::default()
        }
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

    pub fn change(&mut self, chat: &str, change: Change) -> ChatsEffects {
        let Some(scope) = &self.scope else {
            return ChatsEffects::default();
        };
        if let Some(name) = &change.display_name {
            let name = name.trim();
            if name.is_empty() || name.chars().count() > NAME_MAX {
                return ChatsEffects::default();
            }
        }
        let key = format!("change:{chat}");
        if !self.pending.insert(key.clone()) {
            return ChatsEffects::default();
        }
        self.change_failed = false;
        ChatsEffects {
            jobs: vec![ChatsJob::Change {
                client: scope.client.clone(),
                project: scope.project.clone(),
                chat_id: chat.to_owned(),
                key,
                change,
            }],
            notify: true,
            ..Default::default()
        }
    }

    pub fn set_who_can_ask(&mut self, chat: &str, who: WhoCanAsk) -> ChatsEffects {
        self.change(
            chat,
            Change {
                who_can_ask: Some(who),
                ..Default::default()
            },
        )
    }

    pub fn take_over(&mut self, chat: &str) -> ChatsEffects {
        let Some(scope) = &self.scope else {
            return ChatsEffects::default();
        };
        let key = format!("owner:{chat}");
        if !self.pending.insert(key.clone()) {
            return ChatsEffects::default();
        }
        self.change_failed = false;
        ChatsEffects {
            jobs: vec![ChatsJob::TakeOver {
                client: scope.client.clone(),
                project: scope.project.clone(),
                chat_id: chat.to_owned(),
                key,
            }],
            notify: true,
            ..Default::default()
        }
    }

    pub fn confirm_remove(&mut self, confirming: bool) -> ChatsEffects {
        self.confirming_remove = confirming;
        ChatsEffects {
            notify: true,
            ..Default::default()
        }
    }

    pub fn remove(&mut self, chat: &str) -> ChatsEffects {
        if !self.confirming_remove {
            return self.confirm_remove(true);
        }
        let Some(scope) = &self.scope else {
            return ChatsEffects::default();
        };
        let key = format!("remove:{chat}");
        if !self.pending.insert(key.clone()) {
            return ChatsEffects::default();
        }
        self.change_failed = false;
        ChatsEffects {
            jobs: vec![ChatsJob::Remove {
                client: scope.client.clone(),
                project: scope.project.clone(),
                chat_id: chat.to_owned(),
                key,
            }],
            notify: true,
            ..Default::default()
        }
    }

    pub fn session_link(&self, session_id: &str) -> Option<&SessionLink> {
        self.session_links.get(session_id)
    }

    pub fn run_origin(&self, run_id: &str) -> Option<&RunOrigin> {
        self.run_origins.get(run_id)
    }

    pub fn set_session_sync(&mut self, session_id: &str, synced: bool) -> ChatsEffects {
        let Some(scope) = &self.scope else {
            return ChatsEffects::default();
        };
        let previous = self.session_links.get(session_id).map(|s| s.synced);
        let mut notify = false;
        if let Some(link) = self.session_links.get_mut(session_id) {
            link.synced = synced;
            notify = true;
        }
        ChatsEffects {
            jobs: vec![ChatsJob::SetSessionSync {
                client: scope.client.clone(),
                project: scope.project.clone(),
                session_id: session_id.to_owned(),
                synced,
                previous,
            }],
            notify,
            ..Default::default()
        }
    }
}

/// Account-scoped multi-project index of chat-origin Cloud sessions and IM run
/// attributions.
#[derive(Default)]
struct ProjectChatSessions {
    can_manage: bool,
    sessions: HashMap<String, SessionLink>,
    runs: HashMap<String, RunOrigin>,
}

/// Blocking work requested by [`ChatSessionIndexCore`].
pub enum IndexJob {
    RefreshProject {
        expected_key: String,
        project_id: String,
        client: Client,
    },
    SetSync {
        project_id: String,
        session_id: String,
        synced: bool,
        previous: Option<bool>,
        client: Client,
    },
}

impl IndexJob {
    pub fn run(self) -> IndexDone {
        match self {
            Self::RefreshProject {
                expected_key,
                project_id,
                client,
            } => IndexDone::RefreshProject {
                expected_key,
                project_id: project_id.clone(),
                result: client.sessions(&project_id),
            },
            Self::SetSync {
                project_id,
                session_id,
                synced,
                previous,
                client,
            } => IndexDone::SetSync {
                project_id: project_id.clone(),
                session_id: session_id.clone(),
                previous,
                result: client.set_sync(&project_id, &session_id, synced),
            },
        }
    }
}

/// Completed [`IndexJob`] handed back to [`ChatSessionIndexCore::finish`].
pub enum IndexDone {
    RefreshProject {
        expected_key: String,
        project_id: String,
        result: services::Result<ChatSessions>,
    },
    SetSync {
        project_id: String,
        session_id: String,
        previous: Option<bool>,
        result: services::Result<SessionLink>,
    },
}

/// Sans-IO multi-project chat-session index.
#[derive(Default)]
pub struct ChatSessionIndexCore {
    account_key: Option<String>,
    projects: HashMap<String, ProjectChatSessions>,
    platforms: Vec<Platform>,
    in_flight: HashSet<String>,
    #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
    fixture_projects: HashSet<String>,
}

impl ChatSessionIndexCore {
    pub fn new() -> Self {
        Self::default()
    }

    fn sync_account(&mut self, key: &str) {
        if self.account_key.as_deref() != Some(key) {
            self.account_key = Some(key.to_owned());
            self.projects.clear();
            self.platforms.clear();
            self.in_flight.clear();
        }
    }

    pub fn platforms(&self) -> &[Platform] {
        &self.platforms
    }

    pub fn set_platforms(&mut self, platforms: Vec<Platform>) -> bool {
        if self.platforms != platforms {
            self.platforms = platforms;
            return true;
        }
        false
    }

    pub fn clear(&mut self) {
        self.account_key = None;
        self.projects.clear();
        self.platforms.clear();
        self.in_flight.clear();
        #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
        self.fixture_projects.clear();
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

    pub fn store_project(&mut self, project_id: &str, data: ChatSessions) {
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
    }

    pub fn upsert_session(&mut self, project_id: &str, link: SessionLink) {
        let entry = self.projects.entry(project_id.to_owned()).or_default();
        entry.sessions.insert(link.session_id.clone(), link);
    }

    #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
    pub fn set_fixture_sessions(&mut self, project_id: &str, data: ChatSessions) {
        self.fixture_projects.insert(project_id.to_owned());
        self.store_project(project_id, data);
    }

    pub fn refresh_project(
        &mut self,
        project_id: &str,
        account_key: &str,
        client: Client,
    ) -> Option<IndexJob> {
        #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
        if self.fixture_projects.contains(project_id) {
            return None;
        }
        self.sync_account(account_key);
        if !self.in_flight.insert(project_id.to_owned()) {
            return None;
        }
        Some(IndexJob::RefreshProject {
            expected_key: account_key.to_owned(),
            project_id: project_id.to_owned(),
            client,
        })
    }

    pub fn set_sync(
        &mut self,
        project_id: &str,
        session_id: &str,
        synced: bool,
        client: Option<Client>,
    ) -> (bool, Option<IndexJob>) {
        let previous = self
            .projects
            .get(project_id)
            .and_then(|p| p.sessions.get(session_id))
            .map(|s| s.synced);
        let mut notify = false;
        if let Some(link) = self
            .projects
            .get_mut(project_id)
            .and_then(|p| p.sessions.get_mut(session_id))
        {
            link.synced = synced;
            notify = true;
        }
        #[cfg(any(test, feature = "test-support", feature = "dev-capture"))]
        if self.fixture_projects.contains(project_id) {
            return (notify, None);
        }
        let job = client.map(|client| IndexJob::SetSync {
            project_id: project_id.to_owned(),
            session_id: session_id.to_owned(),
            synced,
            previous,
            client,
        });
        (notify, job)
    }

    /// Applies a completed [`IndexJob`]. Returns `true` if subscribers should be notified.
    pub fn finish(&mut self, done: IndexDone) -> bool {
        match done {
            IndexDone::RefreshProject {
                expected_key,
                project_id,
                result,
            } => {
                self.in_flight.remove(&project_id);
                if self.account_key.as_deref() != Some(expected_key.as_str()) {
                    return false;
                }
                if let Ok(data) = result {
                    self.store_project(&project_id, data);
                    return true;
                }
                false
            }
            IndexDone::SetSync {
                project_id,
                session_id,
                previous,
                result,
            } => match result {
                Ok(updated) => {
                    self.upsert_session(&project_id, updated);
                    true
                }
                Err(_) => {
                    if let (Some(prev), Some(link)) = (
                        previous,
                        self.projects
                            .get_mut(&project_id)
                            .and_then(|p| p.sessions.get_mut(&session_id)),
                    ) {
                        link.synced = prev;
                        return true;
                    }
                    false
                }
            },
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::cloud::auth::model::ApiRequest;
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
            if request.path.ends_with("/chat-apps/links") && request.method == reqwest::Method::POST
            {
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
        let job = index
            .refresh_project("p1", "acct-1", client.clone())
            .unwrap();
        assert!(index.finish(job.run()));
        assert!(index.session_link("p1", "s-1").unwrap().synced);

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
}
