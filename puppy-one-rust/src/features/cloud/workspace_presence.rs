//! Live human collaborator presence for an open Cloud Computer workspace
//! (`useCloudWorkspacePresence`).
//!
//! Heartbeats `POST /projects/{id}/workbench/presence` every 15s while a
//! Cloud project is open and visible, reports the active file path when it
//! changes, sends an explicit `leaving: true` when switching away, and falls
//! back gracefully to organization members + signed-in self on servers that
//! predate the `/workbench/presence` route (404 / 405).
use crate::features::cloud::account;
use crate::workspace::cloud::{
    livery::LiveryStarMember,
    presence::{self, WorkbenchMemberPresence, WorkbenchPresenceSnapshot},
    services::{self, BrokerTransport, Client as ServicesClient},
};
use gpui::*;
use std::{sync::Arc, time::Duration};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

struct Scope {
    key: String,
    project_id: String,
    org_id: Option<String>,
    user_id: String,
    email: Option<String>,
    client: presence::Client,
    services: ServicesClient,
}

pub struct CloudPresence {
    scope: Option<Scope>,
    pub members: Vec<WorkbenchMemberPresence>,
    pub activity_buckets: Vec<f32>,
    pub active_runs: u32,
    active_path: Option<String>,
    visible: bool,
    route_missing: bool,
    epoch: u64,
    poll: Option<Task<()>>,
}

impl CloudPresence {
    pub fn new() -> Self {
        Self {
            scope: None,
            members: Vec::new(),
            activity_buckets: Vec::new(),
            active_runs: 0,
            active_path: None,
            visible: true,
            route_missing: false,
            epoch: 0,
            poll: None,
        }
    }

    pub fn current_user_id(&self) -> Option<&str> {
        self.scope.as_ref().map(|s| s.user_id.as_str())
    }

    pub fn has_online_members(&self) -> bool {
        self.members.iter().any(|m| m.here)
    }

    pub fn star_members(&self) -> Vec<LiveryStarMember> {
        self.members.iter().map(WorkbenchMemberPresence::to_star).collect()
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible && self.scope.is_some() {
            self.beat(cx);
            self.schedule(cx);
        } else {
            self.poll = None;
        }
    }

    /// Bind presence to the active hosted Cloud project (`None` leaves it).
    pub fn sync(
        &mut self,
        project_id: Option<&str>,
        org_id: Option<&str>,
        active_path: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let next_path = active_path
            .map(|p| p.trim().trim_start_matches('/').to_owned())
            .filter(|p| !p.is_empty());

        let target = project_id.and_then(|pid| {
            let (broker, binding) = account::broker_and_binding(cx)?;
            let email = account::snapshot(cx)
                .and_then(|s| s.account)
                .map(|a| a.email);
            let key = format!(
                "{}\n{}\n{}\n{}",
                binding.environment.api(),
                binding.user,
                binding.epoch,
                pid
            );
            Some((key, pid.to_owned(), org_id.map(str::to_owned), email, broker, binding))
        });

        let next_key = target.as_ref().map(|t| t.0.as_str());
        let cur_key = self.scope.as_ref().map(|s| s.key.as_str());
        if next_key != cur_key {
            // Fire best-effort leaving heartbeat for the previous project.
            if let Some(prev) = self.scope.take()
                && !self.route_missing
            {
                let client = prev.client;
                let pid = prev.project_id;
                cx.background_executor()
                    .spawn(async move {
                        let _ = client.heartbeat(&pid, None, true);
                    })
                    .detach();
            }
            self.poll = None;
            self.epoch += 1;
            self.route_missing = false;
            self.members.clear();
            self.activity_buckets.clear();
            self.active_runs = 0;
            self.active_path = next_path;
            self.scope = target.map(|(key, pid, org_id, email, broker, binding)| {
                let user_id = binding.user.clone();
                let transport: Arc<dyn services::Transport> = Arc::new(BrokerTransport {
                    broker,
                    binding,
                    cancel: Default::default(),
                });
                Scope {
                    key,
                    project_id: pid,
                    org_id,
                    user_id,
                    email,
                    client: presence::Client::new(transport.clone()),
                    services: ServicesClient::new(transport),
                }
            });
            if let Some(scope) = &self.scope {
                // Seed immediate self presence so the UI shows a face on frame 1.
                self.members = presence::fallback_snapshot(
                    &scope.project_id,
                    scope.org_id.as_deref(),
                    Vec::new(),
                    &scope.user_id,
                    scope.email.as_deref(),
                )
                .members;
                if self.visible {
                    self.beat(cx);
                    self.schedule(cx);
                }
            }
            cx.notify();
            return;
        }

        let mut org_changed = false;
        if let Some(scope) = &mut self.scope
            && scope.org_id.as_deref() != org_id
            && org_id.is_some()
        {
            scope.org_id = org_id.map(str::to_owned);
            org_changed = true;
        }
        let path_changed = self.active_path != next_path;
        self.active_path = next_path;
        if (path_changed || org_changed) && self.scope.is_some() && self.visible {
            self.beat(cx);
        }
    }

