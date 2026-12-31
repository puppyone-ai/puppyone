//! One open chat, run by desktop's own session client
//! ([`UnifiedSessionController`]) over the cloud computer's PuppyOne Server
//! (core's `CloudComputerSessionPort`, for both the built-in PuppyOne Agent
//! and the computer's pinned CLIs): history, the running turn as it streams,
//! send, stop and approvals, without waking the computer until a turn (or a
//! saved conversation) needs it. What the phone shows is the session's display
//! projected per turn, with the same step labels and lanes desktop's chat uses.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use po_contracts::agent::contract::activity_semantics::is_tool_activity;
use po_contracts::agent::contract::dto::{AgentProjection, Approval, Part, Turn as SourceTurn};
use po_contracts::agent::contract::reference_identity::normalize_agent_workspace_relative_path;
#[cfg(test)]
use po_contracts::agent::contract::session_port::AgentSessionPort;
use po_contracts::agent::contract::session_port::{InputPart, SubmitTurn};
use po_client::server_access::agent::remote::{LazyRemoteAgentSessionPort, RemoteSelection};
use po_contracts::wake::Wake;
use po_client::application::chat::domain::activity_presentation::{
    agent_activity_summary, command_metadata, format_agent_activity_label, output_for_activity,
};
use po_client::application::chat::domain::agent_tool_steps::{
    AgentToolStepSegment, agent_tool_step_segments_with, is_active_tool_status,
};
use po_client::application::chat::domain::error_presentation::present_turn_ending;
use po_client::application::chat::domain::interactions::{negative_decision, offers_decision};
use po_client::application::chat::domain::folding_policy::{FoldingPolicy, StepGroupKind};
use po_client::application::chat::domain::stream_presentation::{
    heal_streaming_markdown_tail, split_streaming_blocks,
};
use po_client::application::chat::domain::transcript_rows::{STANDARD_CONTROL_SIZE, build_agent_timeline};
use po_client::application::chat::domain::turn_timeline::{TimelineLane, classify_part_lane};
use po_client::application::chat::session::{
    ActivityRow, Delivery, SessionProgress, UnifiedSessionController, UnifiedSessionState,
};
use po_client::application::computers::cloud::{
    AgentChoice, CloudComputerSessionPort, SERVER_PHASE, built_in_agent, cloud_agent,
};

use crate::agents::PhaseSink;
use crate::markdown::{self, MdBlockInfo};
use crate::{MobileError, Shared};

