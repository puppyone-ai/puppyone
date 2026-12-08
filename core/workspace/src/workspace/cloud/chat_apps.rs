//! A project's Cloud Agent in Telegram, Slack and WeCom chats: the chats it is
//! in, the one-time links that let a chat knock, and the manager's changes.
//! Contract: `puppyone-cloud` `/api/v1/projects/{project}/chat-apps` (09-chat-apps.md).
//! Reading needs AGENT_READ; everything else AGENT_MANAGE. No route returns a
//! customer secret, and none is kept here after it is sent.
use super::services::{Result, Transport, decode, segment};
use crate::cloud::auth::model::ApiRequest;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Telegram,
    Slack,
    Wecom,
}
impl Platform {
    pub const ALL: [Platform; 3] = [Self::Telegram, Self::Slack, Self::Wecom];
    pub fn wire(self) -> &'static str {
        match self {
            Self::Telegram => "telegram",
            Self::Slack => "slack",
            Self::Wecom => "wecom",
        }
    }
    /// The app's own name; not translated.
    pub fn name(self) -> &'static str {
        match self {
            Self::Telegram => "Telegram",
            Self::Slack => "Slack",
            Self::Wecom => "WeCom",
        }
    }
}

/// A rule this build does not know reads as the strictest one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhoCanAsk {
    Anyone,
    /// Slack: people in the channel whose PuppyOne account (matched by
    /// email) is a member of this project.
    Members,
    #[serde(other)]
    Owner,
}
impl WhoCanAsk {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Members => "members",
            Self::Anyone => "anyone",
        }
    }
    /// The choices a chat of `platform` offers, in the order shown.
    pub fn choices(platform: Platform) -> &'static [WhoCanAsk] {
        match platform {
            Platform::Slack => &[Self::Members, Self::Owner, Self::Anyone],
            _ => &[Self::Owner, Self::Anyone],
        }
    }
}

/// The language it speaks in a chat: Chinese, or English for every other.
pub fn chat_locale(code: &str) -> &'static str {
    if code.starts_with("zh") { "zh" } else { "en" }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stopped {
    OwnerLeft,
    RemovedThere,
    /// A reason from a newer Cloud: stopped, for a reason this build cannot name.
    #[serde(other)]
    Other,
}

/// A list from a newer Cloud may hold kinds this build does not know (another
/// chat app): those entries are left out and the rest still read.
fn known<'de, D, T>(from: D) -> std::result::Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    Ok(Vec::<Value>::deserialize(from)?
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect())
}

fn known_mentions<'de, D>(
    from: D,
) -> std::result::Result<std::collections::HashMap<Platform, String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(
        std::collections::HashMap::<String, String>::deserialize(from)?
            .into_iter()
            .filter_map(|(platform, mention)| {
                serde_json::from_value(Value::String(platform))
                    .ok()
                    .map(|platform| (platform, mention))
            })
            .collect(),
    )
}

fn known_scopes<'de, D>(
    from: D,
) -> std::result::Result<std::collections::HashMap<Platform, Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(
        std::collections::HashMap::<String, Vec<String>>::deserialize(from)?
            .into_iter()
            .filter_map(|(platform, scopes)| {
                serde_json::from_value(Value::String(platform))
                    .ok()
                    .map(|platform| (platform, scopes))
            })
            .collect(),
    )
}

fn yes() -> bool {
    true
}

