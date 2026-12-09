//! `useWorkspaceAgents` and the state behind `CloudWorkspaceAgentsDialog`,
//! `CloudWorkspaceAgentInvite`, `CloudWorkspaceAgentRequestCard` and
//! `useAgentRequestAnswer` — sans-IO state machine without any UI dependency.
//!
//! Callers drive [`CloudAgentsCore`] by executing any returned [`AgentsJob`]
//! off the UI thread, applying [`AgentsEffects`] (clipboard, poll/timer
//! scheduling, redraw), and feeding [`AgentsDone`] back into
//! [`CloudAgentsCore::finish`].
use crate::workspace::cloud::{
    agents::{self, Admission, AgentRequest, Client, Inventory, WorkspaceAgent},
    services::{self, Error},
};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

/// Soon enough after an Agent is allowed, gentle enough for the Header.
pub const REFRESH: Duration = Duration::from_secs(10);
/// While someone waits on an Agent, a request appears about as it is made.
pub const WAITING_REFRESH: Duration = Duration::from_secs(3);
/// A sign-in request lasts ten minutes, so an invite unanswered by then is
/// not awaited.
pub const INVITE_WAIT: Duration = Duration::from_secs(10 * 60);
/// How long Copy says "Copied" before it offers to copy again.
pub const COPIED_FLASH: Duration = Duration::from_millis(1600);
/// An Agent's first connection waits for its machine, up to seven minutes;
/// past this, one let in that has not connected is said not to have.
pub const CONNECT_WAIT: Duration = Duration::from_secs(10 * 60);
/// How long the Header says an Agent is done after it is seen to stop.
pub const DONE_SHOWN: Duration = Duration::from_secs(60);

/// What opened the Agents dialog: the roster (captures), or the invite
/// (the Header list's `Invite`, or the Agents entry while nobody is here).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opener {
    More,
    Invite,
}

/// Where the invite stands. Copying is not the end of it: the message is
/// out until an Agent comes in, or it lapses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Invite {
    /// Nothing copied yet, or starting over.
    #[default]
    Give,
    /// The message is out, since this moment (ms); the person pastes it.
    Out(i64),
    /// Nobody came before the message lapsed.
    Lapsed,
    /// The Agent let in, by id, and since when (ms); `reached` once it has
    /// connected, which then stands even when its sessions age out of the list.
    Joined {
        id: String,
        since: i64,
        reached: bool,
    },
}

/// What the invite shows now: [`Invite`] with an Agent asking to join
/// answered where it asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvitePhase {
    Give,
    Waiting,
    Knocking,
    Lapsed,
    /// Let in, but not connected yet: allowing is not being in.
    Connecting,
    Joined,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopyStatus {
    #[default]
    Idle,
    Copying,
    Copied,
    Failed,
    NotOwner,
}

/// Scope attached to a [`CloudAgentsCore`] instance.
pub struct AgentsScope {
    /// A fixture outlives the account (tests, captures).
    pub fixture: bool,
    pub key: String,
    pub project: String,
    pub project_name: String,
    /// The API the invite links point under (`linkPreview`).
    pub api: String,
    pub client: Client,
}

/// `CloudWorkspaceHeaderTools`' scope: the API host, the account, its
/// sign-in generation and the Project.
pub fn scope_key(api: &str, user: &str, epoch: u64, project: &str) -> String {
    format!("{api}\n{user}\n{epoch}\n{project}")
}

/// Blocking work requested by [`CloudAgentsCore`].
pub enum AgentsJob {
    Refresh {
        request: u64,
        client: Client,
        project: String,
    },
    CreateLink {
        key: String,
        client: Client,
        project: String,
        project_name: String,
        admission: Admission,
    },
    Decide {
        key: String,
        client: Client,
        request_id: String,
        name: Option<String>,
        allow: bool,
    },
    Remove {
        key: String,
        client: Client,
        project: String,
        grant: String,
    },
}

impl AgentsJob {
    pub fn run(self) -> AgentsDone {
        match self {
            Self::Refresh {
                request,
                client,
                project,
            } => {
                let inventory = client.links(&project);
                let sessions = client.sessions(&project).ok();
                AgentsDone::Refresh {
                    request,
                    inventory,
                    sessions,
                }
            }
            Self::CreateLink {
                key,
                client,
                project,
                project_name,
                admission,
            } => AgentsDone::CreateLink {
                key,
                project_name,
                result: client.create_link(&project, admission),
            },
            Self::Decide {
                key,
                client,
                request_id,
                name,
                allow,
            } => AgentsDone::Decide {
                key,
                request_id: request_id.clone(),
                name,
                allow,
                result: client.decide(&request_id, allow),
            },
            Self::Remove {
                key,
                client,
                project,
                grant,
            } => AgentsDone::Remove {
                key,
                result: client.remove(&project, &grant),
            },
        }
    }
}

