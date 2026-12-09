//! GPUI shell for workspace Cloud Agents (`CloudAgents`), delegating all state
//! transitions, invite flow, and job descriptions to
//! `po_session::features::cloud::workspace_agents_store::CloudAgentsCore`.
#[cfg(test)]
use crate::workspace::cloud::{agents, services::Error};
use crate::{
    features::{cloud::account, source_control::relative_time},
    localization::{t as tr, tf},
    workspace::cloud::{
        agents::{Client, WorkspaceAgent},
        services,
    },
};
use gpui::*;
#[allow(unused_imports)]
pub use po_session::features::cloud::workspace_agents_store::{
    AgentsEffects, AgentsScope, CONNECT_WAIT, COPIED_FLASH, CloudAgentsCore, CopyStatus,
    DONE_SHOWN, INVITE_WAIT, Invite, InvitePhase, Opener, REFRESH, WAITING_REFRESH, connected,
    scope_key,
};
use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
    time::Duration,
};

/// `workspaceAgentStatus`: the server lists recent sessions only, so an
/// empty history means "nothing recent", never "never".
pub fn status(agent: &WorkspaceAgent, now_secs: i64) -> Option<String> {
    if agent.active {
        return Some(if agent.busy {
            tr("cloud.share.agent.status.active").to_string()
        } else {
            tr("native.agents.thinking").to_string()
        });
    }
    if !agent.activity_known {
        return None;
    }
    Some(match &agent.last_active_at {
        Some(at) => tf(
            "cloud.share.agent.status.lastActive",
            &[(
                "time",
                relative_time(at, now_secs).unwrap_or_default().into(),
            )],
        ),
        None => tr("cloud.share.agent.status.none").to_string(),
    })
}

pub struct CloudAgents {
    core: CloudAgentsCore,
    poll: Option<Task<()>>,
    invite_timer: Option<Task<()>>,
    fresh_timer: Option<Task<()>>,
    ticker: Option<Task<()>>,
    done_timer: Option<Task<()>>,
}

impl Deref for CloudAgents {
    type Target = CloudAgentsCore;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl DerefMut for CloudAgents {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}

impl CloudAgents {
    pub fn new() -> Self {
        Self {
            core: CloudAgentsCore::new(),
            poll: None,
            invite_timer: None,
            fresh_timer: None,
            ticker: None,
            done_timer: None,
        }
    }

    fn drive(&mut self, fx: AgentsEffects, cx: &mut Context<Self>) {
        if let Some(text) = fx.clipboard {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
        if let Some(poll) = fx.poll {
            self.apply_poll(poll, cx);
        }
        if let Some(fresh) = fx.fresh_timer {
            self.fresh_timer = fresh.map(|delay| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = this.update(cx, |s, cx| {
                        let fx = s.core.on_fresh_timer();
                        s.drive(fx, cx);
                    });
                })
            });
        }
        if let Some(invite) = fx.invite_timer {
            self.invite_timer = invite.map(|delay| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = this.update(cx, |s, cx| {
                        let fx = s.core.on_invite_timer();
                        s.drive(fx, cx);
                    });
                })
            });
        }
        if fx.sync_ticker {
            self.sync_ticker(cx);
        }
        if fx.sync_done_timer {
            self.sync_done_timer(cx);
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

    fn apply_poll(&mut self, interval: Option<Duration>, cx: &mut Context<Self>) {
        let Some(interval) = interval else {
            self.poll = None;
            return;
        };
        self.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(interval).await;
                if this
                    .update(cx, |s, cx| {
                        if s.core.is_visible() {
                            s.refresh(cx);
                        }
                    })
                    .is_err()
                {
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
        if self.ticker.is_some() {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
    }

    fn sync_done_timer(&mut self, cx: &mut Context<Self>) {
        let Some(left) = self.core.next_done_delay(crate::clock::now_ms()) else {
            self.done_timer = None;
            return;
        };
        self.done_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(left).await;
            let _ = this.update(cx, |s, cx| {
                let fx = s.core.on_done_timer(crate::clock::now_ms());
                s.drive(fx, cx);
            });
        }));
    }

    /// The hosted Project at its root for the signed-in account
    /// (`agentTarget`); a scope change forgets everything.
    pub fn sync(
        &mut self,
        project: Option<(&str, &str)>,
        dialog_open: bool,
        cx: &mut Context<Self>,
    ) {
        let target = project.and_then(|(project, name)| {
            let (broker, binding) = account::broker_and_binding(cx)?;
            let key = scope_key(
                binding.environment.api(),
                &binding.user,
                binding.epoch,
                project,
            );
            Some((key, project, name, broker, binding))
        });
        if self.core.is_fixture() {
            self.set_dialog_open(dialog_open, cx);
            return;
        }
        let key = target.as_ref().map(|t| t.0.clone());
        if key.as_deref() != self.core.scope_key() {
            let scope = target.map(|(key, project, name, broker, binding)| AgentsScope {
                fixture: false,
                key,
                project: project.to_owned(),
                project_name: name.to_owned(),
                api: binding.environment.api().to_string(),
                client: Client::new(Arc::new(services::BrokerTransport {
                    broker,
                    binding,
                    cancel: Default::default(),
                })),
            });
            let fx = self.core.attach(scope);
            self.drive(fx, cx);
        } else if let Some((_, name)) = project {
            self.core.set_project_name(name);
        }
        self.set_dialog_open(dialog_open, cx);
    }

    /// Tests and captures: a Project read through `client`.
    #[cfg(any(test, feature = "dev-capture"))]
    pub fn attach_client(
        &mut self,
        project: &str,
        name: &str,
        client: Client,
        cx: &mut Context<Self>,
    ) {
        let fx = self.core.attach(Some(AgentsScope {
            fixture: true,
            key: format!("fixture\n{project}"),
            project: project.into(),
            project_name: name.into(),
            api: "https://api.puppyone.ai/api/v1".into(),
            client,
        }));
        self.drive(fx, cx);
    }

    fn attach(&mut self, scope: Option<AgentsScope>, cx: &mut Context<Self>) {
        let fx = self.core.attach(scope);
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

    #[cfg(feature = "dev-capture")]
    pub fn capture_done(&mut self, id: &str, cx: &mut Context<Self>) {
        let fx = self.core.capture_done(id, crate::clock::now_ms());
        self.drive(fx, cx);
    }

    pub fn open(&mut self, opener: Opener, cx: &mut Context<Self>) {
        let fx = self.core.open(opener);
        self.drive(fx, cx);
    }

    pub fn open_roster(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.open_roster();
        self.drive(fx, cx);
    }

    pub fn start_invite(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.start_invite();
        self.drive(fx, cx);
    }

    pub fn close_invite(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.close_invite();
        self.drive(fx, cx);
    }

    pub fn reset_invite(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.reset_invite();
        self.drive(fx, cx);
    }

    #[cfg(feature = "dev-capture")]
    pub fn capture_lapse(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.capture_lapse();
        self.drive(fx, cx);
    }

    #[cfg(feature = "dev-capture")]
    pub fn capture_overdue(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.capture_overdue();
        self.drive(fx, cx);
    }

    pub fn copy_invite(&mut self, cx: &mut Context<Self>) {
        let fx = self.core.copy_invite();
        self.drive(fx, cx);
    }

    pub fn decide(&mut self, request: &str, allow: bool, cx: &mut Context<Self>) {
        let fx = self.core.decide(request, allow);
        self.drive(fx, cx);
    }

    pub fn confirm_remove(&mut self, agent: Option<String>, cx: &mut Context<Self>) {
        let fx = self.core.confirm_remove(agent);
        self.drive(fx, cx);
    }

    pub fn remove(&mut self, agent: &str, cx: &mut Context<Self>) {
        let fx = self.core.remove(agent);
        self.drive(fx, cx);
    }
}