/// One group, channel or direct chat the Agent is in, or asking to join.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Chat {
    pub id: String,
    pub platform: Platform,
    #[serde(default)]
    pub connection_id: Option<String>,
    pub chat_kind: String,
    pub display_name: String,
    /// WeCom: the code the knock carried ("WeCom group · sent 482731").
    #[serde(default)]
    pub knock_hint: Option<String>,
    /// `asking` until a manager allows it, then `active`.
    pub state: String,
    pub enabled: bool,
    pub owner_user_id: String,
    #[serde(default)]
    pub owner_name: Option<String>,
    /// The owner's own account in the chat is known (it brought the chat in).
    /// After a take over it is not, and "only the owner" lets nobody ask.
    #[serde(default = "yes")]
    pub owner_known: bool,
    pub who_can_ask: WhoCanAsk,
    /// Minutes per UTC day; none is no limit.
    #[serde(default)]
    pub daily_limit_units: Option<u32>,
    #[serde(default)]
    pub stopped_reason: Option<Stopped>,
    #[serde(default)]
    pub used_today_units: u32,
    #[serde(default)]
    pub working: bool,
    /// The space ran out of Agent hours on this chat's last question.
    #[serde(default)]
    pub no_hours: bool,
    #[serde(default)]
    pub last_activity_at: Option<String>,
    /// Slack workspace / WeCom bot name.
    #[serde(default)]
    pub workspace_name: Option<String>,
    /// Actual OAuth scopes granted to this chat's workspace connection (e.g. Slack `files:read`).
    #[serde(default)]
    pub granted_scopes: Vec<String>,
    /// The language it speaks there (`en` or `zh`); none from an older Cloud.
    #[serde(default)]
    pub locale: Option<String>,
}
impl Chat {
    pub fn asking(&self) -> bool {
        self.state == "asking"
    }
    pub fn group(&self) -> bool {
        self.chat_kind != "dm"
    }
    pub fn limit_reached(&self) -> bool {
        self.daily_limit_units
            .is_some_and(|limit| self.used_today_units >= limit)
    }
    pub fn has_scope(&self, scope: &str) -> bool {
        self.granted_scopes.iter().any(|s| s == scope)
    }
}

/// A Slack workspace or WeCom bot this space installed.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Connection {
    pub id: String,
    pub platform: Platform,
    pub display_name: String,
    /// `pending`, `active`, `failed`, `displaced` or `revoked`.
    pub status: String,
    /// This person is known in it (Slack: installed it themselves).
    #[serde(default)]
    pub linked_me: bool,
    /// Actual OAuth scopes recorded when this connection was installed/refreshed.
    #[serde(default)]
    pub granted_scopes: Vec<String>,
}
impl Connection {
    pub fn has_scope(&self, scope: &str) -> bool {
        self.granted_scopes.iter().any(|s| s == scope)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Chats {
    #[serde(default)]
    pub can_manage: bool,
    #[serde(default, deserialize_with = "known")]
    pub conversations: Vec<Chat>,
    #[serde(default, deserialize_with = "known")]
    pub connections: Vec<Connection>,
    /// Apps this deployment has switched on; none means the feature is off.
    #[serde(default, deserialize_with = "known")]
    pub platforms: Vec<Platform>,
    /// How people mention it in each app (Telegram: the bot's username).
    #[serde(default, deserialize_with = "known_mentions")]
    pub mentions: std::collections::HashMap<Platform, String>,
    /// What a workspace must have granted for everything to work (Slack);
    /// none from an older Cloud.
    #[serde(default, deserialize_with = "known_scopes")]
    pub required_scopes: std::collections::HashMap<Platform, Vec<String>>,
}

/// One channel of a Slack workspace, to pick from.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SlackChannel {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub private: bool,
    /// The app is in it already.
    #[serde(default)]
    pub member: bool,
    /// People in it, when Slack says.
    #[serde(default)]
    pub members: Option<u32>,
    /// It is in a project's chats already: this one (`here`) or another.
    #[serde(default)]
    pub bound: Option<Bound>,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Bound {
    #[serde(default)]
    pub here: bool,
    #[serde(default)]
    pub state: Option<String>,
    /// PuppyOne was removed from the channel there; picking it brings the
    /// chat back ("Add again"). False from an older Cloud.
    #[serde(default)]
    pub removed: bool,
    #[serde(default)]
    pub conversation_id: Option<String>,
}

/// A workspace's channels (public ones, and the private ones it is in).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct SlackChannels {
    pub connection_id: String,
    pub workspace_name: String,
    #[serde(default)]
    pub channels: Vec<SlackChannel>,
    /// False when a very large workspace was cut short.
    #[serde(default = "yes")]
    pub complete: bool,
    /// Scopes this workspace still has to grant (it reconnects for them).
    #[serde(default)]
    pub missing_scopes: Vec<String>,
}

/// One Cloud Agent session that originated from (and optionally syncs with) a chat thread.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SessionLink {
    pub thread_id: String,
    pub conversation_id: String,
    pub session_id: String,
    pub platform: Platform,
    pub chat_name: String,
    pub chat_kind: String,
    pub synced: bool,
    #[serde(default)]
    pub muted: bool,
    #[serde(default = "yes")]
    pub active: bool,
    /// True when the signed-in user can also approve pending tool calls directly
    /// inside the linked chat (Slack owner with a linked Slack account).
    #[serde(default)]
    pub can_approve_in_chat: bool,
}