/// Completed [`AgentsJob`] handed back to [`CloudAgentsCore::finish`].
pub enum AgentsDone {
    Refresh {
        request: u64,
        inventory: services::Result<Inventory>,
        sessions: Option<Vec<agents::Session>>,
    },
    CreateLink {
        key: String,
        project_name: String,
        result: services::Result<String>,
    },
    Decide {
        key: String,
        request_id: String,
        name: Option<String>,
        allow: bool,
        result: services::Result<()>,
    },
    Remove {
        key: String,
        result: services::Result<()>,
    },
}

/// Side effects requested by a [`CloudAgentsCore`] transition.
#[derive(Default)]
pub struct AgentsEffects {
    pub jobs: Vec<AgentsJob>,
    /// Connect message to copy into the system clipboard.
    pub clipboard: Option<String>,
    /// `Some(Some(d))` starts/reschedules polling at `d`; `Some(None)` stops polling.
    pub poll: Option<Option<Duration>>,
    /// `Some(Some(d))` starts the "Copied" flash timer; `Some(None)` cancels it.
    pub fresh_timer: Option<Option<Duration>>,
    /// `Some(Some(d))` starts the invite wait timer; `Some(None)` cancels it.
    pub invite_timer: Option<Option<Duration>>,
    /// Host should synchronize its 1s countdown ticker with [`CloudAgentsCore::needs_ticker`].
    pub sync_ticker: bool,
    /// Host should synchronize its "done" expiry timer with [`CloudAgentsCore::next_done_delay`].
    pub sync_done_timer: bool,
    pub notify: bool,
}

impl AgentsEffects {
    fn merge(&mut self, other: Self) {
        self.jobs.extend(other.jobs);
        if other.clipboard.is_some() {
            self.clipboard = other.clipboard;
        }
        if other.poll.is_some() {
            self.poll = other.poll;
        }
        if other.fresh_timer.is_some() {
            self.fresh_timer = other.fresh_timer;
        }
        if other.invite_timer.is_some() {
            self.invite_timer = other.invite_timer;
        }
        self.sync_ticker |= other.sync_ticker;
        self.sync_done_timer |= other.sync_done_timer;
        self.notify |= other.notify;
    }
}

/// Whether an Agent has reached the workspace: any session of its grant. A
/// list of sessions that could not be read says nothing, so it counts as in.
pub fn connected(agent: &WorkspaceAgent) -> bool {
    !agent.activity_known || agent.active || agent.last_active_at.is_some()
}

/// Seen to stop at `since` (ms), it is still said to be done at `now`.
fn still_done(since: i64, now: i64) -> bool {
    now - since < DONE_SHOWN.as_millis() as i64
}

/// Sans-IO state machine for workspace Cloud Agents and invite flows.
pub struct CloudAgentsCore {
    scope: Option<AgentsScope>,
    pub agents: Vec<WorkspaceAgent>,
    pub requests: Vec<AgentRequest>,
    /// Only someone the server lets read the list may manage it.
    pub manageable: bool,
    /// The server has said whether this person may manage the Agents.
    pub known: bool,
    denied: bool,
    latest: u64,
    visible: bool,
    dialog_open: bool,
    /// The Agents already here when the last invite was copied.
    invite: Option<HashSet<String>>,
    pub opener: Opener,
    /// The dialog shows the invite rather than the roster.
    pub invite_open: bool,
    /// Where the invite stands.
    pub invite_flow: Invite,
    /// The Agents here when the message went out, so a newcomer is known.
    baseline: HashSet<String>,
    /// The Agent the owner just turned away, by name.
    pub turned_away: Option<String>,
    /// Copy has just copied (`Copied`, then `Copy again`).
    pub fresh_copy: bool,
    pub copy: CopyStatus,
    /// The invite last copied, its secret masked past its start.
    pub made: Option<String>,
    /// Requests being answered; each stays, disabled, until the list that
    /// no longer holds it arrives.
    pub deciding: HashSet<String>,
    pub decision_failed: bool,
    /// The tile asking once whether to remove its Agent, and the one being
    /// removed.
    pub confirming: Option<String>,
    pub removing: Option<String>,
    pub change_failed: bool,
    /// Agents seen to stop working, by id, and since when (ms).
    pub done: HashMap<String, i64>,
}