/// Captures: a project with Agents at work, at rest and one asking to join;
/// `roster`, nobody asking; `thinking`, the same with Claude Code between
/// commands; `done`, with it just stopped; `empty`, nobody yet; `invite`, nobody yet until
/// the message goes out, then Claude Code asks to join and, allowed, is in;
/// `invite-connecting`, the same, but allowed it never reaches the workspace.
#[cfg(feature = "dev-capture")]
pub fn lab_client(variant: &str) -> Client {
    use crate::{cloud::auth::model::ApiRequest, workspace::cloud::services::Transport};
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicU8, Ordering};
    struct Lab(String, AtomicU8);
    impl Transport for Lab {
        fn request(&self, request: ApiRequest) -> services::Result<Value> {
            let ago = |secs: i64| {
                chrono::DateTime::from_timestamp_millis(crate::clock::now_ms() - secs * 1000)
                    .unwrap_or_default()
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
            };
            let agent = |id: &str, name: &str, admission: &str| {
                json!({"id": id, "name": name, "admission": admission, "grant_id": format!("g-{id}"),
                    "connected_at": ago(86_400), "expires_at": "2026-12-04T00:00:00Z"})
            };
            if request.method == reqwest::Method::GET && request.path.ends_with("/workbench") {
                return Ok(json!({"workspace": {"id": "wb-lab"}}));
            }
            if request.method == reqwest::Method::POST && request.path.ends_with("/agent-links") {
                self.1.fetch_max(1, Ordering::SeqCst);
                return Ok(json!({"agent_url": "https://api.puppyone.ai/agent/pai_lab0123456789"}));
            }
            if request.path.ends_with("/decision") {
                self.1.store(2, Ordering::SeqCst);
                return Ok(json!({}));
            }
            let invite = self.0.starts_with("invite");
            if invite && request.path.ends_with("/agent-links") {
                return Ok(match self.1.load(Ordering::SeqCst) {
                    0 => json!({"links": [], "connections": [], "pending": []}),
                    1 => json!({"links": [], "connections": [], "pending": [{"id": "knock",
                        "name": "Claude Code", "avatar": "claude", "admission": "sign_in",
                        "requested_at": ago(5), "expires_at": ago(-595)}]}),
                    _ => {
                        json!({"links": [], "connections": [agent("claude", "Claude Code", "sign_in")],
                        "pending": []})
                    }
                });
            }
            Ok(
                if request.path.ends_with("/access/sessions") && self.0 == "invite-connecting" {
                    json!([])
                } else if request.path.ends_with("/access/sessions") {
                    let (running, last) = match self.0.as_str() {
                        "thinking" => (0, ago(60)),
                        "done" => (0, ago(200)),
                        _ => (1, ago(5)),
                    };
                    json!([
                        {"grant_id": "g-claude", "state": "active", "created_at": ago(900),
                            "closed_at": null, "lease_until": ago(-60), "commands_running": running,
                            "last_command_at": last},
                        {"grant_id": "g-codex", "state": "closed", "created_at": ago(301),
                            "closed_at": ago(300), "lease_until": ago(270)},
                    ])
                } else if self.0 == "empty" {
                    json!({"links": [], "connections": [], "pending": []})
                } else {
                    json!({
                        "links": [],
                        "connections": [
                            agent("claude", "Claude Code", "sign_in"),
                            agent("codex", "Codex", "link"),
                            agent("cursor", "Cursor", "sign_in"),
                            agent("helper", "Research helper", "sign_in"),
                        ],
                        "pending": if matches!(self.0.as_str(), "roster" | "thinking" | "done") {
                            json!([])
                        } else { json!([{"id": "robo",
                            "name": "Robo", "avatar": "other", "admission": "sign_in",
                            "requested_at": ago(60), "expires_at": ago(-540)}]) },
                    })
                },
            )
        }
    }
    Client::new(Arc::new(Lab(variant.to_owned(), AtomicU8::new(0))))
}
impl Default for CloudAgents {
    fn default() -> Self {
        Self::new()
    }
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