/// Attribution for one Run submitted from a chat app.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RunOrigin {
    pub run_id: String,
    pub session_id: String,
    pub platform: Platform,
    #[serde(default)]
    pub asker_label: Option<String>,
    pub chat_name: String,
}

/// Project-wide chat-origin sessions and IM-originated Run attributions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct ChatSessions {
    #[serde(default)]
    pub can_manage: bool,
    #[serde(default, deserialize_with = "known")]
    pub sessions: Vec<SessionLink>,
    #[serde(default, deserialize_with = "known")]
    pub runs: Vec<RunOrigin>,
}

/// Where one wait for a chat stands.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Link {
    pub id: String,
    pub purpose: String,
    pub platform: Platform,
    #[serde(default)]
    pub connection_id: Option<String>,
    pub expires_at: String,
    /// `waiting`, `knocked`, `done` (Slack installed), `failed` (Slack install
    /// failed) or `expired`.
    pub state: String,
    /// When `state == "failed"`: `taken`, `cancelled`, `expired`, or `slack_error`.
    #[serde(default)]
    pub failure: Option<String>,
    /// Slack workspace name involved in the failure, when known (`taken`, `cancelled`).
    #[serde(default)]
    pub failure_team: Option<String>,
    #[serde(default)]
    pub conversation: Option<Chat>,
    #[serde(default)]
    pub connection: Option<Connection>,
}

/// What starting gives back: the wait and the one thing to do with it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Started {
    pub link: Link,
    /// Telegram: `group` and `dm` links that carry the code.
    #[serde(default)]
    pub links: Option<TelegramLinks>,
    /// WeCom: the six digits to send in the group.
    #[serde(default)]
    pub code: Option<String>,
    /// Slack: the line to send in the channel.
    #[serde(default)]
    pub invite: Option<String>,
    /// Slack: the browser page that installs the app.
    #[serde(default)]
    pub install_url: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct TelegramLinks {
    pub group: String,
    pub dm: String,
}

/// A change to one chat; only what is set is sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Change {
    pub enabled: Option<bool>,
    pub who_can_ask: Option<WhoCanAsk>,
    /// `Some(None)` is no limit.
    pub daily_limit_units: Option<Option<u32>>,
    pub display_name: Option<String>,
    /// `en` or `zh`.
    pub locale: Option<&'static str>,
}
impl Change {
    fn body(&self) -> Value {
        let mut body = Map::new();
        if let Some(enabled) = self.enabled {
            body.insert("enabled".into(), enabled.into());
        }
        if let Some(who) = self.who_can_ask {
            body.insert("who_can_ask".into(), who.wire().into());
        }
        if let Some(limit) = self.daily_limit_units {
            body.insert("daily_limit_units".into(), json!(limit));
        }
        if let Some(name) = &self.display_name {
            body.insert("display_name".into(), name.trim().into());
        }
        if let Some(locale) = self.locale {
            body.insert("locale".into(), locale.into());
        }
        Value::Object(body)
    }
}

/// Links only go to the app's own pages, or to a loopback development
/// stand-in (the same rule the Cloud endpoints follow): anything else is not
/// opened.
pub fn trusted_link(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| match (u.scheme(), u.host_str()) {
        ("https", Some(h)) => h == "t.me" || h == "slack.com" || h.ends_with(".slack.com"),
        ("http", Some(h)) => h == "127.0.0.1" || h == "localhost",
        _ => false,
    })
}