    fn schedule(&mut self, cx: &mut Context<Self>) {
        if !self.visible || self.scope.is_none() {
            self.poll = None;
            return;
        }
        let epoch = self.epoch;
        self.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(HEARTBEAT_INTERVAL).await;
                let ok = this.update(cx, |s, cx| {
                    if s.epoch == epoch && s.visible && s.scope.is_some() {
                        s.beat(cx);
                        true
                    } else {
                        false
                    }
                });
                if !matches!(ok, Ok(true)) {
                    break;
                }
            }
        }));
    }

    fn beat(&mut self, cx: &mut Context<Self>) {
        let Some(scope) = &self.scope else {
            return;
        };
        let epoch = self.epoch;
        let project_id = scope.project_id.clone();
        let org_id = scope.org_id.clone();
        let user_id = scope.user_id.clone();
        let email = scope.email.clone();
        let active_path = self.active_path.clone();
        let client = scope.client.clone();
        let services = scope.services.clone();
        let skip_presence = self.route_missing;

        let task = cx.background_executor().spawn(async move {
            if !skip_presence {
                match client.heartbeat(&project_id, active_path.as_deref(), false) {
                    Ok(snap) => return Ok((snap, false)),
                    Err(err) if presence::Client::is_route_missing(&err) => {
                        let org_members = org_id
                            .as_deref()
                            .and_then(|oid| services.members(oid).ok())
                            .unwrap_or_default();
                        let snap = presence::fallback_snapshot(
                            &project_id,
                            org_id.as_deref(),
                            org_members,
                            &user_id,
                            email.as_deref(),
                        );
                        return Ok((snap, true));
                    }
                    Err(err) => return Err(err),
                }
            }
            let org_members = org_id
                .as_deref()
                .and_then(|oid| services.members(oid).ok())
                .unwrap_or_default();
            let snap = presence::fallback_snapshot(
                &project_id,
                org_id.as_deref(),
                org_members,
                &user_id,
                email.as_deref(),
            );
            Ok((snap, true))
        });

        cx.spawn(async move |this, cx| {
            if let Ok((snap, missing)) = task.await {
                let _ = this.update(cx, |s, cx| {
                    if s.epoch != epoch {
                        return;
                    }
                    if missing {
                        s.route_missing = true;
                    }
                    s.apply_snapshot(snap, cx);
                });
            }
        })
        .detach();
    }

    fn apply_snapshot(&mut self, snap: WorkbenchPresenceSnapshot, cx: &mut Context<Self>) {
        if self.members != snap.members
            || self.activity_buckets != snap.activity_buckets
            || self.active_runs != snap.active_runs
        {
            self.members = snap.members;
            self.activity_buckets = snap.activity_buckets;
            self.active_runs = snap.active_runs;
            cx.notify();
        }
    }
}
