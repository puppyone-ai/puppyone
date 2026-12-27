//! Live human collaborator presence for an open Cloud Computer workspace
//! (`useCloudWorkspacePresence`).
//!
//! Heartbeats `POST /projects/{id}/workbench/presence` every 15s while a
//! Cloud project is open and visible, reports the active file path when it
//! changes, sends an explicit `leaving: true` when switching away, and falls
//! back gracefully to organization members + signed-in self on servers that
//! predate the `/workbench/presence` route (404 / 405).
use crate::features::cloud::account;
use po_client::application::account::presence::ProjectPresence;
use po_client::cloud_access::{
    livery::LiveryStarMember,
    presence::{self, WorkbenchMemberPresence, WorkbenchPresenceSnapshot},
};
use gpui::*;
use std::time::Duration;

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

struct Scope {
    session: ProjectPresence,
    org_id: Option<String>,
    email: Option<String>,
}

pub struct CloudPresence {
    scope: Option<Scope>,
    pub members: Vec<WorkbenchMemberPresence>,
    pub activity_buckets: Vec<f32>,
    pub active_runs: u32,
    /// Last server-reported `(user_id, display_name)` for the signed-in user,
    /// reused when switching Cloud Computers so the avatar initial never jumps.
    self_identity: Option<(String, String)>,
    active_path: Option<String>,
    visible: bool,
    request: u64,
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
            self_identity: None,
            active_path: None,
            visible: true,
            request: 0,
            epoch: 0,
            poll: None,
        }
    }

    pub fn project_id(&self) -> Option<&str> {
        self.scope.as_ref().map(|s| s.session.project())
    }

    pub fn current_user_id(&self) -> Option<&str> {
        self.scope.as_ref().map(|s| s.session.login().user.as_str())
    }

    pub fn cached_self_display_name(&self, user_id: &str) -> Option<&str> {
        self.self_identity
            .as_ref()
            .filter(|(uid, _)| uid == user_id)
            .map(|(_, name)| name.as_str())
    }

    /// Synthesizes an immediate online self-presence member from the active
    /// signed-in account so Cloud banners never appear empty while connecting
    /// or switching between Cloud Computers.
    pub fn immediate_self_member(&self, cx: &App) -> Option<(WorkbenchMemberPresence, String)> {
        let acc = account::snapshot(cx).and_then(|s| s.account)?;
        let user_id = acc.binding.user;
        if user_id.is_empty() {
            return None;
        }
        let display_name = self.cached_self_display_name(&user_id);
        let member = presence::self_member(&user_id, display_name, Some(acc.email.as_str()));
        Some((member, user_id))
    }

    pub fn has_online_members(&self) -> bool {
        self.members.iter().any(|m| m.here)
    }

    pub fn star_members(&self) -> Vec<LiveryStarMember> {
        self.members
            .iter()
            .map(WorkbenchMemberPresence::to_star)
            .collect()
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
            Some((pid, broker, binding, email))
        });

        let changed = match (&self.scope, &target) {
            (Some(prev), Some((id, _, login, _))) => {
                prev.session.login() != login || prev.session.project() != *id
            }
            (None, None) => false,
            _ => true,
        };
        if changed {
            if let Some(prev) = self.scope.take() {
                if target.as_ref().is_none_or(|(_, _, login, _)| prev.session.login() != login) {
                    self.self_identity = None;
                }
                cx.background_spawn(async move { prev.session.leave() }).detach();
            }
            self.poll = None;
            self.epoch += 1;
            self.members.clear();
            self.activity_buckets.clear();
            self.active_runs = 0;
            self.active_path = next_path;
            self.scope = target.map(|(id, broker, login, email)| Scope {
                session: ProjectPresence::new(broker, login, id.to_owned()),
                org_id: org_id.map(str::to_owned),
                email,
            });
            if let Some(scope) = &self.scope {
                // Seed immediate self presence so the UI shows a face on frame 1.
                let cached_name = self
                    .cached_self_display_name(&scope.session.login().user)
                    .map(str::to_owned);
                self.members = presence::fallback_snapshot_with_name(
                    scope.session.project(),
                    scope.org_id.as_deref(),
                    Vec::new(),
                    &scope.session.login().user,
                    cached_name.as_deref(),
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
        self.request += 1;
        let request = self.request;
        let session = scope.session.clone();
        let org = scope.org_id.clone();
        let cached = self.cached_self_display_name(&session.login().user).map(str::to_owned);
        let email = scope.email.clone();
        let path = self.active_path.clone();
        let task = cx.background_spawn(async move {
            session.refresh(org.as_deref(), path.as_deref(), cached.as_deref(), email.as_deref())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.epoch != epoch || s.request != request {
                    return;
                }
                if !s.scope.as_ref().is_some_and(|scope| {
                    account::binding_is_current(cx, scope.session.login())
                }) {
                    return;
                }
                match result {
                    Ok(snapshot) => s.apply_snapshot(snapshot, cx),
                    Err(error) if ProjectPresence::withdraw(&error) => {
                        s.apply_snapshot(WorkbenchPresenceSnapshot::default(), cx);
                    }
                    Err(_) => {}
                }
            });
        }).detach();
    }

    fn apply_snapshot(&mut self, snap: WorkbenchPresenceSnapshot, cx: &mut Context<Self>) {
        if let Some(uid) = self.current_user_id().map(str::to_owned)
            && let Some(name) = snap
                .members
                .iter()
                .find(|m| m.user_id == uid)
                .and_then(|m| m.display_name.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            self.self_identity = Some((uid, name.to_owned()));
        }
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