#[derive(Clone)]
pub struct Client {
    transport: Arc<dyn Transport>,
}
impl Client {
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self { transport }
    }
    fn send(&self, method: Method, path: String, body: Option<Value>) -> Result<Value> {
        self.transport.request(ApiRequest {
            method,
            path,
            query: vec![],
            body,
            idempotency_key: None,
        })
    }
    fn base(project: &str) -> Result<String> {
        Ok(format!("/projects/{}/chat-apps", segment(project)?))
    }
    pub fn chats(&self, project: &str) -> Result<Chats> {
        decode(self.send(Method::GET, Self::base(project)?, None)?, "chats")
    }
    pub fn sessions(&self, project: &str) -> Result<ChatSessions> {
        let path = format!("{}/sessions", Self::base(project)?);
        decode(self.send(Method::GET, path, None)?, "chat sessions")
    }
    pub fn set_sync(&self, project: &str, session_id: &str, synced: bool) -> Result<SessionLink> {
        let path = format!(
            "{}/sessions/{}/sync",
            Self::base(project)?,
            segment(session_id)?
        );
        decode(
            self.send(Method::PATCH, path, Some(json!({"synced": synced})))?,
            "chat session",
        )
    }
    /// Telegram and WeCom wait for a knock; Slack installs once per
    /// workspace (no connection) or waits in an installed one.
    pub fn start(
        &self,
        project: &str,
        platform: Platform,
        connection: Option<&str>,
    ) -> Result<Started> {
        let mut body = json!({"platform": platform.wire()});
        if let Some(connection) = connection {
            body["connection_id"] = segment(connection)?.into();
        }
        let path = format!("{}/links", Self::base(project)?);
        decode(self.send(Method::POST, path, Some(body))?, "chat link")
    }
    pub fn link(&self, project: &str, link: &str) -> Result<Link> {
        let path = format!("{}/links/{}", Self::base(project)?, segment(link)?);
        decode(self.send(Method::GET, path, None)?, "chat link")
    }
    /// WeCom: the bot's ID and secret, sent once and never read back.
    pub fn connect(&self, project: &str, bot_id: &str, secret: &str) -> Result<Connection> {
        let path = format!("{}/connections", Self::base(project)?);
        let body = json!({"platform": "wecom", "bot_id": bot_id.trim(), "secret": secret.trim()});
        decode(
            self.send(Method::POST, path, Some(body))?,
            "chat connection",
        )
    }
    /// Slack: the channels of an installed workspace, to pick one from.
    pub fn channels(&self, project: &str, connection: &str) -> Result<SlackChannels> {
        let path = format!(
            "{}/connections/{}/channels",
            Self::base(project)?,
            segment(connection)?
        );
        decode(self.send(Method::GET, path, None)?, "slack channels")
    }
    /// Slack: the Agent joins `channel` and is in it at once (no knock).
    pub fn bind(
        &self,
        project: &str,
        connection: &str,
        channel: &str,
        who_can_ask: WhoCanAsk,
        locale: &str,
    ) -> Result<Chat> {
        let path = format!("{}/conversations", Self::base(project)?);
        let body = json!({
            "platform": "slack",
            "connection_id": segment(connection)?,
            "channel_id": segment(channel)?,
            "who_can_ask": who_can_ask.wire(),
            "locale": chat_locale(locale),
        });
        decode(self.send(Method::POST, path, Some(body))?, "chat")
    }
    pub fn decide(&self, project: &str, chat: &str, allow: bool) -> Result<Chat> {
        let path = format!(
            "{}/conversations/{}/decision",
            Self::base(project)?,
            segment(chat)?
        );
        let decision = if allow { "allow" } else { "deny" };
        decode(
            self.send(Method::POST, path, Some(json!({"decision": decision})))?,
            "chat",
        )
    }
    pub fn change(&self, project: &str, chat: &str, change: &Change) -> Result<Chat> {
        let path = format!("{}/conversations/{}", Self::base(project)?, segment(chat)?);
        decode(self.send(Method::PATCH, path, Some(change.body()))?, "chat")
    }
    pub fn take_over(&self, project: &str, chat: &str) -> Result<Chat> {
        let path = format!(
            "{}/conversations/{}/owner",
            Self::base(project)?,
            segment(chat)?
        );
        decode(self.send(Method::POST, path, None)?, "chat")
    }
    pub fn remove(&self, project: &str, chat: &str) -> Result<()> {
        let path = format!("{}/conversations/{}", Self::base(project)?, segment(chat)?);
        self.send(Method::DELETE, path, None).map(drop)
    }
}

#[cfg(test)]
mod unit_tests {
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
}
