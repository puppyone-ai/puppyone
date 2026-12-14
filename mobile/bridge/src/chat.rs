//! One open chat, run by desktop's own session client
//! ([`UnifiedSessionController`]) over the cloud computer's PuppyOne Host
//! (core's `CloudComputerSessionPort`, for both the built-in PuppyOne Agent
//! and the computer's pinned CLIs): history, the running turn as it streams,
//! send, stop and approvals, without waking the computer until a turn (or a
//! saved conversation) needs it. What the phone shows is the session's display
//! projected per turn, with the same step labels and lanes desktop's chat uses.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use po_contracts::agent::contract::activity_semantics::is_tool_activity;
use po_contracts::agent::contract::dto::{AgentProjection, Part, Turn as SourceTurn};
#[cfg(test)]
use po_contracts::agent::contract::session_port::AgentSessionPort;
use po_contracts::wake::Wake;
use po_client::features::chat_session::domain::activity_presentation::{
    agent_activity_summary, command_metadata, format_agent_activity_label, output_for_activity,
};
use po_client::features::chat_session::domain::agent_tool_steps::{
    AgentToolStepSegment, agent_tool_step_segments_with, is_active_tool_status,
};
use po_client::features::chat_session::domain::error_presentation::present_turn_ending;
use po_client::features::chat_session::domain::folding_policy::{FoldingPolicy, StepGroupKind};
use po_client::features::chat_session::domain::stream_presentation::{
    heal_streaming_markdown_tail, split_streaming_blocks,
};
use po_client::features::chat_session::domain::transcript_rows::{
    STANDARD_CONTROL_SIZE, build_agent_timeline,
};
use po_client::features::chat_session::domain::turn_timeline::{TimelineLane, classify_part_lane};
use po_client::features::chat_session::session::{UnifiedSessionController, UnifiedSessionState};
use po_client::features::session_ports::cloud_computer::{
    AgentChoice, CloudComputerSessionPort, HOST_PHASE, built_in_agent, cloud_agent,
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
    /// `completed`, `failed`, `stopped`, … as the Cloud reports it.
    pub status: String,
    pub started_at_ms: Option<f64>,
    pub duration_ms: Option<f64>,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ApprovalInfo {
    pub request_id: String,
    pub title: String,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub reason: Option<String>,
    /// The Agent offers "allow for this session".
    pub can_allow_always: bool,
    pub resolving: bool,
}

#[derive(uniffi::Enum, Clone, Copy, Debug)]
pub enum ApprovalDecision {
    Once,
    Always,
    Deny,
}

/// How far a message on its way out got before the computer's Host took it.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatReach {
    /// The computer is waking.
    Waking,
    /// The computer is up; its PuppyOne Host is awaited.
    Connecting,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct ChatInfo {
    /// Set once the Cloud has the session (after its first message).
    pub session_id: Option<String>,
    pub title: Option<String>,
    pub turns: Vec<TurnInfo>,
    /// The message on its way out, before the Cloud shows its turn; it stays,
    /// with `error`, when sending it failed.
    pub pending_prompt: Option<String>,
    /// While that message waits for the computer: waking it, then its Host.
    pub reach: Option<ChatReach>,
    pub loading: bool,
    pub running: bool,
    pub submitting: bool,
    pub stopping: bool,
    pub approval: Option<ApprovalInfo>,
    /// Why the chat stopped: the message could not go, or the last turn
    /// ended badly (with the reason the computer gave).
    pub error: Option<String>,
    /// Owned by someone else in a shared Project: read-only here.
    pub teammate: bool,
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

struct Target {
    shared: std::sync::Weak<Shared>,
    account: po_workspace::cloud::auth::model::Binding,
    computer: String,
    phase: PhaseSink,
    port: Mutex<Arc<CloudComputerSessionPort>>,
}

#[derive(uniffi::Object)]
pub struct LiveChat {
    target: Option<Target>,
    cache: Mutex<TurnCache>,
    controller: UnifiedSessionController,
    closed: Arc<AtomicBool>,
    /// The message sent here, shown until its turn appears.
    sent: Mutex<Option<Sent>>,
    /// Where reaching the computer for a turn is.
    reach: Arc<Mutex<Option<ChatReach>>>,
}

/// A message sent from this chat: shown at once, until the display has its
/// turn, or with why it could not go.
struct Sent {
    text: String,
    /// The display's turns when it was sent: its own turn comes after them.
    after: usize,
    /// Sending it failed before the machine had it.
    error: Option<String>,
}

pub(crate) fn open(
    shared: &Arc<Shared>,
    computer_id: String,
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
            let next = phase.map(|p| if p == HOST_PHASE { ChatReach::Connecting } else { ChatReach::Waking });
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

    let controller = UnifiedSessionController::new(port.clone(), session_id, Some(binding.user.clone()), wake);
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
    Ok(Arc::new(LiveChat {
        target: Some(Target {
            shared: Arc::downgrade(shared), account: binding, computer: computer_id,
            phase: on_phase, port: Mutex::new(port),
        }),
        cache: Mutex::default(),
        controller,
        closed,
        sent: Mutex::new(None),
        reach,
    }))
}

fn uuid_like() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("new-{nanos:x}")
}

impl LiveChat {
    fn active(&self) -> bool {
        !self.closed.load(Ordering::SeqCst) && self.target.as_ref().is_none_or(|target| {
            target.shared.upgrade().and_then(|s| s.broker.signed_in_binding()).as_ref() == Some(&target.account)
        })
    }
}

#[uniffi::export]
impl LiveChat {
    /// Reconcile a saved chat without losing its history cursor or in-flight
    /// state. False means a settled live Host handle should be reopened.
    pub fn refresh_history(&self) -> bool {
        if !self.active() { return true; }
        let Some(target) = &self.target else { return false };
        let state = self.controller.snapshot();
        if state.loading || state.submitting { return true; }
        let Some(id) = state.session_id.as_deref() else { return true };
        if !target.port.lock().unwrap().invalidate_history(id) {
            // A live run already owns its Host feed. Never replace that feed or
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
        let state = self.controller.snapshot();
        let projection = self.controller.projection();
        let approval = projection.approvals.first().map(|a| ApprovalInfo {
            request_id: a.request_id.clone(),
            title: a.title.trim().to_owned(),
            command: a.command.clone().filter(|c| !c.is_empty()),
            cwd: a.cwd.clone().filter(|c| !c.is_empty()),
            reason: a.reason.clone().filter(|r| !r.is_empty()),
            can_allow_always: a.available_decisions.iter().any(|d| d == "acceptForSession"),
            resolving: state.resolving
                || matches!(a.reply_status.as_deref(), Some("queued" | "sending" | "sent" | "accepted")),
        });
        let teammate = match (&state.owner_user_id, &state.current_user_id) {
            (Some(owner), Some(me)) => !owner.is_empty() && owner != me,
            _ => false,
        };
        let reset = after == 0 || after != cache.revision;
        let (rows, turns) = cache.project(&projection, reset);
        let (sent, sent_error) = self.pending(&state, &rows);
        // How the last turn ended, once nothing new is on its way.
        let ending = (sent.is_none() && !state.submitting && !state.is_running)
            .then(|| turn_ending(&state))
            .flatten();
        let info = ChatInfo {
            session_id: state.session_id.clone(),
            title: state.title_hint.clone().filter(|t| !t.trim().is_empty()),
            turns,
            pending_prompt: state.pending_prompt.clone().filter(|p| !p.trim().is_empty()).or(sent),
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
                .or(sent_error)
                .or(ending),
            teammate,
        };
        ChatUpdate { revision: cache.revision, reset, order: rows.iter().map(|t| t.id.clone()).collect(), info }
    }

    /// A provider is pinned by the first turn. Changing the computer's picker
    /// defaults must not silently redirect an existing conversation.
    pub fn choose(&self, cli_id: Option<String>, model: Option<String>, effort: Option<String>) -> bool {
        let Some(target) = &self.target else { return false };
        let Some(shared) = target.shared.upgrade() else { return false };
        let mut port = target.port.lock().unwrap();
        let state = self.controller.snapshot();
        if self.closed.load(Ordering::SeqCst) || state.submitting || state.running()
            || state.is_teammate_readonly() || shared.broker.signed_in_binding().as_ref() != Some(&target.account)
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
        let _selection = self.target.as_ref().map(|target| target.port.lock().unwrap());
        if !self.active() { return Err(MobileError::Failed { reason: "Chat is no longer open.".into() }); }
        let after = self.controller.projection().turns.len();
        *self.sent.lock().unwrap() = Some(Sent {
            text: text.clone(),
            after,
            error: None,
        });
        self.controller.set_draft(text);
        self.controller.submit_draft().map(|_| ()).map_err(|e| {
            if let Some(sent) = self.sent.lock().unwrap().as_mut() {
                sent.error = Some(e.message.clone());
            }
            MobileError::Failed { reason: e.message }
        })
    }

    pub fn stop(&self) {
        if self.active() { self.controller.stop(); }
    }

    pub fn approve(&self, request_id: String, decision: ApprovalDecision) {
        if !self.active() { return; }
        let (allow, id) = match decision {
            ApprovalDecision::Once => (true, "accept"),
            ApprovalDecision::Always => (true, "acceptForSession"),
            ApprovalDecision::Deny => (false, "decline"),
        };
        let display = self.controller.projection();
        let Some(request) = display.approvals.first().filter(|r| r.request_id == request_id) else { return };
        if matches!(request.reply_status.as_deref(), Some("queued" | "sending" | "sent" | "accepted"))
            || (!request.available_decisions.is_empty() && !request.available_decisions.iter().any(|d| d == id))
            || (matches!(decision, ApprovalDecision::Always) && request.available_decisions.is_empty())
        { return; }
        self.controller.resolve_approval(request_id, uuid_like(), allow, Some(id.into()));
    }

    pub fn dismiss_error(&self) {
        if let Some(sent) = self.sent.lock().unwrap().as_mut() {
            sent.error = None;
        }
        self.controller.dismiss_error();
    }

    /// The chat left the screen (`close` is taken by Kotlin's `AutoCloseable`).
    pub fn leave(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.controller.close();
    }
}

impl LiveChat {
    /// The message sent here while its turn has not arrived, and why it
    /// could not go; forgotten once the display has its turn.
    fn pending(&self, state: &UnifiedSessionState, turns: &[Arc<TurnInfo>]) -> (Option<String>, Option<String>) {
        settle_sent(
            &mut self.sent.lock().unwrap(),
            state.submitting || state.loading,
            state.error.is_some(),
            turns,
        )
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

/// What `slot`'s message shows as now: the message (and why it failed) until
/// the display has its turn, then nothing. `busy` is the client still sending
/// or loading; `failed` it holds an error.
fn settle_sent(
    slot: &mut Option<Sent>,
    busy: bool,
    failed: bool,
    turns: &[impl std::borrow::Borrow<TurnInfo>],
) -> (Option<String>, Option<String>) {
    let Some(sent) = slot.as_ref() else {
        return (None, None);
    };
    let want = sent.text.trim();
    let arrived = turns.iter().skip(sent.after).any(|t| t.borrow().prompt.trim() == want)
        // A machine that words the prompt its own way: the send went
        // through and the display has grown since.
        || (!busy && !failed && sent.error.is_none() && turns.len() > sent.after);
    if arrived {
        *slot = None;
        return (None, None);
    }
    (Some(sent.text.clone()), sent.error.clone())
}

/// Projects `AgentProjection` into turns using core's `transcript_rows`,
/// `agent_tool_steps`, `folding_policy`, and `domain::markdown`.
impl TurnCache {
    fn project(
        &mut self,
        projection: &AgentProjection,
        reset: bool,
    ) -> (Vec<Arc<TurnInfo>>, Vec<TurnInfo>) {
        let mut previous = std::mem::take(&mut self.rows);
        self.revision += 1;
        let mut changed = Vec::new();
        let timeline = build_agent_timeline(projection, STANDARD_CONTROL_SIZE, None);
        let visible_ids: HashSet<&str> = timeline.rows.iter().map(|r| r.part_id.as_str()).collect();
        let running_turn = projection.running_turn();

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

            let running = turn.status == "running" || running_turn == Some(turn.id.as_str());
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
mod unit_tests {
    use super::*;
    use po_contracts::agent::contract::dto::{TimelineRow, Turn};

    fn make_tool(id: &str, kind: &str, tool: &str, status: &str, path_or_cmd: &str, seq: i64) -> Arc<Part> {
        let mut detail = serde_json::Map::new();
        detail.insert("tool".into(), serde_json::json!(tool));
        if kind == "command" || tool == "bash" {
            detail.insert("command".into(), serde_json::json!(path_or_cmd));
        } else {
            detail.insert("path".into(), serde_json::json!(path_or_cmd));
        }
        Arc::new(Part {
            id: id.into(),
            kind: kind.into(),
            status: status.into(),
            detail: serde_json::from_value(serde_json::Value::Object(detail)).unwrap(),
            turn_id: Some("turn-1".into()),
            sequence: seq,
            ..Part::default()
        })
    }

    #[test]
    fn turns_apply_core_visibility_tool_folding_and_markdown_parsing() {
        let user = Arc::new(Part {
            id: "u1".into(),
            kind: "user".into(),
            text: "Inspect files and run tests".into(),
            turn_id: Some("turn-1".into()),
            sequence: 1,
            ..Part::default()
        });
        let usage = Arc::new(Part {
            id: "usage1".into(),
            kind: "usage".into(),
            turn_id: Some("turn-1".into()),
            sequence: 2,
            ..Part::default()
        });
        let read1 = make_tool("r1", "tool", "read", "completed", "src/a.rs", 3);
        let read2 = make_tool("r2", "tool", "read", "completed", "src/b.rs", 4);
        let cmd1 = make_tool("c1", "command", "bash", "completed", "cargo check", 5);
        let cmd2 = make_tool("c2", "command", "bash", "completed", "cargo test", 6);
        let edit = make_tool("e1", "file-change", "edit", "completed", "src/a.rs", 7);
        let assistant = Arc::new(Part {
            id: "a1".into(),
            kind: "assistant".into(),
            text: "## Done\n\n| File | Status |\n| --- | --- |\n| `src/a.rs` | OK |".into(),
            turn_id: Some("turn-1".into()),
            sequence: 8,
            ..Part::default()
        });

        let parts = vec![user, usage, read1, read2, cmd1, cmd2, edit, assistant];
        let rows: Vec<Arc<TimelineRow>> = parts
            .iter()
            .map(|p| {
                Arc::new(TimelineRow {
                    id: format!("row:{}", p.id),
                    part_id: p.id.clone(),
                    turn_id: p.turn_id.clone(),
                    kind: p.kind.clone(),
                    sequence: p.sequence,
                    updated_sequence: Some(p.sequence),
                    estimated_height: 32.0,
                })
            })
            .collect();
        let part_ids: Vec<String> = parts.iter().map(|p| p.id.clone()).collect();
        let mut projection = AgentProjection::default();
        projection.turns = vec![Arc::new(Turn {
            id: "turn-1".into(),
            status: "completed".into(),
            part_ids,
            ..Turn::default()
        })];
        projection.parts = parts;
        projection.rows = rows;

        let mut cache = TurnCache::default();
        let (result, initial) = cache.project(&projection, true);
        assert_eq!(initial.len(), result.len());
        let (same, diff) = cache.project(&projection, false);
        assert!(diff.is_empty());
        assert!(Arc::ptr_eq(&same[0], &result[0]));
        assert_eq!(cache.project(&projection, true).1.len(), initial.len());
        assert_eq!(result.len(), 1);
        let t = &result[0];
        assert_eq!(t.prompt, "Inspect files and run tests");
        // 2 reads folded -> 1 Explored group; 2 cmds folded -> 1 Commands group; 1 edit standalone; usage filtered out.
        assert_eq!(t.steps.len(), 3, "got steps: {:?}", t.steps);
        assert_eq!(t.steps[0].kind, StepLane::Explore);
        assert_eq!(t.steps[0].items.len(), 2);
        assert_eq!(t.steps[1].kind, StepLane::Run);
        assert_eq!(t.steps[1].items.len(), 2);
        assert_eq!(t.steps[2].kind, StepLane::Edit);
        assert!(t.steps[2].items.is_empty());

        assert!(matches!(t.answer_blocks[0], MdBlockInfo::Heading { level: 2, .. }));
        assert!(t.answer_blocks.iter().any(|b| matches!(b, MdBlockInfo::Table { .. })));
    }

    fn turn_asking(prompt: &str) -> TurnInfo {
        TurnInfo {
            id: format!("t-{prompt}"),
            prompt: prompt.into(),
            sender: None,
            steps: Vec::new(),
            answer: String::new(),
            answer_blocks: Vec::new(),
            running: true,
            status: "running".into(),
            started_at_ms: None,
            duration_ms: None,
        }
    }

    /// A failed turn tells the phone why, in the same words desktop uses;
    /// a turn that ended well says nothing.
    #[test]
    fn a_failed_turn_tells_the_phone_why() {
        po_platform::localization::set_current("en");
        let mut state = UnifiedSessionState {
            exceptional_state: Some("failed".into()),
            exceptional_code: Some("Unavailable".into()),
            exceptional_message: Some("Codex is disconnected.".into()),
            ..UnifiedSessionState::default()
        };
        assert_eq!(
            turn_ending(&state).as_deref(),
            Some("This reply couldn't finish. Codex is disconnected.")
        );
        state.exceptional_message = None;
        assert_eq!(
            turn_ending(&state).as_deref(),
            Some("This reply couldn't finish. No reason was given.")
        );
        state.exceptional_state = None;
        assert_eq!(turn_ending(&state), None);
    }

    fn sent(text: &str, after: usize) -> Option<Sent> {
        Some(Sent {
            text: text.into(),
            after,
            error: None,
        })
    }

    #[test]
    fn a_sent_message_shows_until_its_turn_arrives() {
        let earlier = vec![turn_asking("hi")];
        let mut slot = sent("hi", 1);
        // Waking the computer: only the earlier "hi" is there.
        assert_eq!(settle_sent(&mut slot, true, false, &earlier), (Some("hi".into()), None));
        // The machine has it: its own turn, asking the same.
        let arrived = vec![turn_asking("hi"), turn_asking(" hi ")];
        assert_eq!(settle_sent(&mut slot, true, false, &arrived), (None, None));
        assert!(slot.is_none());
    }

    #[test]
    fn a_message_that_could_not_go_stays_with_why() {
        let mut slot = sent("fix the build", 0);
        // The computer's Host never came: the client holds the error.
        assert_eq!(
            settle_sent(&mut slot, false, true, &[] as &[TurnInfo]),
            (Some("fix the build".into()), None)
        );
        // Refused before it went out: the message carries its own error.
        slot.as_mut().unwrap().error = Some("Not signed in.".into());
        assert_eq!(
            settle_sent(&mut slot, false, false, &[] as &[TurnInfo]),
            (Some("fix the build".into()), Some("Not signed in.".into()))
        );
        assert!(slot.is_some());
    }

    #[test]
    fn a_turn_worded_differently_still_replaces_the_message_once_sent() {
        let mut slot = sent("make it faster", 0);
        let reworded = vec![turn_asking("[Phone] make it faster")];
        // Still sending: it may not be ours yet.
        assert_eq!(settle_sent(&mut slot, true, false, &reworded).0.as_deref(), Some("make it faster"));
        // Sent, nothing failed, and the display grew: that turn is it.
        assert_eq!(settle_sent(&mut slot, false, false, &reworded), (None, None));
    }

    mod live_chat_tests {
        use super::*;
        use po_contracts::agent::contract::dto::{Approval, Turn};
        use po_contracts::agent::contract::session_port::{
            DisplayRead, DurableRun, DurableRunState, MachineCapabilities, SessionControlAction,
            SessionPortError, SessionPortErrorCode, SessionStatus, SessionSummary, SubmitTurn,
            TeamSessionMeta,
        };
        use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
        use std::sync::{Condvar, Mutex};
        use std::time::{Duration, Instant};

        type WakeCallback = Arc<dyn Fn() + Send + Sync>;

        struct FakeSessionPort {
            submitted: Mutex<Vec<SubmitTurn>>,
            controls: Mutex<Vec<(String, SessionControlAction)>>,
            fail_submit: AtomicBool,
            status: Mutex<SessionStatus>,
            projection: Mutex<AgentProjection>,
            revision: AtomicU64,
            wake: Arc<Mutex<Option<WakeCallback>>>,
            wake_unsubscribed: Arc<AtomicBool>,
            wake_invocations: AtomicUsize,
            session_closed: AtomicBool,
        }

        impl FakeSessionPort {
            fn new() -> Arc<Self> {
                let status = SessionStatus {
                    session_id: Some("sess-1".into()),
                    title_hint: Some("Bridge chat".into()),
                    team: TeamSessionMeta {
                        owner_user_id: Some("teammate-user".into()),
                        ..TeamSessionMeta::default()
                    },
                    ..SessionStatus::default()
                };
                Arc::new(Self {
                    submitted: Mutex::new(Vec::new()),
                    controls: Mutex::new(Vec::new()),
                    fail_submit: AtomicBool::new(false),
                    status: Mutex::new(status),
                    projection: Mutex::new(AgentProjection::default()),
                    revision: AtomicU64::new(1),
                    wake: Arc::new(Mutex::new(None)),
                    wake_unsubscribed: Arc::new(AtomicBool::new(false)),
                    wake_invocations: AtomicUsize::new(0),
                    session_closed: AtomicBool::new(false),
                })
            }

            fn notify(&self) {
                self.revision.fetch_add(1, Ordering::SeqCst);
                if let Some(cb) = self.wake.lock().unwrap().clone() {
                    self.wake_invocations.fetch_add(1, Ordering::SeqCst);
                    cb();
                }
            }
        }

        impl AgentSessionPort for FakeSessionPort {
            fn capabilities(&self) -> MachineCapabilities {
                MachineCapabilities {
                    supports_approvals: true,
                    ..MachineCapabilities::default()
                }
            }

            fn list_sessions(&self, _limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
                Ok(Vec::new())
            }

            fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
                if self.fail_submit.load(Ordering::SeqCst) {
                    return Err(SessionPortError::new(
                        SessionPortErrorCode::Internal,
                        "submit rejected",
                        false,
                    ));
                }
                self.submitted.lock().unwrap().push(turn.clone());
                Ok(DurableRun {
                    id: "run-1".into(),
                    session_id: turn.session_id.unwrap_or_else(|| "sess-created".into()),
                    request_id: turn.request_id,
                    state: DurableRunState::Running,
                    ..DurableRun::default()
                })
            }

            fn control(
                &self,
                run_id: &str,
                action: SessionControlAction,
            ) -> Result<DurableRun, SessionPortError> {
                self.controls
                    .lock()
                    .unwrap()
                    .push((run_id.to_owned(), action));
                Ok(DurableRun {
                    id: run_id.to_owned(),
                    session_id: "sess-1".into(),
                    state: DurableRunState::Running,
                    ..DurableRun::default()
                })
            }

            fn status(&self, _session_id: Option<&str>) -> SessionStatus {
                self.status.lock().unwrap().clone()
            }

            fn read_display(
                &self,
                _session_id: Option<&str>,
                after_revision: u64,
            ) -> Result<DisplayRead, SessionPortError> {
                let rev = self.revision.load(Ordering::SeqCst);
                if after_revision >= rev {
                    return Ok(DisplayRead::Unchanged);
                }
                Ok(DisplayRead::Reset {
                    revision: rev,
                    display: Box::new(self.projection.lock().unwrap().clone()),
                })
            }

            fn subscribe_wake(
                &self,
                wake: Arc<dyn Fn() + Send + Sync>,
            ) -> Option<Box<dyn FnOnce() + Send>> {
                *self.wake.lock().unwrap() = Some(wake);
                let wake_slot = self.wake.clone();
                let unsubscribed = self.wake_unsubscribed.clone();
                Some(Box::new(move || {
                    *wake_slot.lock().unwrap() = None;
                    unsubscribed.store(true, Ordering::SeqCst);
                }))
            }

            fn close_session(&self) {
                self.session_closed.store(true, Ordering::SeqCst);
            }
        }

        struct CountingChatEvents {
            count: AtomicUsize,
            lock: Mutex<()>,
            cond: Condvar,
        }

        impl CountingChatEvents {
            fn new() -> Arc<Self> {
                Arc::new(Self {
                    count: AtomicUsize::new(0),
                    lock: Mutex::new(()),
                    cond: Condvar::new(),
                })
            }

            fn wait_until(&self, timeout: Duration, mut pred: impl FnMut() -> bool) -> bool {
                let deadline = Instant::now() + timeout;
                let mut guard = self.lock.lock().unwrap();
                while !pred() {
                    let rem = deadline.saturating_duration_since(Instant::now());
                    if rem.is_zero() {
                        return false;
                    }
                    let (next, _) = self
                        .cond
                        .wait_timeout(guard, rem.min(Duration::from_millis(25)))
                        .unwrap();
                    guard = next;
                }
                true
            }
        }

        impl ChatEvents for CountingChatEvents {
            fn changed(&self) {
                self.count.fetch_add(1, Ordering::SeqCst);
                self.cond.notify_all();
            }
        }

        fn make_live_chat(
            port: Arc<FakeSessionPort>,
            events: Arc<CountingChatEvents>,
        ) -> (LiveChat, std::thread::JoinHandle<()>) {
            let (wake, changes) = Wake::channel();
            let controller = UnifiedSessionController::new(
                port,
                Some("sess-1".into()),
                Some("current-user".into()),
                wake,
            );
            let closed = Arc::new(AtomicBool::new(false));
            let stop = closed.clone();
            let forward = std::thread::spawn(move || {
                while changes.recv_blocking().is_ok() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    events.changed();
                }
            });
            let chat = LiveChat {
                target: None,
                cache: Mutex::default(),
                controller,
                closed,
                sent: Mutex::new(None),
                reach: Arc::new(Mutex::new(None)),
            };
            (chat, forward)
        }

        #[test]
        fn live_chat_exports_info_send_stop_approve_dismiss_error_and_leave() {
            let port = FakeSessionPort::new();
            {
                let mut proj = port.projection.lock().unwrap();
                proj.turns = vec![Arc::new(Turn {
                    id: "turn-live".into(),
                    status: "running".into(),
                    ..Turn::default()
                })];
                proj.approvals = vec![Arc::new(Approval {
                    request_id: "req-1".into(),
                    turn_id: "turn-live".into(),
                    kind: "command".into(),
                    title: "  Run deploy  ".into(),
                    command: Some("cargo test".into()),
                    cwd: Some("/workspace".into()),
                    reason: Some("Verify".into()),
                    available_decisions: vec!["accept".into(), "acceptForSession".into(), "decline".into()],
                    reply_status: Some("queued".into()),
                    ..Approval::default()
                })];
            }
            {
                let mut status = port.status.lock().unwrap();
                status.running = true;
                status.pending_prompt = Some("Check status".into());
            }

            let events = CountingChatEvents::new();
            let (chat, forward) = make_live_chat(port.clone(), events.clone());

            assert!(events.wait_until(Duration::from_secs(5), || {
                let info = chat.info();
                info.approval.is_some() && info.running
            }));

            let info = chat.info();
            assert_eq!(info.session_id.as_deref(), Some("sess-1"));
            assert_eq!(info.title.as_deref(), Some("Bridge chat"));
            assert_eq!(info.pending_prompt.as_deref(), Some("Check status"));
            assert!(info.running);
            assert!(info.teammate, "owner != current_user should mark teammate");
            let approval = info.approval.expect("projected approval");
            assert_eq!(approval.request_id, "req-1");
            assert_eq!(approval.title, "Run deploy");
            assert_eq!(approval.command.as_deref(), Some("cargo test"));
            assert!(approval.can_allow_always);
            assert!(approval.resolving);

            let initial = chat.read_update(0);
            assert!(initial.reset);
            assert_eq!(initial.order, ["turn-live"]);
            let patch = chat.read_update(initial.revision);
            assert!(!patch.reset && patch.info.turns.is_empty());
            let lost = chat.read_update(initial.revision);
            assert!(lost.reset);
            assert_eq!(lost.info.turns[0].id, "turn-live");
            chat.approve("req-1".into(), ApprovalDecision::Once);
            assert!(port.controls.lock().unwrap().is_empty(), "queued decisions cannot be replayed");

            // send() dispatches text to the session port.
            chat.send("Hello from mobile".into()).unwrap();
            assert!(events.wait_until(Duration::from_secs(5), || {
                !port.submitted.lock().unwrap().is_empty()
            }));
            assert_eq!(port.submitted.lock().unwrap()[0].prompt_text(), "Hello from mobile");

            // stop() sends Stop control action while running.
            chat.stop();
            assert!(events.wait_until(Duration::from_secs(5), || {
                port.controls
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|(_, a)| matches!(a, SessionControlAction::Stop))
            }));

            // The controller only accepts a currently visible, unresolved request.
            // Publish each one and let the previous control finish before replying.
            for (request_id, decision) in [
                ("req-1", ApprovalDecision::Once),
                ("req-2", ApprovalDecision::Always),
                ("req-3", ApprovalDecision::Deny),
            ] {
                {
                    let mut projection = port.projection.lock().unwrap();
                    let approval = Arc::make_mut(&mut projection.approvals[0]);
                    approval.request_id = request_id.into();
                    approval.reply_status = None;
                }
                port.notify();
                assert!(events.wait_until(Duration::from_secs(5), || {
                    let info = chat.info();
                    !info.stopping && info.approval.is_some_and(|a| {
                        a.request_id == request_id && !a.resolving
                    })
                }));
                chat.approve("stale-request".into(), decision);
                chat.approve(request_id.into(), decision);
                assert!(events.wait_until(Duration::from_secs(5), || {
                    port.controls.lock().unwrap().iter().any(|(_, action)| {
                        matches!(action, SessionControlAction::ResolveApproval { call_id, .. }
                            if call_id == request_id)
                    })
                }));
            }
            let decisions: Vec<(String, bool, Option<String>)> = port
                .controls
                .lock()
                .unwrap()
                .iter()
                .filter_map(|(_, a)| match a {
                    SessionControlAction::ResolveApproval {
                        call_id,
                        allow,
                        decision,
                        ..
                    } => Some((call_id.clone(), *allow, decision.clone())),
                    _ => None,
                })
                .collect();
            assert_eq!(decisions.len(), 3);
            assert!(decisions.contains(&("req-1".into(), true, Some("accept".into()))));
            assert!(decisions.contains(&("req-2".into(), true, Some("acceptForSession".into()))));
            assert!(decisions.contains(&("req-3".into(), false, Some("decline".into()))));

            // Failed submit sets info().error and dismiss_error() clears it.
            port.fail_submit.store(true, Ordering::SeqCst);
            chat.send("Will fail".into()).unwrap();
            assert!(events.wait_until(Duration::from_secs(5), || {
                chat.info().error.as_deref() == Some("submit rejected")
            }));
            chat.dismiss_error();
            assert_eq!(chat.info().error, None);

            // leave() marks closed, unsubscribes wake, closes the port session, and stops forwarding events.
            assert!(port.wake.lock().unwrap().is_some());
            chat.leave();
            assert!(chat.closed.load(Ordering::SeqCst));
            assert!(port.wake_unsubscribed.load(Ordering::SeqCst));
            assert!(port.session_closed.load(Ordering::SeqCst));
            let invocations_after_leave = port.wake_invocations.load(Ordering::SeqCst);
            port.notify();
            assert_eq!(port.wake_invocations.load(Ordering::SeqCst), invocations_after_leave);
            drop(chat);
            forward.join().expect("event forwarding thread exits after leave");
        }
    }
}