/// The app's listener for one chat; called on a background thread.
#[uniffi::export(with_foreign)]
pub trait ChatEvents: Send + Sync {
    fn changed(&self);
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepLane {
    Think,
    Explore,
    Run,
    Edit,
    Wait,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct StepInfo {
    pub id: String,
    pub kind: StepLane,
    /// What it did (`Ran command`, `Read`, `Explored`, `Ran`…), as desktop says it.
    pub label: String,
    /// What it did it to: the command, the path, the query, or the folded summary.
    pub summary: String,
    pub output: String,
    /// Individual step lines when core's `FoldingPolicy` folded a run of steps.
    pub items: Vec<String>,
    pub running: bool,
    pub failed: bool,
    pub duration_ms: Option<f64>,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct TurnInfo {
    pub id: String,
    /// What was asked.
    pub prompt: String,
    /// Who asked, when it was a teammate.
    pub sender: Option<String>,
    pub steps: Vec<StepInfo>,
    /// The Agent's raw Markdown answer (useful for copy / share).
    pub answer: String,
    /// The Agent's answer parsed by core's Markdown engine (`domain::markdown`).
    pub answer_blocks: Vec<MdBlockInfo>,
    pub running: bool,
    pub queued: bool,
    /// `completed`, `failed`, `stopped`, … as the Cloud reports it.
    pub status: String,
    pub started_at_ms: Option<f64>,
    pub duration_ms: Option<f64>,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ApprovalInfo {
    pub turn_id: String,
    /// Opaque callback identity. Includes the turn even if the runtime reuses a request ID.
    pub action_id: String,
    pub title: String,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub reason: Option<String>,
    pub can_allow_once: bool,
    pub can_deny: bool,
    /// The Agent offers "allow for this session".
    pub can_allow_always: bool,
    pub resolving: bool,
}

fn action_id(request: &Approval) -> String {
    // Lengths keep opaque IDs unambiguous. A replacement in the same turn
    // and an explicit rejection each require a new tap on the refreshed card.
    format!(
        "{}:{}:{}:{}{}{}", request.sequence, request.turn_id.len(), request.request_id.len(),
        request.turn_id, request.request_id, request.reply_status.as_deref().unwrap_or_default()
    )
}

#[derive(uniffi::Enum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatProgress {
    #[default]
    Idle,
    Working,
    Queued,
    Approval,
    Question,
}

impl From<SessionProgress> for ChatProgress {
    fn from(progress: SessionProgress) -> Self {
        match progress {
            SessionProgress::Idle => Self::Idle,
            SessionProgress::Working => Self::Working,
            SessionProgress::Queued => Self::Queued,
            SessionProgress::Approval => Self::Approval,
            SessionProgress::Question => Self::Question,
        }
    }
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageDelivery {
    Sending,
    Refused,
    Unknown,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct OutgoingInfo {
    pub id: String,
    pub prompt: String,
    pub delivery: MessageDelivery,
    pub retry_id: Option<String>,
}

#[derive(uniffi::Enum, Clone, Copy, Debug)]
pub enum ApprovalDecision {
    Once,
    Always,
    Deny,
}

/// How far a message on its way out got before the computer's Server took it.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatReach {
    /// The computer is waking.
    Waking,
    /// The computer is up; its PuppyOne Server is awaited.
    Connecting,
}

#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct ChatInfo {
    /// Set once the Cloud has the session (after its first message).
    pub session_id: Option<String>,
    pub title: Option<String>,
    pub turns: Vec<TurnInfo>,
    /// The message on its way out, before the Cloud shows its turn; it stays,
    /// with `error`, when sending it failed.
    pub outgoing: Option<OutgoingInfo>,
    pub progress: ChatProgress,
    /// Stable identity of the row to present on compact surfaces. An
    /// absent cursor must not be replaced with the last transcript row.
    pub activity_row_id: Option<String>,
    /// While that message waits for the computer: waking it, then its Server.
    pub reach: Option<ChatReach>,
    pub loading: bool,
    pub running: bool,
    pub submitting: bool,
    pub stopping: bool,
    pub approval: Option<ApprovalInfo>,
    /// Why the chat stopped: the message could not go, or the last turn
    /// ended badly (with the reason the computer gave).
    pub error: Option<String>,
    /// Includes ownership and the session capability.
    pub read_only: bool,
}

/// `info.turns` contains only changed rows. `order` is authoritative for
/// deletions and moves. A lost cursor gets a full reset, never a partial patch.
#[derive(uniffi::Record)]
pub struct ChatUpdate {
    pub revision: u64,
    pub reset: bool,
    pub order: Vec<String>,
    pub info: ChatInfo,
}

struct CachedTurn {
    source: Arc<SourceTurn>,
    parts: Vec<Arc<Part>>,
    view: Arc<TurnInfo>,
}

#[derive(Default)]
struct TurnCache {
    revision: u64,
    rows: HashMap<String, CachedTurn>,
}

enum Target {
    Personal(Arc<crate::SharedFolder>, Arc<LazyRemoteAgentSessionPort>),
    Cloud(CloudTarget),
}

struct CloudTarget {
    lease: po_client::cloud_access::account::Cancellation,
    shared: std::sync::Weak<Shared>,
    account: po_client::cloud_access::account::model::Binding,
    computer: String,
    phase: PhaseSink,
    port: Mutex<Arc<CloudComputerSessionPort>>,
}

impl Drop for CloudTarget {
    fn drop(&mut self) {
        self.lease.cancel();
    }
}

#[derive(uniffi::Object)]
pub struct LiveChat {
    target: Option<Target>,
    cache: Mutex<TurnCache>,
    controller: UnifiedSessionController,
    closed: Arc<AtomicBool>,
    /// Where reaching the computer for a turn is.
    reach: Arc<Mutex<Option<ChatReach>>>,
}

pub(crate) fn open(
    shared: &Arc<Shared>,
    target: crate::MachineTarget,
    session_id: Option<String>,
    cli_id: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    events: Arc<dyn ChatEvents>,
) -> Result<Arc<LiveChat>, MobileError> {
    let binding = shared
        .broker
        .signed_in_binding()
        .ok_or(MobileError::Failed {
            reason: "Not signed in.".into(),
        })?;
    let lease = shared.selected_project(&binding, &target).ok_or_else(|| MobileError::Failed {
        reason: "Cloud computer access was withdrawn.".into(),
    })?;
    let computer_id = target.id;
    let agent = match cli_id.as_deref() {
        Some(id) => cloud_agent(id).ok_or_else(|| MobileError::Failed { reason: "Unknown Agent.".into() })?,
        None => built_in_agent(),
    };
    let (saved_model, saved_effort) = shared.agents.chosen(&computer_id, &agent);
    let choice = AgentChoice {
        agent,
        model: model.filter(|m| !m.trim().is_empty()).or(saved_model),
        effort: effort.filter(|e| !e.trim().is_empty()).or(saved_effort),
    };
    let (wake, changes) = Wake::channel();
    let reach = Arc::new(Mutex::new(None));
    let on_phase: PhaseSink = {
        let reach = reach.clone();
        let wake = wake.clone();
        Arc::new(move |phase: Option<&str>| {
            let next = phase.map(|p| if p == SERVER_PHASE { ChatReach::Connecting } else { ChatReach::Waking });
            let mut now = reach.lock().unwrap();
            if *now != next {
                *now = next;
                drop(now);
                wake.notify();
            }
        })
    };
    let port = shared
        .agents
        .computer_port_with(&computer_id, choice, on_phase.clone())
        .map_err(|reason| MobileError::Failed { reason })?;

    if lease.is_cancelled() || shared.broker.signed_in_binding().as_ref() != Some(&binding) {
        return Err(MobileError::Failed { reason: "Cloud computer access changed.".into() });
    }
    let controller = UnifiedSessionController::new(port.clone(), session_id, Some(binding.user.clone()), wake);
    let target = Target::Cloud(CloudTarget {
        lease: lease.clone(),
        shared: Arc::downgrade(shared), account: binding, computer: computer_id,
        phase: on_phase, port: Mutex::new(port),
    });
    let chat = attach(controller, target, changes, events.clone(), reach);
    let weak = Arc::downgrade(&chat);
    crate::runtime::get().spawn(async move {
        lease.cancelled().await;
        if let Some(chat) = weak.upgrade()
            && !chat.closed.swap(true, Ordering::SeqCst)
        {
            chat.controller.close();
            events.changed();
        }
    });
    Ok(chat)
}

pub(crate) fn open_personal(
    user: String, folder: Arc<crate::SharedFolder>,
    port: Arc<LazyRemoteAgentSessionPort>, session_id: Option<String>, events: Arc<dyn ChatEvents>,
) -> Result<Arc<LiveChat>, MobileError> {
    let (wake, changes) = Wake::channel();
    let controller = UnifiedSessionController::new(port.clone(), session_id, Some(user), wake);
    let target = Target::Personal(folder, port);
    Ok(attach(controller, target, changes, events, Arc::default()))
}

fn attach(
    controller: UnifiedSessionController, target: Target, changes: async_channel::Receiver<()>,
    events: Arc<dyn ChatEvents>, reach: Arc<Mutex<Option<ChatReach>>>,
) -> Arc<LiveChat> {
    let closed = Arc::new(AtomicBool::new(false));
    let stop = closed.clone();
    std::thread::spawn(move || {
        while changes.recv_blocking().is_ok() {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            events.changed();
        }
    });
    Arc::new(LiveChat {
        target: Some(target),
        cache: Mutex::default(),
        controller,
        closed,
        reach,
    })
}

impl LiveChat {
    fn active(&self) -> bool {
        !self.closed.load(Ordering::SeqCst) && match &self.target {
            Some(Target::Personal(folder, _)) => folder.current(po_client::server_access::protocol::Capability::Agent).is_ok(),
            Some(Target::Cloud(target)) => !target.lease.is_cancelled()
                && target.shared.upgrade().is_some_and(|s| s.directories().cloud()
                    && s.broker.signed_in_binding().as_ref() == Some(&target.account)),
            None => true,
        }
    }
}

#[uniffi::export]
impl LiveChat {
    /// Reconcile a saved chat without losing its history cursor or in-flight
    /// state. False means a settled live Server handle should be reopened.
    pub fn refresh_history(&self) -> bool {
        if !self.active() { return true; }
        let Some(target) = &self.target else { return false };
        let state = self.controller.snapshot();
        if state.loading || state.submitting { return true; }
        let Some(id) = state.session_id.as_deref() else { return true };
        let Target::Cloud(target) = target else { return true };
        if !target.port.lock().unwrap().invalidate_history(id) {
            // A live run already owns its Server feed. Never replace that feed or
            // start a second connection in response to a notification.
            return state.running() || state.resolving;
        }
        self.controller.refresh_display();
        true
    }

    /// What the chat shows now.
    pub fn info(&self) -> ChatInfo {
        self.read_update(0).info
    }

    pub fn read_update(&self, after: u64) -> ChatUpdate {
        let mut cache = self.cache.lock().unwrap();
        if !self.active() {
            cache.rows.clear();
            cache.revision = cache.revision.saturating_add(1);
            return ChatUpdate {
                revision: cache.revision, reset: true, order: vec![],
                info: ChatInfo { error: Some("Chat is no longer open.".into()), read_only: true, ..Default::default() },
            };
        }
        let (state, projection) = self.controller.snapshot_with_display();
        let presentation = state.presentation(&projection);
        let requests = &presentation.interactions;
        let approval = requests.primary_approval().map(|a| ApprovalInfo {
            turn_id: a.turn_id.clone(),
            action_id: action_id(a),
            title: a.title.trim().to_owned(),
            command: a.command.clone().filter(|c| !c.is_empty()),
            cwd: a.cwd.clone().filter(|c| !c.is_empty()),
            reason: a.reason.clone().filter(|r| !r.is_empty()),
            can_allow_once: offers_decision(a, "accept"),
            can_allow_always: offers_decision(a, "acceptForSession"),
            can_deny: negative_decision(a).is_some(),
            resolving: requests.approval_pending(a),
        });
        let outgoing = presentation.outgoing.map(|item| OutgoingInfo {
            id: item.request_id.map(|id| format!("pending:{id}"))
                .unwrap_or_else(|| "pending:".into()),
            prompt: item.prompt.to_owned(),
            retry_id: item.retry_id.map(str::to_owned),
            delivery: match item.delivery {
                Delivery::Sending => MessageDelivery::Sending,
                Delivery::Refused => MessageDelivery::Refused,
                Delivery::Unknown => MessageDelivery::Unknown,
            },
        });
        let reset = after == 0 || after != cache.revision;
        let (rows, turns) = cache.project(presentation.running_turn_id, &projection, reset);
        let ending = (outgoing.is_none() && presentation.progress == SessionProgress::Idle)
            .then(|| turn_ending(&state))
            .flatten();
        let info = ChatInfo {
            session_id: state.session_id.clone(),
            title: state.record_title.clone().filter(|t| !t.trim().is_empty()),
            turns,
            activity_row_id: match presentation.activity {
                Some(ActivityRow::Turn(id)) => Some(id.to_owned()),
                Some(ActivityRow::Outgoing) => outgoing.as_ref().map(|o| o.id.clone()),
                None => None,
            },
            outgoing,
            progress: presentation.progress.into(),
            reach: if state.submitting { *self.reach.lock().unwrap() } else { None },
            loading: state.loading,
            running: state.is_running,
            submitting: state.submitting,
            stopping: state.stopping,
            approval,
            error: state
                .error
                .as_ref()
                .map(|e| e.message.clone())
                .or_else(|| {
                    state
                        .diagnostic
                        .as_ref()
                        .filter(|d| d.blocking)
                        .map(|d| d.summary.clone())
                })
                .or(ending),
            read_only: presentation.read_only,
        };
        ChatUpdate { revision: cache.revision, reset, order: rows.iter().map(|t| t.id.clone()).collect(), info }
    }

    /// A provider is pinned by the first turn. Changing the computer's picker
    /// defaults must not silently redirect an existing conversation.
    pub fn choose(&self, cli_id: Option<String>, model: Option<String>, effort: Option<String>) -> bool {
        if let Some(Target::Personal(_, port)) = &self.target {
            let Some(provider) = cli_id else { return false };
            let state = self.controller.snapshot();
            if self.closed.load(Ordering::SeqCst) || !self.active() || state.session_id.is_none()
                || state.submitting || state.running() || state.is_read_only()
            { return false; }
            return port.choose_reply(RemoteSelection { provider, model, effort, mode: None });
        }
        let Some(Target::Cloud(target)) = &self.target else { return false };
        let Some(shared) = target.shared.upgrade() else { return false };
        let mut port = target.port.lock().unwrap();
        let state = self.controller.snapshot();
        if !self.active() || state.submitting || state.running() || state.is_read_only()
        { return false; }
        let agent = match cli_id {
            None => built_in_agent(),
            Some(id) => match cloud_agent(&id) { Some(a) => a, None => return false },
        };
        if port.agent() == agent {
            port.choose(model, effort);
        } else {
            if state.session_id.is_some() || !self.controller.projection().turns.is_empty() { return false; }
            let choice = AgentChoice { agent, model, effort };
            let Ok(next) = shared.agents.computer_port_with(&target.computer, choice, target.phase.clone()) else { return false };
            self.controller.switch_port(next.clone());
            *port = next;
        }
        true
    }

    /// Sends a message (a new chat's first message creates its session). It
    /// shows at once as the chat's pending prompt, until its turn arrives.
    pub fn send(&self, text: String) -> Result<(), MobileError> {
        self.send_workspace_files(text, Vec::new())
    }

    /// Files already on this Server are workspace mentions, not uploaded bytes or
    /// an instruction interpolated into the user's text. The Server resolves them.
    pub fn send_workspace_files(&self, text: String, paths: Vec<String>) -> Result<(), MobileError> {
        let _selection = match &self.target {
            Some(Target::Cloud(target)) => Some(target.port.lock().unwrap()),
            _ => None,
        };
        if !self.active() { return Err(MobileError::Failed { reason: "Chat is no longer open.".into() }); }
        let mut turn = SubmitTurn::default();
        if !paths.is_empty() {
            turn.parts.push(InputPart::Text { text: text.clone() });
            for path in paths {
                let value = serde_json::Value::String(path);
                let relative_path = normalize_agent_workspace_relative_path(Some(&value))
                    .filter(|p| p != "." && value.as_str() == Some(p.as_str()))
                    .ok_or_else(|| MobileError::Failed { reason: "Choose a file inside this workspace.".into() })?;
                turn.parts.push(InputPart::WorkspaceMention { relative_path, display_name: None });
            }
        }
        self.controller.set_draft(text);
        let result = if turn.parts.is_empty() {
            self.controller.submit_draft()
        } else {
            self.controller.submit(turn.parts)
        };
        result.map(|_| ()).map_err(|e| MobileError::Failed { reason: e.message })
    }

    pub fn retry_refused(&self, request_id: String) -> Result<(), MobileError> {
        let _selection = match &self.target {
            Some(Target::Cloud(target)) => Some(target.port.lock().unwrap()),
            _ => None,
        };
        if !self.active() { return Err(MobileError::Failed { reason: "Chat is no longer open.".into() }); }
        self.controller.retry_refused(&request_id)
            .map(|_| ()).map_err(|e| MobileError::Failed { reason: e.message })
    }

    pub fn stop(&self) {
        if self.active() { self.controller.stop(); }
    }

    pub fn approve(&self, action: String, decision: ApprovalDecision) {
        if !self.active() { return; }
        let (state, display) = self.controller.snapshot_with_display();
        let requests = state.interactions(&display);
        let Some(request) = requests.primary_approval().filter(|a| action_id(a) == action) else {
            return;
        };
        let id = match decision {
            ApprovalDecision::Once => "accept",
            ApprovalDecision::Always => "acceptForSession",
            ApprovalDecision::Deny => {
                let Some(id) = negative_decision(request) else { return };
                id
            }
        };
        self.controller.resolve_approval(&request.into(), id);
    }

    pub fn dismiss_error(&self) {
        self.controller.dismiss_error();
    }

    /// The chat left the screen (`close` is taken by Kotlin's `AutoCloseable`).
    pub fn leave(&self) {
        if !self.closed.swap(true, Ordering::SeqCst) {
            if let Some(Target::Cloud(target)) = &self.target { target.lease.cancel(); }
            self.controller.close();
        }
    }
}

/// The chat's line for a last turn that ended badly (failed, in conflict, or
/// with its outcome unknown): core's words, as desktop's card says them, the
/// reason after the heading.
fn turn_ending(state: &UnifiedSessionState) -> Option<String> {
    let ending = state.exceptional_state.as_deref()?;
    let words = present_turn_ending(
        ending,
        state.exceptional_message.as_deref(),
        state.exceptional_code.as_deref(),
    );
    Some(words.line())
}

/// Projects `AgentProjection` into turns using core's `transcript_rows`,
/// `agent_tool_steps`, `folding_policy`, and `domain::markdown`.
impl TurnCache {
    fn project(
        &mut self,
        running_turn_id: Option<&str>,
        projection: &AgentProjection,
        reset: bool,
    ) -> (Vec<Arc<TurnInfo>>, Vec<TurnInfo>) {
        let mut previous = std::mem::take(&mut self.rows);
        self.revision += 1;
        let mut changed = Vec::new();
        let timeline = build_agent_timeline(projection, STANDARD_CONTROL_SIZE, None);
        let visible_ids: HashSet<&str> = timeline.rows.iter().map(|r| r.part_id.as_str()).collect();

        let rows = projection.turns.iter().map(|turn| {
            let mut prompt = String::new();
            let mut sender = None;
            let mut answer_parts: Vec<&str> = Vec::new();
            let mut steps = Vec::new();
            let mut pending_tools: Vec<Arc<Part>> = Vec::new();

            let turn_parts: Vec<Arc<Part>> = if !turn.part_ids.is_empty() {
                turn.part_ids
                    .iter()
                    .filter(|id| visible_ids.contains(id.as_str()))
                    .filter_map(|id| timeline.parts.get(id).cloned())
                    .collect()
            } else {
                timeline
                    .rows
                    .iter()
                    .filter(|row| row.turn_id.as_deref() == Some(turn.id.as_str()))
                    .filter_map(|row| timeline.parts.get(&row.part_id).cloned())
                    .collect()
            };

            let running = running_turn_id == Some(turn.id.as_str());
            if let Some(old) = previous.remove(&turn.id)
                && old.source == *turn && old.parts == turn_parts && old.view.running == running
            {
                let view = old.view.clone();
                self.rows.insert(turn.id.clone(), old);
                if reset { changed.push((*view).clone()); }
                return view;
            }
            let flush_tools = |tools: &mut Vec<Arc<Part>>, steps: &mut Vec<StepInfo>| {
                if tools.is_empty() {
                    return;
                }
                for segment in agent_tool_step_segments_with(tools, FoldingPolicy::DEFAULT) {
                    match segment {
                        AgentToolStepSegment::Step { part, .. } => {
                            if let Some(step) = step_from_part(&part) {
                                steps.push(step);
                            }
                        }
                        AgentToolStepSegment::Group { id, kind, parts } => {
                            steps.push(step_from_group(id, kind, &parts));
                        }
                    }
                }
                tools.clear();
            };

            for part in &turn_parts {
                match part.kind.as_str() {
                    "user" => {
                        flush_tools(&mut pending_tools, &mut steps);
                        if prompt.is_empty() {
                            prompt = part.text.clone();
                            if part.sender_is_self == Some(false) {
                                sender = part.sender_name.clone();
                            }
                        }
                    }
                    "assistant" => {
                        flush_tools(&mut pending_tools, &mut steps);
                        if !part.text.trim().is_empty() {
                            answer_parts.push(&part.text);
                        }
                    }
                    _ if is_tool_activity(part.as_ref()) => {
                        pending_tools.push(part.clone());
                    }
                    _ => {
                        flush_tools(&mut pending_tools, &mut steps);
                        if let Some(step) = step_from_part(part) {
                            steps.push(step);
                        }
                    }
                }
            }
            flush_tools(&mut pending_tools, &mut steps);

            let mut answer = answer_parts.join("\n\n");
            if running {
                // The block still streaming is closed the way desktop closes it.
                let (stable, tail) = split_streaming_blocks(&answer);
                answer = format!("{stable}{}", heal_streaming_markdown_tail(tail).0);
            }
            let answer_blocks = markdown::parse_str(&answer);
            let view = Arc::new(TurnInfo {
                id: turn.id.clone(),
                prompt,
                sender,
                steps,
                answer,
                answer_blocks,
                running,
                queued: turn.is_queued(),
                status: turn.status.clone(),
                started_at_ms: turn.started_at_ms,
                duration_ms: turn.duration_ms,
            });
            changed.push((*view).clone());
            self.rows.insert(turn.id.clone(), CachedTurn {
                source: turn.clone(),
                parts: turn_parts,
                view: view.clone(),
            });
            view
        }).collect();
        (rows, changed)
    }
}

fn step_from_part(part: &Part) -> Option<StepInfo> {
    let kind = match classify_part_lane(part)? {
        TimelineLane::Think => StepLane::Think,
        TimelineLane::Explore => StepLane::Explore,
        TimelineLane::Run => StepLane::Run,
        TimelineLane::Edit => StepLane::Edit,
        TimelineLane::Waiting => StepLane::Wait,
        TimelineLane::Output => return None,
    };
    let status = part.status.as_str();
    let (_, duration_ms) = command_metadata(part);
    Some(StepInfo {
        id: part.id.clone(),
        kind,
        label: if kind == StepLane::Think { String::new() } else { format_agent_activity_label(part) },
        summary: if kind == StepLane::Think { part.text.clone() } else { agent_activity_summary(part) },
        output: output_for_activity(part),
        items: Vec::new(),
        running: is_active_tool_status(status) || status == "queued",
        failed: matches!(status, "failed" | "blocked" | "declined" | "error"),
        duration_ms,
    })
}

fn step_from_group(id: String, group: StepGroupKind, parts: &[Arc<Part>]) -> StepInfo {
    let (label, summary) = group.title_and_summary();
    let kind = match group {
        StepGroupKind::Explored { .. } => StepLane::Explore,
        StepGroupKind::Commands { .. } => StepLane::Run,
    };
    let items: Vec<String> = parts
        .iter()
        .map(|part| {
            let l = format_agent_activity_label(part.as_ref());
            let s = agent_activity_summary(part.as_ref());
            if s.is_empty() { l } else { format!("{l} {s}") }
        })
        .collect();
    let failed = parts
        .iter()
        .any(|p| matches!(p.status.as_str(), "failed" | "blocked" | "declined" | "error"));
    let total_ms: f64 = parts
        .iter()
        .filter_map(|p| command_metadata(p.as_ref()).1)
        .sum();
    StepInfo {
        id,
        kind,
        label,
        summary,
        output: String::new(),
        items,
        running: false,
        failed,
        duration_ms: (total_ms > 0.0).then_some(total_ms),
    }
}

#[cfg(test)]
#[path = "../../../tests/regression/chat/unit/po_mobile/chat.rs"]
mod unit_tests;