    #[derive(Default)]
    struct Server {
        connections: Mutex<Value>,
        sessions: Mutex<Option<Value>>,
        pending: Mutex<Option<Value>>,
        denied: Mutex<bool>,
        offline: Mutex<bool>,
        /// The sessions cannot be read; the list still can.
        sessions_down: Mutex<bool>,
        /// Answers and removals do not go through.
        refuse_changes: Mutex<bool>,
        /// The next invite is not made, for this reason.
        link_failure: Mutex<Option<Error>>,
        calls: Mutex<Vec<String>>,
        /// What every write carried, in order.
        writes: Mutex<Vec<(String, Value)>>,
    }
    impl Transport for Server {
        fn request(&self, request: ApiRequest) -> services::Result<Value> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("{} {}", request.method, request.path));
            if request.method != reqwest::Method::GET {
                self.writes.lock().unwrap().push((
                    request.path.clone(),
                    request.body.clone().unwrap_or(Value::Null),
                ));
            }
            let change = request.path.ends_with("/decision") || request.path.contains("/grants/");
            if change && *self.refuse_changes.lock().unwrap() {
                return Err(Error::Unavailable);
            }
            if request.path.ends_with("/agent-links")
                && request.method == reqwest::Method::POST
                && let Some(error) = self.link_failure.lock().unwrap().take()
            {
                return Err(error);
            }
            if request.path.ends_with("/agent-links") && request.method == reqwest::Method::GET {
                if *self.denied.lock().unwrap() {
                    return Err(Error::Status(403));
                }
                if *self.offline.lock().unwrap() {
                    return Err(Error::Unavailable);
                }
                let mut inventory =
                    json!({"links": [], "connections": self.connections.lock().unwrap().clone()});
                if let Some(pending) = self.pending.lock().unwrap().clone() {
                    inventory["pending"] = pending;
                }
                return Ok(inventory);
            }
            if request.path.ends_with("/access/sessions") {
                if *self.sessions_down.lock().unwrap() {
                    return Err(Error::Unavailable);
                }
                return Ok(self.sessions.lock().unwrap().clone().unwrap_or(json!([])));
            }
            if request.path.ends_with("/workbench") {
                return Ok(json!({"workspace": {"id": "wb"}}));
            }
            if request.path.ends_with("/agent-links") {
                return Ok(json!({"agent_url": "https://api.puppyone.ai/agent/x"}));
            }
            Ok(Value::Null)
        }
    }
    impl Server {
        fn lists(&self) -> usize {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| c.starts_with("GET") && c.ends_with("/agent-links"))
                .count()
        }
        fn reads_of(&self, project: &str) -> usize {
            let list = format!("GET /projects/{project}/agent-links");
            self.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|c| **c == list)
                .count()
        }
        /// Each answer given, as `request:decision`.
        fn decisions(&self) -> Vec<String> {
            self.writes
                .lock()
                .unwrap()
                .iter()
                .filter_map(|(path, body)| {
                    let id = path.strip_prefix("/agent-links/connections/")?;
                    let id = id.strip_suffix("/decision")?;
                    Some(format!("{id}:{}", body["decision"].as_str()?))
                })
                .collect()
        }
        /// The secret of every invite asked for.
        fn secrets(&self) -> Vec<String> {
            self.writes
                .lock()
                .unwrap()
                .iter()
                .filter(|(path, _)| path.ends_with("/agent-links"))
                .filter_map(|(_, body)| body["secret"].as_str().map(str::to_owned))
                .collect()
        }
    }
    fn ids(agents: &Entity<CloudAgents>, cx: &mut TestAppContext) -> Vec<String> {
        agents.read_with(cx, |a, _| {
            a.agents.iter().map(|a| a.agent.id.clone()).collect()
        })
    }
    fn asked(agents: &Entity<CloudAgents>, cx: &mut TestAppContext) -> Vec<String> {
        agents.read_with(cx, |a, _| a.requests.iter().map(|r| r.id.clone()).collect())
    }
    fn agent(id: &str) -> Value {
        json!({"id": id, "name": "Claude Code", "admission": "sign_in", "grant_id": format!("g-{id}"),
            "connected_at": "2026-10-30T12:00:00Z", "expires_at": null})
    }
    fn setup(cx: &mut TestAppContext) -> (Arc<Server>, Entity<CloudAgents>) {
        let server = Arc::new(Server::default());
        *server.connections.lock().unwrap() = json!([agent("c1")]);
        let agents = cx.new(|_| CloudAgents::new());
        let client = Client::new(server.clone());
        agents.update(cx, |a, cx| a.attach_client("p1", "Docs", client, cx));
        cx.run_until_parked();
        (server, agents)
    }

    /// The host, the account, its sign-in generation and the Project each
    /// make a scope of their own.
    #[test]
    fn every_part_of_the_identity_makes_its_own_scope() {
        let key = scope_key("https://api.puppyone.ai/api/v1", "alice", 1, "p1");
        for other in [
            scope_key("https://other.puppyone.ai/api/v1", "alice", 1, "p1"),
            scope_key("https://api.puppyone.ai/api/v1", "bob", 1, "p1"),
            scope_key("https://api.puppyone.ai/api/v1", "alice", 2, "p1"),
            scope_key("https://api.puppyone.ai/api/v1", "alice", 1, "p2"),
        ] {
            assert_ne!(key, other);
        }
    }

    /// `workspaceAgentStatus`: working now, or thinking between commands;
    /// when it last worked, nothing recent, and nothing at all when its
    /// sessions could not be read.
    #[test]
    fn the_status_says_when_an_agent_last_worked() {
        let now = 1_793_361_600; // 2026-10-30T12:00:00Z
        let one = |active: bool, last: Option<i64>, known: bool| WorkspaceAgent {
            agent: serde_json::from_value(agent("c1")).unwrap(),
            active,
            busy: active,
            last_active_at: last.map(|ago| {
                chrono::DateTime::from_timestamp(now - ago, 0)
                    .unwrap()
                    .to_rfc3339()
            }),
            activity_known: known,
        };
        assert_eq!(
            status(&one(true, None, true), now).as_deref(),
            Some("Working now")
        );
        let thinking = WorkspaceAgent {
            busy: false,
            ..one(true, Some(60), true)
        };
        assert_eq!(status(&thinking, now).as_deref(), Some("Thinking"));
        assert_eq!(
            status(&one(false, Some(300), true), now).as_deref(),
            Some("Last worked 5 minutes ago")
        );
        assert_eq!(
            status(&one(false, None, true), now).as_deref(),
            Some("No recent work")
        );
        assert_eq!(status(&one(false, None, false), now), None);
    }

    #[gpui::test]
    fn the_header_keeps_up_with_who_is_here(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        agents.read_with(cx, |a, _| {
            assert!(a.manageable);
            assert_eq!(a.agents[0].agent.name, "Claude Code");
        });
        // An Agent asking to join appears on the next poll.
        *server.pending.lock().unwrap() = Some(json!([{"id": "r1", "name": "Codex",
            "admission": "sign_in", "requested_at": "2026-10-30T12:00:00Z",
            "expires_at": "2026-10-30T12:10:00Z"}]));
        cx.executor().advance_clock(REFRESH);
        cx.run_until_parked();
        agents.read_with(cx, |a, _| assert_eq!(a.requests[0].name, "Codex"));
        // A bad network keeps what is known.
        *server.offline.lock().unwrap() = true;
        cx.executor().advance_clock(REFRESH);
        cx.run_until_parked();
        agents.read_with(cx, |a, _| assert_eq!(a.agents.len(), 1));
        // Not the owner: everything goes and the asking stops.
        *server.offline.lock().unwrap() = false;
        *server.denied.lock().unwrap() = true;
        cx.executor().advance_clock(REFRESH);
        cx.run_until_parked();
        let calls = server.lists();
        agents.read_with(cx, |a, _| {
            assert!(a.agents.is_empty() && a.requests.is_empty() && !a.manageable)
        });
        cx.executor().advance_clock(REFRESH * 3);
        cx.run_until_parked();
        assert_eq!(server.lists(), calls);
    }

    #[gpui::test]
    fn an_open_card_or_a_waiting_invite_asks_every_three_seconds(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        let calls = server.lists();
        cx.executor().advance_clock(WAITING_REFRESH);
        cx.run_until_parked();
        assert_eq!(server.lists(), calls);
        agents.update(cx, |a, cx| a.set_dialog_open(true, cx));
        cx.run_until_parked();
        let calls = server.lists();
        cx.executor().advance_clock(WAITING_REFRESH);
        cx.run_until_parked();
        assert_eq!(server.lists(), calls + 1);
        // A hidden window is not polled, and catches up when it returns.
        agents.update(cx, |a, cx| a.set_visible(false, cx));
        let calls = server.lists();
        cx.executor().advance_clock(WAITING_REFRESH * 5);
        cx.run_until_parked();
        assert_eq!(server.lists(), calls);
        agents.update(cx, |a, cx| a.set_visible(true, cx));
        cx.run_until_parked();
        assert_eq!(server.lists(), calls + 1);
        // Nobody waiting any more: back to every ten seconds.
        agents.update(cx, |a, cx| a.set_dialog_open(false, cx));
        cx.run_until_parked();
        let calls = server.lists();
        cx.executor().advance_clock(WAITING_REFRESH);
        cx.run_until_parked();
        assert_eq!(server.lists(), calls);
        cx.executor().advance_clock(REFRESH - WAITING_REFRESH);
        cx.run_until_parked();
        assert_eq!(server.lists(), calls + 1);
    }

    /// `useWorkspaceAgents`: an Agent shows once it is allowed and goes once
    /// it is removed, at once when asked rather than at the next poll; so do
    /// the Agents asking to join. One whose activity could not be read is
    /// still listed. Without a target nothing is asked, and whatever the
    /// last one held goes with it (signing out ends a waiting request too).
    #[gpui::test]
    fn the_header_follows_the_list_and_forgets_it_with_the_target(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        *server.connections.lock().unwrap() = json!([]);
        cx.executor().advance_clock(REFRESH);
        cx.run_until_parked();
        assert!(ids(&agents, cx).is_empty());
        *server.connections.lock().unwrap() = json!([agent("c1")]);
        cx.executor().advance_clock(REFRESH);
        cx.run_until_parked();
        assert_eq!(ids(&agents, cx), ["c1"]);
        // Asked, it reads now.
        *server.connections.lock().unwrap() = json!([]);
        agents.update(cx, |a, cx| a.refresh(cx));
        cx.run_until_parked();
        assert!(ids(&agents, cx).is_empty());
        *server.pending.lock().unwrap() = Some(asking("r1"));
        agents.update(cx, |a, cx| a.refresh(cx));
        cx.run_until_parked();
        assert_eq!(asked(&agents, cx), ["r1"]);
        *server.pending.lock().unwrap() = Some(json!([]));
        agents.update(cx, |a, cx| a.refresh(cx));
        cx.run_until_parked();
        assert!(asked(&agents, cx).is_empty());
        // Its sessions could not be read: listed, its activity unknown.
        *server.connections.lock().unwrap() = json!([agent("c1")]);
        *server.sessions_down.lock().unwrap() = true;
        *server.pending.lock().unwrap() = Some(asking("r2"));
        agents.update(cx, |a, cx| a.refresh(cx));
        cx.run_until_parked();
        agents.read_with(cx, |a, _| {
            assert_eq!(a.agents[0].agent.name, "Claude Code");
            assert!(!a.agents[0].activity_known);
            assert!(!a.checking());
        });
        // The target goes: so do the Agents and the request, and nothing
        // more is asked.
        agents.update(cx, |a, cx| a.attach(None, cx));
        agents.read_with(cx, |a, _| {
            assert!(a.agents.is_empty() && a.requests.is_empty());
            assert!(!a.manageable && !a.checking());
        });
        let calls = server.lists();
        agents.update(cx, |a, cx| a.refresh(cx));
        cx.executor().advance_clock(REFRESH * 3);
        cx.run_until_parked();
        assert_eq!(server.lists(), calls);
    }

    /// `ignores an answer that arrives after a newer one`: what a read
    /// overtaken by a newer one found never shows, not even for a moment.
    #[gpui::test]
    fn an_overtaken_answer_never_shows(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        *server.connections.lock().unwrap() = json!([]);
        agents.update(cx, |a, cx| a.refresh(cx));
        cx.run_until_parked();
        let shown = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = shown.clone();
        cx.update(|cx| {
            cx.observe(&agents, move |a, cx| {
                seen.borrow_mut().push(a.read(cx).agents.len());
            })
            .detach()
        });
        // The first read finds c1, but its answer has not landed when a
        // newer read, which finds nobody, is asked for.
        *server.connections.lock().unwrap() = json!([agent("c1")]);
        let before = server.lists();
        agents.update(cx, |a, cx| a.refresh(cx));
        let executor = cx.executor();
        let dispatcher = executor.dispatcher().as_test().unwrap();
        while server.lists() == before {
            assert!(dispatcher.tick(true), "the first read must run");
        }
        *server.connections.lock().unwrap() = json!([]);
        agents.update(cx, |a, cx| a.refresh(cx));
        cx.run_until_parked();
        assert_eq!(server.lists(), before + 2);
        assert!(!shown.borrow().is_empty());
        assert!(
            shown.borrow().iter().all(|n| *n == 0),
            "{:?}",
            shown.borrow()
        );
        assert!(ids(&agents, cx).is_empty());
    }

    /// Not the owner from the very first read: nothing is listed, nothing
    /// is offered and nothing more is asked.
    #[gpui::test]
    fn a_first_refusal_asks_no_more(cx: &mut TestAppContext) {
        let server = Arc::new(Server::default());
        *server.denied.lock().unwrap() = true;
        let agents = cx.new(|_| CloudAgents::new());
        let client = Client::new(server.clone());
        agents.update(cx, |a, cx| a.attach_client("p1", "Docs", client, cx));
        cx.run_until_parked();
        assert_eq!(server.lists(), 1);
        cx.executor().advance_clock(REFRESH * 2);
        cx.run_until_parked();
        assert_eq!(server.lists(), 1);
        agents.read_with(cx, |a, _| {
            assert!(a.agents.is_empty() && !a.manageable);
            assert!(a.known && !a.checking());
        });
    }

    /// `useAgentRequestAnswer` behind the request card: an answer goes once
    /// and holds both choices until the list moves on to the next request;
    /// one that did not go through says so and can be given again, letting
    /// nobody in. The server dropping a request (expired, or answered
    /// elsewhere) ends it; a bad network does not. A late answer in another
    /// project changes nothing there.
    #[gpui::test]
    fn an_answer_goes_once_and_a_failed_one_can_be_given_again(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        *server.pending.lock().unwrap() = Some(json!([request("r1"), request("r2")]));
        agents.update(cx, |a, cx| a.refresh(cx));
        cx.run_until_parked();
        assert_eq!(asked(&agents, cx), ["r1", "r2"]);
        // Allow, then Deny before it lands: one answer, both choices held.
        *server.pending.lock().unwrap() = Some(asking("r2"));
        agents.update(cx, |a, cx| {
            a.decide("r1", true, cx);
            a.decide("r1", false, cx);
            assert!(a.deciding.contains("r1"));
        });
        cx.run_until_parked();
        assert_eq!(asked(&agents, cx), ["r2"]);
        agents.read_with(cx, |a, _| {
            assert!(a.deciding.is_empty() && !a.decision_failed)
        });
        // Not through: it says so, the request stays and nobody is let in.
        *server.refuse_changes.lock().unwrap() = true;
        agents.update(cx, |a, cx| a.decide("r2", true, cx));
        cx.run_until_parked();
        agents.read_with(cx, |a, _| {
            assert!(a.decision_failed && !a.deciding.contains("r2"));
            assert_eq!(a.agents.len(), 1);
        });
        assert_eq!(asked(&agents, cx), ["r2"]);
        *server.refuse_changes.lock().unwrap() = false;
        *server.pending.lock().unwrap() = Some(json!([]));
        agents.update(cx, |a, cx| a.decide("r2", false, cx));
        cx.run_until_parked();
        assert!(asked(&agents, cx).is_empty());
        agents.read_with(cx, |a, _| assert!(!a.decision_failed));
        assert_eq!(
            server.decisions(),
            ["r1:approve", "r2:approve", "r2:reject"]
        );
        // Dropped by the server: gone without an answer. A bad network
        // keeps the one waiting, still answerable.
        *server.pending.lock().unwrap() = Some(asking("r3"));
        cx.executor().advance_clock(REFRESH);
        cx.run_until_parked();
        assert_eq!(asked(&agents, cx), ["r3"]);
        *server.pending.lock().unwrap() = Some(json!([]));
        cx.executor().advance_clock(REFRESH);
        cx.run_until_parked();
        assert!(asked(&agents, cx).is_empty());
        *server.pending.lock().unwrap() = Some(asking("r4"));
        cx.executor().advance_clock(REFRESH);
        cx.run_until_parked();
        *server.offline.lock().unwrap() = true;
        cx.executor().advance_clock(REFRESH);
        cx.run_until_parked();
        assert_eq!(asked(&agents, cx), ["r4"]);
        agents.read_with(cx, |a, _| assert!(a.deciding.is_empty()));
        assert_eq!(server.decisions().len(), 3);
        // Answered, then another project: the late answer reads nothing.
        *server.offline.lock().unwrap() = false;
        *server.pending.lock().unwrap() = None;
        agents.update(cx, |a, cx| a.decide("r4", false, cx));
        let other = Client::new(server.clone());
        agents.update(cx, |a, cx| a.attach_client("p2", "Other", other, cx));
        cx.run_until_parked();
        assert_eq!(server.reads_of("p2"), 1);
        assert!(asked(&agents, cx).is_empty());
        assert_eq!(server.decisions().len(), 4);
    }

    /// `CloudWorkspaceAgentInvite`'s Copy: nothing is made before it is
    /// pressed — the prompt shows the link to come, masked — and every
    /// press makes an invite of its own. One that could not be made says so
    /// and Copy works again; a refusal says only the owner may, copying
    /// nothing and setting no wait.
    #[gpui::test]
    fn every_copy_makes_its_own_invite_and_a_refusal_copies_nothing(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        agents.update(cx, |a, cx| {
            a.set_dialog_open(true, cx);
            a.open(Opener::Invite, cx)
        });
        agents.read_with(cx, |a, _| {
            assert_eq!(
                a.prompt().unwrap(),
                format!(
                    "Connect to my puppyone project \"Docs\" by following https://api.puppyone.ai/agent/{}",
                    agents::UNMADE
                )
            );
            assert_eq!(a.invite_phase(), InvitePhase::Give);
        });
        assert!(server.secrets().is_empty());
        cx.write_to_clipboard(ClipboardItem::new_string("mine".into()));
        *server.link_failure.lock().unwrap() = Some(Error::Unavailable);
        agents.update(cx, |a, cx| a.copy_invite(cx));
        cx.run_until_parked();
        agents.read_with(cx, |a, _| {
            assert_eq!(a.copy, CopyStatus::Failed);
            assert_eq!(a.invite_phase(), InvitePhase::Give);
            assert!(!a.waiting() && a.made.is_none());
        });
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("mine")
        );
        agents.update(cx, |a, cx| a.copy_invite(cx));
        cx.run_until_parked();
        agents.read_with(cx, |a, _| {
            assert_eq!(a.copy, CopyStatus::Copied);
            assert_eq!(a.invite_phase(), InvitePhase::Waiting);
        });
        agents.update(cx, |a, cx| a.copy_invite(cx));
        cx.run_until_parked();
        let secrets = server.secrets();
        assert_eq!(secrets.len(), 3);
        assert!(secrets[0] != secrets[1] && secrets[1] != secrets[2]);
        // Not the owner: told so, nothing copied, the Header not waiting.
        let (refusing, invite) = setup(cx);
        cx.write_to_clipboard(ClipboardItem::new_string("mine".into()));
        *refusing.link_failure.lock().unwrap() = Some(Error::Status(403));
        invite.update(cx, |a, cx| {
            a.set_dialog_open(true, cx);
            a.open(Opener::Invite, cx);
            a.copy_invite(cx)
        });
        cx.run_until_parked();
        invite.read_with(cx, |a, _| {
            assert_eq!(a.copy, CopyStatus::NotOwner);
            assert!(!a.waiting());
            assert_eq!(a.invite_phase(), InvitePhase::Give);
        });
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("mine")
        );
    }

    fn request(id: &str) -> Value {
        json!({"id": id, "name": "Codex", "admission": "sign_in",
            "requested_at": "2026-10-30T12:00:00Z", "expires_at": "2026-10-30T12:10:00Z"})
    }
    fn asking(id: &str) -> Value {
        json!([request(id)])
    }
    fn phase(agents: &Entity<CloudAgents>, cx: &mut TestAppContext) -> InvitePhase {
        agents.read_with(cx, |a, _| a.invite_phase())
    }
    fn next_poll(cx: &mut TestAppContext) {
        cx.executor().advance_clock(WAITING_REFRESH);
        cx.run_until_parked();
    }

    /// Copying is not the end of it: the message is out, the invite waits
    /// for the Agent with the time it has left, and only the Agent coming
    /// in ends it, on that Agent.
    #[gpui::test]
    fn copying_an_invite_waits_for_a_newcomer(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        agents.update(cx, |a, cx| {
            a.set_dialog_open(true, cx);
            a.open(Opener::Invite, cx);
            a.copy_invite(cx)
        });
        cx.run_until_parked();
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some(
                "Connect to my puppyone project \"Docs\" by following https://api.puppyone.ai/agent/x"
            )
        );
        agents.read_with(cx, |a, _| {
            assert_eq!(a.copy, CopyStatus::Copied);
            assert!(a.waiting() && a.fresh_copy);
            assert_eq!(a.invite_phase(), InvitePhase::Waiting);
            assert_eq!(a.remaining_secs(), INVITE_WAIT.as_secs());
            // The link made, shown without its scheme.
            assert_eq!(a.made.as_deref(), Some("https://api.puppyone.ai/agent/x"));
            assert_eq!(
                a.prompt_parts().map(|(_, link)| link).as_deref(),
                Some("api.puppyone.ai/agent/x")
            );
        });
        // "Copied" gives way to "Copy again"; the same Agents do not end
        // the wait.
        next_poll(cx);
        agents.read_with(cx, |a, _| assert!(!a.fresh_copy && a.waiting()));
        assert_eq!(phase(&agents, cx), InvitePhase::Waiting);
        // An Agent asking to join is answered in the invite.
        *server.pending.lock().unwrap() = Some(asking("r1"));
        next_poll(cx);
        assert_eq!(phase(&agents, cx), InvitePhase::Knocking);
        agents.read_with(cx, |a, _| assert!(!a.waiting()));
        // Let in, it is the one the invite ends on; it is in once it has
        // reached the workspace, which allowing alone does not do.
        *server.pending.lock().unwrap() = None;
        *server.connections.lock().unwrap() = json!([agent("c1"), agent("c2")]);
        next_poll(cx);
        assert_eq!(phase(&agents, cx), InvitePhase::Connecting);
        agents.read_with(cx, |a, _| {
            assert_eq!(a.joined().unwrap().agent.id, "c2");
            assert!(!a.connect_overdue());
        });
        *server.sessions.lock().unwrap() = Some(json!([{"grant_id": "g-c2", "state": "closed",
            "created_at": "2026-10-30T12:00:00Z", "closed_at": "2026-10-30T12:00:09Z",
            "lease_until": "2026-10-30T12:00:45Z", "commands_running": 0,
            "last_command_at": "2026-10-30T12:00:08Z"}]));
        next_poll(cx);
        assert_eq!(phase(&agents, cx), InvitePhase::Joined);
        // Another starts over from what to copy.
        agents.update(cx, |a, cx| a.reset_invite(cx));
        agents.read_with(cx, |a, _| {
            assert_eq!(a.invite_phase(), InvitePhase::Give);
            assert_eq!((a.copy, a.made.as_deref()), (CopyStatus::Idle, None));
        });
    }

    /// Connected means any session of the Agent's grant is known; a list of
    /// sessions that could not be read says nothing either way.
    #[test]
    fn an_agent_is_connected_once_any_session_of_its_grant_is_known() {
        let at = |known, active, last: Option<&str>| WorkspaceAgent {
            agent: serde_json::from_value(agent("c1")).unwrap(),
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

    fn connecting(server: &Server, agents: &Entity<CloudAgents>, cx: &mut TestAppContext) {
        agents.update(cx, |a, cx| {
            a.set_dialog_open(true, cx);
            a.open(Opener::Invite, cx);
            a.copy_invite(cx)
        });
        cx.run_until_parked();
        *server.connections.lock().unwrap() = json!([agent("c1"), agent("c2")]);
        next_poll(cx);
        assert_eq!(phase(agents, cx), InvitePhase::Connecting);
    }
    fn session(grant: &str) -> Value {
        json!([{"grant_id": grant, "state": "active", "created_at": "2026-10-30T12:00:00Z",
            "closed_at": null, "lease_until": "2099-01-01T00:00:00Z", "commands_running": 1,
            "last_command_at": "2026-10-30T12:00:05Z"}])
    }

    /// An Agent seen to stop working is done for a minute. Sessions that
    /// could not be read end no work, and work again ends being done.
    #[gpui::test]
    fn an_agent_seen_to_stop_working_is_done_for_a_while(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        let read = |cx: &mut TestAppContext| {
            agents.update(cx, |a, cx| a.refresh(cx));
            cx.run_until_parked();
            agents.read_with(cx, |a, _| a.done().map(|a| a.agent.id.clone()))
        };
        let working = |server: &Server| *server.sessions.lock().unwrap() = Some(session("g-c1"));
        let stopped = |server: &Server| *server.sessions.lock().unwrap() = Some(json!([]));
        working(&server);
        assert_eq!(read(cx), None);
        *server.sessions_down.lock().unwrap() = true;
        assert_eq!(read(cx), None);
        *server.sessions_down.lock().unwrap() = false;
        assert_eq!(read(cx), None);
        stopped(&server);
        assert_eq!(read(cx).as_deref(), Some("c1"));
        // Still done on the next read, until it works again.
        assert_eq!(read(cx).as_deref(), Some("c1"));
        working(&server);
        assert_eq!(read(cx), None);
        stopped(&server);
        assert_eq!(read(cx).as_deref(), Some("c1"));
        // A minute on, it is no longer said to be done.
        agents.update(cx, |a, _| {
            for since in a.done.values_mut() {
                *since -= DONE_SHOWN.as_millis() as i64;
            }
        });
        agents.read_with(cx, |a, _| assert!(a.done().is_none()));
        assert_eq!(read(cx), None);
        agents.read_with(cx, |a, _| assert!(a.done.is_empty()));
    }

    /// The server lists recent sessions only: an Agent that has connected
    /// stays in when its sessions age out while the dialog is open.
    #[gpui::test]
    fn an_agent_that_connected_stays_in_when_its_sessions_age_out(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        connecting(&server, &agents, cx);
        *server.sessions.lock().unwrap() = Some(session("g-c2"));
        next_poll(cx);
        assert_eq!(phase(&agents, cx), InvitePhase::Joined);
        *server.sessions.lock().unwrap() = Some(json!([]));
        next_poll(cx);
        assert_eq!(phase(&agents, cx), InvitePhase::Joined);
        agents.update(cx, |a, _| {
            if let Invite::Joined { since, .. } = &mut a.invite_flow {
                *since -= CONNECT_WAIT.as_millis() as i64;
            }
        });
        agents.read_with(cx, |a, _| assert!(!a.connect_overdue()));
    }

    /// Another Agent's session does not let this one in.
    #[gpui::test]
    fn only_the_new_agents_own_session_counts(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        connecting(&server, &agents, cx);
        *server.sessions.lock().unwrap() = Some(session("g-c1"));
        next_poll(cx);
        assert_eq!(phase(&agents, cx), InvitePhase::Connecting);
    }

    /// Waiting for it to connect is not a message out: closing the dialog or
    /// taking the seat starts the invite over, and the Agent stays listed.
    #[gpui::test]
    fn closing_or_taking_the_seat_while_it_connects_starts_over(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        connecting(&server, &agents, cx);
        agents.update(cx, |a, cx| a.close_invite(cx));
        agents.read_with(cx, |a, _| {
            assert_eq!(a.invite_phase(), InvitePhase::Give);
            assert!(a.agents.iter().any(|x| x.agent.id == "c2"));
        });
        agents.update(cx, |a, cx| {
            a.open(Opener::Invite, cx);
            a.copy_invite(cx)
        });
        cx.run_until_parked();
        *server.connections.lock().unwrap() = json!([agent("c1"), agent("c2"), agent("c3")]);
        next_poll(cx);
        assert_eq!(phase(&agents, cx), InvitePhase::Connecting);
        agents.read_with(cx, |a, _| assert_eq!(a.joined().unwrap().agent.id, "c3"));
        agents.update(cx, |a, cx| a.start_invite(cx));
        assert_eq!(phase(&agents, cx), InvitePhase::Give);
    }

    /// An Agent let in that never reaches the workspace is not shown as in:
    /// past the first machine start it is said not to have connected.
    #[gpui::test]
    fn an_agent_let_in_that_never_connects_is_not_shown_as_in(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        agents.update(cx, |a, cx| {
            a.set_dialog_open(true, cx);
            a.open(Opener::Invite, cx);
            a.copy_invite(cx)
        });
        cx.run_until_parked();
        *server.connections.lock().unwrap() = json!([agent("c1"), agent("c2")]);
        next_poll(cx);
        assert_eq!(phase(&agents, cx), InvitePhase::Connecting);
        agents.update(cx, |a, _| {
            if let Invite::Joined { since, .. } = &mut a.invite_flow {
                *since -= CONNECT_WAIT.as_millis() as i64;
            }
        });
        agents.read_with(cx, |a, _| {
            assert_eq!(a.invite_phase(), InvitePhase::Connecting);
            assert!(a.connect_overdue());
        });
        // Sessions that could not be read say nothing: the invite does not wait on them.
        *server.sessions.lock().unwrap() = Some(json!({"unexpected": true}));
        next_poll(cx);
        assert_eq!(phase(&agents, cx), InvitePhase::Joined);
    }

    /// The dialog closed while the message is out: it keeps waiting, and an
    /// Agent let in from the Header leaves the invite to start over.
    #[gpui::test]
    fn a_message_out_waits_with_the_dialog_closed(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        agents.update(cx, |a, cx| {
            a.set_dialog_open(true, cx);
            a.open(Opener::Invite, cx);
            a.copy_invite(cx)
        });
        cx.run_until_parked();
        agents.update(cx, |a, cx| a.set_dialog_open(false, cx));
        agents.read_with(cx, |a, _| {
            assert!(!a.invite_open && a.waiting());
            assert_eq!(a.copy, CopyStatus::Copied);
        });
        // Opened again, it is where it was.
        agents.update(cx, |a, cx| {
            a.set_dialog_open(true, cx);
            a.open(Opener::Invite, cx)
        });
        assert_eq!(phase(&agents, cx), InvitePhase::Waiting);
        agents.update(cx, |a, cx| a.set_dialog_open(false, cx));
        *server.connections.lock().unwrap() = json!([agent("c1"), agent("c2")]);
        next_poll(cx);
        agents.read_with(cx, |a, _| {
            assert!(!a.waiting());
            assert_eq!(a.invite_phase(), InvitePhase::Give);
            assert_eq!((a.copy, a.made.as_deref()), (CopyStatus::Idle, None));
        });
    }

    /// Turned away, the invite starts over and says so; a message nobody
    /// answers lapses after ten minutes.
    #[gpui::test]
    fn a_turned_away_or_unanswered_message_starts_over(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        agents.update(cx, |a, cx| {
            a.set_dialog_open(true, cx);
            a.open(Opener::Invite, cx);
            a.copy_invite(cx)
        });
        cx.run_until_parked();
        *server.pending.lock().unwrap() = Some(asking("r1"));
        next_poll(cx);
        assert_eq!(phase(&agents, cx), InvitePhase::Knocking);
        *server.pending.lock().unwrap() = None;
        agents.update(cx, |a, cx| a.decide("r1", false, cx));
        cx.run_until_parked();
        agents.read_with(cx, |a, _| {
            assert_eq!(a.invite_phase(), InvitePhase::Give);
            assert_eq!(a.turned_away.as_deref(), Some("Codex"));
            assert_eq!(a.copy, CopyStatus::Idle);
        });
        // A new message, and nobody comes.
        agents.update(cx, |a, cx| a.copy_invite(cx));
        cx.run_until_parked();
        agents.read_with(cx, |a, _| assert!(a.turned_away.is_none()));
        cx.executor().advance_clock(INVITE_WAIT);
        cx.run_until_parked();
        agents.read_with(cx, |a, _| assert!(!a.waiting()));
        assert_eq!(phase(&agents, cx), InvitePhase::Lapsed);
        // Closed, it starts over next time.
        agents.update(cx, |a, cx| a.set_dialog_open(false, cx));
        assert_eq!(phase(&agents, cx), InvitePhase::Give);
    }

    #[gpui::test]
    fn the_dialog_opens_on_inviting_only_while_nobody_is_here(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        agents.update(cx, |a, cx| a.open(Opener::More, cx));
        agents.read_with(cx, |a, _| assert!(!a.invite_open));
        // The roster's seat turns the dialog to the invite.
        agents.update(cx, |a, cx| a.start_invite(cx));
        agents.read_with(cx, |a, _| assert!(a.invite_open));
        *server.connections.lock().unwrap() = json!([]);
        agents.update(cx, |a, cx| a.refresh(cx));
        cx.run_until_parked();
        agents.update(cx, |a, cx| a.open(Opener::More, cx));
        agents.read_with(cx, |a, _| {
            assert!(a.invite_open);
            // Before Copy, the link is shown as not made yet.
            assert_eq!(
                a.prompt().as_deref(),
                Some("Connect to my puppyone project \"Docs\" by following https://api.puppyone.ai/agent/••••••")
            );
            assert_eq!(
                a.prompt_parts(),
                Some((
                    "Connect to my puppyone project \"Docs\" by following ".into(),
                    "api.puppyone.ai/agent/…".into()
                ))
            );
        });
    }

    #[gpui::test]
    fn removing_asks_once_on_the_tile_and_tells_the_header(cx: &mut TestAppContext) {
        let (server, agents) = setup(cx);
        // A removal that does not go through says so and keeps the Agent.
        *server.refuse_changes.lock().unwrap() = true;
        agents.update(cx, |a, cx| {
            a.confirm_remove(Some("c1".into()), cx);
            a.remove("c1", cx)
        });
        cx.run_until_parked();
        agents.read_with(cx, |a, _| {
            assert!(a.change_failed && a.removing.is_none() && a.confirming.is_none());
            assert_eq!(a.agents.len(), 1);
        });
        *server.refuse_changes.lock().unwrap() = false;
        server.calls.lock().unwrap().clear();
        agents.update(cx, |a, cx| a.confirm_remove(Some("c1".into()), cx));
        agents.read_with(cx, |a, _| assert_eq!(a.confirming.as_deref(), Some("c1")));
        // Keep takes nothing out.
        agents.update(cx, |a, cx| a.confirm_remove(None, cx));
        assert!(
            !server
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|c| c.starts_with("PATCH"))
        );
        *server.connections.lock().unwrap() = json!([]);
        agents.update(cx, |a, cx| {
            a.confirm_remove(Some("c1".into()), cx);
            a.remove("c1", cx)
        });
        cx.run_until_parked();
        assert!(
            server
                .calls
                .lock()
                .unwrap()
                .contains(&"PATCH /projects/p1/access/grants/g-c1".to_owned())
        );
        agents.read_with(cx, |a, _| {
            assert!(a.agents.is_empty());
            assert!(a.removing.is_none() && a.confirming.is_none());
        });
    }
}