impl Default for CloudAgentsCore {
    fn default() -> Self {
        Self::new()
    }
}

impl CloudAgentsCore {
    pub fn new() -> Self {
        Self {
            scope: None,
            agents: vec![],
            requests: vec![],
            manageable: false,
            known: false,
            denied: false,
            latest: 0,
            visible: true,
            dialog_open: false,
            invite: None,
            opener: Opener::More,
            invite_open: false,
            invite_flow: Invite::Give,
            baseline: HashSet::new(),
            turned_away: None,
            fresh_copy: false,
            copy: CopyStatus::Idle,
            made: None,
            deciding: HashSet::new(),
            decision_failed: false,
            confirming: None,
            removing: None,
            change_failed: false,
            done: HashMap::new(),
        }
    }

    pub fn is_fixture(&self) -> bool {
        self.scope.as_ref().is_some_and(|s| s.fixture)
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_project_name(&mut self, name: &str) {
        if let Some(scope) = &mut self.scope {
            scope.project_name = name.to_owned();
        }
    }

    /// The Project and identity everything here belongs to; anything open
    /// for one ends when it changes.
    pub fn scope_key(&self) -> Option<&str> {
        self.scope.as_ref().map(|s| s.key.as_str())
    }

    pub fn project_name(&self) -> Option<&str> {
        self.scope.as_ref().map(|s| s.project_name.as_str())
    }

    pub fn attach(&mut self, scope: Option<AgentsScope>) -> AgentsEffects {
        let dialog_open = self.dialog_open;
        let visible = self.visible;
        *self = Self::new();
        self.dialog_open = dialog_open;
        self.visible = visible;
        self.scope = scope;
        let mut fx = AgentsEffects {
            fresh_timer: Some(None),
            invite_timer: Some(None),
            sync_ticker: true,
            sync_done_timer: true,
            notify: true,
            ..Default::default()
        };
        if self.scope.is_some() {
            fx.merge(self.refresh());
            fx.poll = Some(self.poll_interval());
        } else {
            fx.poll = Some(None);
        }
        fx
    }

    /// The Agents dialog is open, so a request should appear about as soon
    /// as it is made.
    pub fn set_dialog_open(&mut self, open: bool) -> AgentsEffects {
        let mut fx = AgentsEffects::default();
        if self.dialog_open != open {
            let waiting = self.fast();
            self.dialog_open = open;
            if !open {
                self.decision_failed = false;
                self.confirming = None;
                self.change_failed = false;
                fx.merge(self.close_invite());
            }
            if self.fast() != waiting {
                fx.merge(self.refresh());
                fx.poll = Some(self.poll_interval());
            }
            fx.sync_ticker = true;
        }
        fx
    }

    /// The window was hidden or came back; a returning window catches up.
    pub fn set_visible(&mut self, visible: bool) -> AgentsEffects {
        if self.visible != visible {
            self.visible = visible;
            if visible {
                return self.refresh();
            }
        }
        AgentsEffects::default()
    }

    /// An invite is out and no Agent has answered it yet.
    pub fn waiting(&self) -> bool {
        self.invite.is_some()
    }

    /// The Project is known and the server has not yet said whether this
    /// person may manage its Agents (`loading`).
    pub fn checking(&self) -> bool {
        self.scope.is_some() && !self.known
    }

    fn fast(&self) -> bool {
        self.dialog_open || self.waiting()
    }

    pub fn poll_interval(&self) -> Option<Duration> {
        if self.scope.is_none() || self.denied {
            return None;
        }
        Some(if self.fast() {
            WAITING_REFRESH
        } else {
            REFRESH
        })
    }

    /// Whether the 1-second invite countdown ticker should be running.
    pub fn needs_ticker(&self) -> bool {
        self.dialog_open && self.invite_open && matches!(self.invite_flow, Invite::Out(_))
    }

    /// Time until the earliest "done" badge expires, or `None` if no agent is
    /// currently in the "done" window.
    pub fn next_done_delay(&self, now_ms: i64) -> Option<Duration> {
        let &first = self.done.values().min()?;
        let left = first + DONE_SHOWN.as_millis() as i64 - now_ms;
        Some(Duration::from_millis(left.max(0) as u64))
    }

    /// Reads the list and the sessions now, without waiting for the poll.
    pub fn refresh(&mut self) -> AgentsEffects {
        let Some(scope) = &self.scope else {
            return AgentsEffects::default();
        };
        if self.denied {
            return AgentsEffects::default();
        }
        self.latest += 1;
        AgentsEffects {
            jobs: vec![AgentsJob::Refresh {
                request: self.latest,
                client: scope.client.clone(),
                project: scope.project.clone(),
            }],
            ..Default::default()
        }
    }

    /// Applies the result of a completed [`AgentsJob`].
    pub fn finish(&mut self, done: AgentsDone, now_ms: i64) -> AgentsEffects {
        match done {
            AgentsDone::Refresh {
                request,
                inventory,
                sessions,
            } => {
                if request == self.latest {
                    self.receive(inventory, sessions, now_ms)
                } else {
                    AgentsEffects::default()
                }
            }
            AgentsDone::CreateLink {
                key,
                project_name,
                result,
            } => {
                if self.scope.as_ref().map(|s| &s.key) != Some(&key) {
                    return AgentsEffects::default();
                }
                let mut fx = AgentsEffects {
                    notify: true,
                    ..Default::default()
                };
                match result {
                    Ok(url) => {
                        fx.clipboard = Some(agents::connect_message(&project_name, &url));
                        self.made = Some(agents::mask_secret(&url));
                        self.copy = CopyStatus::Copied;
                        fx.merge(self.invited(now_ms));
                    }
                    Err(Error::Status(403)) => self.copy = CopyStatus::NotOwner,
                    Err(_) => self.copy = CopyStatus::Failed,
                }
                fx
            }
            AgentsDone::Decide {
                key,
                request_id,
                name,
                allow,
                result,
            } => {
                if self.scope.as_ref().map(|s| &s.key) != Some(&key) {
                    return AgentsEffects::default();
                }
                let mut fx = AgentsEffects {
                    notify: true,
                    ..Default::default()
                };
                match result {
                    Ok(()) if !allow && self.invite_open => {
                        fx.merge(self.reset_invite());
                        self.turned_away = name;
                        fx.merge(self.refresh());
                    }
                    Ok(()) => fx.merge(self.refresh()),
                    Err(_) => {
                        self.deciding.remove(&request_id);
                        self.decision_failed = true;
                    }
                }
                fx
            }
            AgentsDone::Remove { key, result } => {
                if self.scope.as_ref().map(|s| &s.key) != Some(&key) {
                    return AgentsEffects::default();
                }
                let mut fx = AgentsEffects {
                    notify: true,
                    ..Default::default()
                };
                match result {
                    Ok(()) => fx.merge(self.refresh()),
                    Err(_) => {
                        self.removing = None;
                        self.confirming = None;
                        self.change_failed = true;
                    }
                }
                fx
            }
        }
    }

    fn receive(
        &mut self,
        inventory: services::Result<Inventory>,
        sessions: Option<Vec<agents::Session>>,
        now_ms: i64,
    ) -> AgentsEffects {
        let inventory = match inventory {
            Ok(inventory) => inventory,
            Err(Error::Status(403)) => {
                self.denied = true;
                self.agents.clear();
                self.requests.clear();
                self.manageable = false;
                self.known = true;
                return AgentsEffects {
                    poll: Some(None),
                    notify: true,
                    ..Default::default()
                };
            }
            Err(_) => return AgentsEffects::default(),
        };
        let mut fx = AgentsEffects {
            notify: true,
            ..Default::default()
        };
        self.manageable = true;
        self.known = true;
        self.requests = inventory.pending;
        let was_active: HashSet<String> = self
            .agents
            .iter()
            .filter(|a| a.active)
            .map(|a| a.agent.id.clone())
            .collect();
        self.agents = agents::resolve(&inventory.connections, sessions.as_deref(), now_ms);
        self.note_done(&was_active, now_ms);
        fx.sync_done_timer = true;
        let pending: HashSet<&str> = self.requests.iter().map(|r| r.id.as_str()).collect();
        self.deciding.retain(|id| pending.contains(id.as_str()));
        if self
            .removing
            .as_ref()
            .is_some_and(|id| !self.agents.iter().any(|a| &a.agent.id == id))
        {
            self.removing = None;
            self.confirming = None;
        }
        if matches!(self.invite_flow, Invite::Out(_)) {
            let newcomer = self
                .agents
                .iter()
                .find(|a| !self.baseline.contains(&a.agent.id))
                .map(|a| a.agent.id.clone());
            if let Some(id) = newcomer {
                if self.dialog_open && self.invite_open {
                    self.invite_flow = Invite::Joined {
                        id,
                        since: now_ms,
                        reached: false,
                    };
                    fx.sync_ticker = true;
                } else {
                    fx.merge(self.reset_invite());
                }
            }
        }
        let connected_now = self.joined().is_some_and(connected);
        if let Invite::Joined { reached, .. } = &mut self.invite_flow
            && connected_now
        {
            *reached = true;
        }
        let answered = self.invite.as_ref().is_some_and(|known| {
            !self.requests.is_empty() || self.agents.iter().any(|a| !known.contains(&a.agent.id))
        });
        if answered {
            fx.merge(self.end_wait());
        }
        fx
    }

    fn note_done(&mut self, was_active: &HashSet<String>, now_ms: i64) {
        for agent in &self.agents {
            if agent.active {
                self.done.remove(&agent.agent.id);
            } else if agent.activity_known && was_active.contains(&agent.agent.id) {
                self.done.insert(agent.agent.id.clone(), now_ms);
            }
        }
        let here: HashSet<&str> = self.agents.iter().map(|a| a.agent.id.as_str()).collect();
        self.done
            .retain(|id, since| here.contains(id.as_str()) && still_done(*since, now_ms));
    }

    pub fn on_done_timer(&mut self, now_ms: i64) -> AgentsEffects {
        self.done.retain(|_, since| still_done(*since, now_ms));
        AgentsEffects {
            sync_done_timer: true,
            notify: true,
            ..Default::default()
        }
    }

    pub fn on_fresh_timer(&mut self) -> AgentsEffects {
        self.fresh_copy = false;
        AgentsEffects {
            notify: true,
            ..Default::default()
        }
    }

    pub fn on_invite_timer(&mut self) -> AgentsEffects {
        let mut fx = self.end_wait();
        if matches!(self.invite_flow, Invite::Out(_)) && self.requests.is_empty() {
            self.invite_flow = Invite::Lapsed;
            fx.sync_ticker = true;
        }
        fx.notify = true;
        fx
    }

    /// The Agent that last stopped working, while the Header says it is done.
    pub fn done(&self) -> Option<&WorkspaceAgent> {
        self.done_at(crate::clock::now_ms())
    }

    pub fn done_at(&self, now_ms: i64) -> Option<&WorkspaceAgent> {
        self.done
            .iter()
            .filter(|(_, since)| still_done(**since, now_ms))
            .max_by_key(|(_, since)| **since)
            .and_then(|(id, _)| self.agents.iter().find(|a| &a.agent.id == id && !a.active))
    }

    #[cfg(feature = "dev-capture")]
    pub fn capture_done(&mut self, id: &str, now_ms: i64) -> AgentsEffects {
        self.done.insert(id.to_owned(), now_ms);
        AgentsEffects {
            sync_done_timer: true,
            notify: true,
            ..Default::default()
        }
    }

    fn end_wait(&mut self) -> AgentsEffects {
        let fast = self.fast();
        self.invite = None;
        let mut fx = AgentsEffects {
            invite_timer: Some(None),
            ..Default::default()
        };
        if self.fast() != fast {
            fx.poll = Some(self.poll_interval());
        }
        fx
    }

    /// A mark, the stack or the seat opens the dialog; with nobody here
    /// yet, or from the seat, it opens on the invite (`openFirst`).
    pub fn open(&mut self, opener: Opener) -> AgentsEffects {
        let invite = matches!(opener, Opener::Invite)
            || (self.agents.is_empty() && self.requests.is_empty());
        self.open_on(opener, invite)
    }

    /// The seat when the project can also go into a chat: the roster, where
    /// "Invite agent" and "Add to chat" sit side by side.
    pub fn open_roster(&mut self) -> AgentsEffects {
        self.open_on(Opener::More, false)
    }

    fn open_on(&mut self, opener: Opener, invite: bool) -> AgentsEffects {
        self.opener = opener;
        self.confirming = None;
        self.change_failed = false;
        self.decision_failed = false;
        self.invite_open = invite;
        AgentsEffects {
            sync_ticker: true,
            notify: true,
            ..Default::default()
        }
    }

    /// The roster's seat: the dialog turns to the invite, where it stands.
    pub fn start_invite(&mut self) -> AgentsEffects {
        self.confirming = None;
        self.invite_open = true;
        let mut fx = AgentsEffects {
            sync_ticker: true,
            notify: true,
            ..Default::default()
        };
        if matches!(self.invite_flow, Invite::Joined { .. } | Invite::Lapsed) {
            fx.merge(self.reset_invite());
        }
        fx
    }

    /// The dialog closed: a message still out keeps waiting (the Header
    /// says so); anything else starts over next time.
    pub fn close_invite(&mut self) -> AgentsEffects {
        self.invite_open = false;
        let mut fx = AgentsEffects {
            notify: true,
            ..Default::default()
        };
        if !matches!(self.invite_flow, Invite::Out(_)) {
            fx.merge(self.reset_invite());
        }
        fx
    }

    /// From what to copy again (`Add another agent`).
    pub fn reset_invite(&mut self) -> AgentsEffects {
        self.invite_flow = Invite::Give;
        self.baseline.clear();
        self.turned_away = None;
        self.fresh_copy = false;
        if self.copy != CopyStatus::Copying {
            self.copy = CopyStatus::Idle;
        }
        self.made = None;
        AgentsEffects {
            fresh_timer: Some(None),
            sync_ticker: true,
            notify: true,
            ..Default::default()
        }
    }

    /// What the invite shows: an Agent asking to join is answered in the
    /// invite, whatever brought it; a message out past its ten minutes has
    /// lapsed.
    pub fn invite_phase(&self) -> InvitePhase {
        self.invite_phase_at(crate::clock::now_ms())
    }

    pub fn invite_phase_at(&self, now_ms: i64) -> InvitePhase {
        if let Some(agent) = self.joined() {
            let reached = matches!(self.invite_flow, Invite::Joined { reached: true, .. });
            return if reached || connected(agent) {
                InvitePhase::Joined
            } else {
                InvitePhase::Connecting
            };
        }
        if !self.requests.is_empty() {
            return InvitePhase::Knocking;
        }
        match self.invite_flow {
            Invite::Out(_) if self.remaining_secs_at(now_ms) > 0 => InvitePhase::Waiting,
            Invite::Out(_) | Invite::Lapsed => InvitePhase::Lapsed,
            _ => InvitePhase::Give,
        }
    }

    #[cfg(feature = "dev-capture")]
    pub fn capture_lapse(&mut self) -> AgentsEffects {
        self.invite_flow = Invite::Lapsed;
        AgentsEffects {
            sync_ticker: true,
            notify: true,
            ..Default::default()
        }
    }

    #[cfg(feature = "dev-capture")]
    pub fn capture_overdue(&mut self) -> AgentsEffects {
        if let Invite::Joined { since, .. } = &mut self.invite_flow {
            *since -= CONNECT_WAIT.as_millis() as i64;
        }
        AgentsEffects {
            notify: true,
            ..Default::default()
        }
    }

    /// Whole seconds left before the message lapses.
    pub fn remaining_secs(&self) -> u64 {
        self.remaining_secs_at(crate::clock::now_ms())
    }

    pub fn remaining_secs_at(&self, now_ms: i64) -> u64 {
        let Invite::Out(since) = self.invite_flow else {
            return 0;
        };
        let left = INVITE_WAIT.as_millis() as i64 - (now_ms - since);
        (left.max(0) as u64).div_ceil(1000)
    }

    /// The Agent the invite ended on.
    pub fn joined(&self) -> Option<&WorkspaceAgent> {
        match &self.invite_flow {
            Invite::Joined { id, .. } => self.agents.iter().find(|a| &a.agent.id == id),
            _ => None,
        }
    }

    /// Let in long enough ago that it should have connected by now.
    pub fn connect_overdue(&self) -> bool {
        self.connect_overdue_at(crate::clock::now_ms())
    }

    pub fn connect_overdue_at(&self, now_ms: i64) -> bool {
        matches!(self.invite_flow, Invite::Joined { since, reached: false, .. }
            if now_ms - since >= CONNECT_WAIT.as_millis() as i64)
    }

    /// The prompt as shown: the link not made yet, then the one made, its
    /// secret masked past its start.
    pub fn prompt(&self) -> Option<String> {
        let scope = self.scope.as_ref()?;
        let link = self
            .made
            .clone()
            .unwrap_or_else(|| format!("{}{}", agents::link_preview(&scope.api), agents::UNMADE));
        Some(agents::connect_message(&scope.project_name, &link))
    }

    /// The prompt as the invite shows it, in two parts so the link stands apart.
    pub fn prompt_parts(&self) -> Option<(String, String)> {
        let prompt = self.prompt()?;
        let link = self.made.clone().unwrap_or_else(|| {
            let api = self
                .scope
                .as_ref()
                .map(|s| s.api.as_str())
                .unwrap_or_default();
            format!("{}{}", agents::link_preview(api), agents::UNMADE)
        });
        let lead = prompt.strip_suffix(&link).unwrap_or(&prompt).to_owned();
        let shown = link
            .split_once("://")
            .map_or(link.as_str(), |(_, rest)| rest)
            .replace(agents::UNMADE, "…");
        Some((lead, shown))
    }

    /// `copy`: nothing is made until Copy is pressed, and every press makes
    /// a new invite, each letting one Agent in after the owner allows it.
    pub fn copy_invite(&mut self) -> AgentsEffects {
        let Some(scope) = &self.scope else {
            return AgentsEffects::default();
        };
        if self.copy == CopyStatus::Copying {
            return AgentsEffects::default();
        }
        self.copy = CopyStatus::Copying;
        AgentsEffects {
            jobs: vec![AgentsJob::CreateLink {
                key: scope.key.clone(),
                client: scope.client.clone(),
                project: scope.project.clone(),
                project_name: scope.project_name.clone(),
                admission: Admission::SignIn,
            }],
            notify: true,
            ..Default::default()
        }
    }

    fn invited(&mut self, now_ms: i64) -> AgentsEffects {
        let here: HashSet<String> = self.agents.iter().map(|a| a.agent.id.clone()).collect();
        self.baseline = here.clone();
        self.invite = Some(here);
        self.invite_flow = Invite::Out(now_ms);
        self.turned_away = None;
        self.fresh_copy = true;
        let mut fx = AgentsEffects {
            fresh_timer: Some(Some(COPIED_FLASH)),
            invite_timer: Some(Some(INVITE_WAIT)),
            sync_ticker: true,
            poll: Some(self.poll_interval()),
            ..Default::default()
        };
        fx.merge(self.refresh());
        fx
    }

    /// `useAgentRequestAnswer`: the owner's answer to a waiting Agent.
    pub fn decide(&mut self, request: &str, allow: bool) -> AgentsEffects {
        let Some(scope) = &self.scope else {
            return AgentsEffects::default();
        };
        if !self.deciding.insert(request.to_owned()) {
            return AgentsEffects::default();
        }
        self.decision_failed = false;
        let name = self
            .requests
            .iter()
            .find(|r| r.id == request)
            .map(|r| r.name.clone());
        AgentsEffects {
            jobs: vec![AgentsJob::Decide {
                key: scope.key.clone(),
                client: scope.client.clone(),
                request_id: request.to_owned(),
                name,
                allow,
            }],
            notify: true,
            ..Default::default()
        }
    }

    pub fn confirm_remove(&mut self, agent: Option<String>) -> AgentsEffects {
        if self.removing.is_none() {
            self.confirming = agent;
            self.change_failed = false;
            return AgentsEffects {
                notify: true,
                ..Default::default()
            };
        }
        AgentsEffects::default()
    }

    pub fn remove(&mut self, agent: &str) -> AgentsEffects {
        let Some(scope) = &self.scope else {
            return AgentsEffects::default();
        };
        let Some(grant) = self
            .agents
            .iter()
            .find(|a| a.agent.id == agent)
            .map(|a| a.agent.grant_id.clone())
        else {
            return AgentsEffects::default();
        };
        if self.removing.is_some() {
            return AgentsEffects::default();
        }
        self.removing = Some(agent.to_owned());
        self.change_failed = false;
        AgentsEffects {
            jobs: vec![AgentsJob::Remove {
                key: scope.key.clone(),
                client: scope.client.clone(),
                project: scope.project.clone(),
                grant,
            }],
            notify: true,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::cloud::auth::model::ApiRequest;
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};

    struct ScriptedTransport {
        denied: Mutex<bool>,
        connections: Mutex<Value>,
        pending: Mutex<Value>,
        sessions: Mutex<Value>,
    }

    impl services::Transport for ScriptedTransport {
        fn request(&self, request: ApiRequest) -> services::Result<Value> {
            if request.path.ends_with("/workbench") {
                return Ok(json!({"workspace": {"id": "wb-1"}}));
            }
            if request.method == reqwest::Method::POST && request.path.ends_with("/agent-links") {
                return Ok(json!({"agent_url": "https://api.puppyone.ai/agent/pai_secret123456"}));
            }
            if request.path.ends_with("/decision") || request.path.contains("/grants/") {
                return Ok(json!({}));
            }
            if request.path.ends_with("/agent-links") {
                if *self.denied.lock().unwrap() {
                    return Err(Error::Status(403));
                }
                return Ok(json!({
                    "links": [],
                    "connections": self.connections.lock().unwrap().clone(),
                    "pending": self.pending.lock().unwrap().clone(),
                }));
            }
            if request.path.ends_with("/access/sessions") {
                return Ok(self.sessions.lock().unwrap().clone());
            }
            Ok(Value::Null)
        }
    }

    fn drive(core: &mut CloudAgentsCore, mut fx: AgentsEffects, now_ms: i64) -> Option<String> {
        let mut clipboard = fx.clipboard.take();
        while !fx.jobs.is_empty() {
            let jobs = std::mem::take(&mut fx.jobs);
            for job in jobs {
                let next = core.finish(job.run(), now_ms);
                if next.clipboard.is_some() {
                    clipboard = next.clipboard.clone();
                }
                fx.merge(next);
            }
        }
        clipboard
    }

    #[test]
    fn invite_knock_approve_connect_and_403_deny_work_without_gpui() {
        let transport = Arc::new(ScriptedTransport {
            denied: Mutex::new(false),
            connections: Mutex::new(json!([])),
            pending: Mutex::new(json!([])),
            sessions: Mutex::new(json!([])),
        });
        let client = Client::new(transport.clone());
        let mut core = CloudAgentsCore::new();
        let now = 1_700_000_000_000i64;

        let fx = core.attach(Some(AgentsScope {
            fixture: true,
            key: scope_key("https://api.puppyone.ai", "u1", 1, "p1"),
            project: "p1".into(),
            project_name: "Demo".into(),
            api: "https://api.puppyone.ai".into(),
            client: client.clone(),
        }));
        drive(&mut core, fx, now);
        assert!(core.known && core.manageable && core.agents.is_empty());

        // Open dialog -> invite mode -> copy link -> clipboard populated & Waiting.
        core.set_dialog_open(true);
        core.open(Opener::Invite);
        let fx = core.copy_invite();
        let clip = drive(&mut core, fx, now).expect("clipboard message");
        assert!(clip.contains("https://api.puppyone.ai/agent/pai_secret123456"));
        assert_eq!(core.copy, CopyStatus::Copied);
        assert_eq!(core.invite_phase_at(now), InvitePhase::Waiting);

        // Agent knocks -> phase becomes Knocking.
        *transport.pending.lock().unwrap() = json!([{
            "id": "req-1", "name": "Claude Code", "avatar": "claude",
            "admission": "sign_in", "requested_at": "2026-12-09T00:00:00Z",
            "expires_at": "2026-12-09T00:10:00Z"
        }]);
        let fx = core.refresh();
        drive(&mut core, fx, now + 1000);
        assert_eq!(core.invite_phase_at(now + 1000), InvitePhase::Knocking);

        // Owner approves -> agent connects -> phase transitions Connecting -> Joined.
        *transport.pending.lock().unwrap() = json!([]);
        *transport.connections.lock().unwrap() = json!([{
            "id": "a-1", "name": "Claude Code", "admission": "sign_in",
            "grant_id": "g-1", "connected_at": "2026-12-09T00:00:00Z",
            "expires_at": "2026-12-10T00:00:00Z"
        }]);
        let fx = core.decide("req-1", true);
        drive(&mut core, fx, now + 2000);
        assert_eq!(core.invite_phase_at(now + 2000), InvitePhase::Connecting);
        assert!(core.connect_overdue_at(now + 2000 + CONNECT_WAIT.as_millis() as i64));

        *transport.sessions.lock().unwrap() = json!([{
            "grant_id": "g-1", "state": "active",
            "created_at": "2026-12-09T00:00:00Z", "closed_at": null,
            "lease_until": "2099-01-01T00:00:00Z", "commands_running": 1,
            "last_command_at": "2026-12-09T00:00:01Z"
        }]);
        let fx = core.refresh();
        drive(&mut core, fx, now + 3000);
        assert_eq!(core.invite_phase_at(now + 3000), InvitePhase::Joined);

        // 403 ends polling and clears state.
        *transport.denied.lock().unwrap() = true;
        let fx = core.refresh();
        let res = core.finish(fx.jobs.into_iter().next().unwrap().run(), now + 4000);
        assert_eq!(res.poll, Some(None));
        assert!(!core.manageable && core.agents.is_empty());
        assert!(core.poll_interval().is_none());
    }

    fn sample_agent(id: &str) -> Value {
        json!({
            "id": id,
            "name": "Claude Code",
            "admission": "sign_in",
            "grant_id": format!("g-{id}"),
            "connected_at": "2026-10-30T12:00:00Z",
            "expires_at": null
        })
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

    /// Connected means any session of the Agent's grant is known; a list of
    /// sessions that could not be read says nothing either way.
    #[test]
    fn an_agent_is_connected_once_any_session_of_its_grant_is_known() {
        let at = |known, active, last: Option<&str>| WorkspaceAgent {
            agent: serde_json::from_value(sample_agent("c1")).unwrap(),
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
}
