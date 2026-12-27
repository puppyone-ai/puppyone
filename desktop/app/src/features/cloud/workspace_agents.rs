//! GPUI shell for workspace Cloud Agents (`CloudAgents`), delegating all state
//! transitions, invite flow, and job descriptions to
//! `po_client::application::account::workspace_agents_store::CloudAgentsCore`.
use crate::{
    features::{cloud::account, source_control::relative_time},
    localization::{t as tr, tf},
};
use gpui::*;
#[allow(unused_imports)]
pub use po_client::application::account::workspace_agents_store::{
    AgentsEffects, AgentsScope, CONNECT_WAIT, COPIED_FLASH, CloudAgentsCore, CopyStatus,
    DONE_SHOWN, INVITE_WAIT, Invite, InvitePhase, Opener, REFRESH, WAITING_REFRESH, connected,
    scope_key,
};
#[cfg(test)]
use po_client::cloud_access::{services::Error, workspace_agents};
use po_client::cloud_access::{
    services,
    workspace_agents::{Client, WorkspaceAgent},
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

    #[cfg(test)]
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
    use po_client::cloud_access::{account::model::ApiRequest, services::Transport};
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
            if request.method == http::Method::GET && request.path.ends_with("/workbench") {
                return Ok(json!({"workspace": {"id": "wb-lab"}}));
            }
            if request.method == http::Method::POST && request.path.ends_with("/agent-links") {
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
#[path = "../../../../../tests/regression/cloud/component/po_app/cloud/workspace_agents.rs"]
mod component_tests;
