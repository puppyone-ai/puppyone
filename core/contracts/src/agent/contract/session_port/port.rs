//! The unified Channel 1 [`AgentSessionPort`] trait plus pure cursor-event
//! application and `DurableRun -> AgentProjection` projection helpers.
use super::capabilities::MachineCapabilities;
use super::controls::{SessionBindingMode, SessionControlSpec, SlashCommandSpec};
use super::display_feed::DisplayRead;
use super::interaction::SessionDiagnostic;
use super::session_state::AgentControllerState;
use super::types::{
    ArtifactKind, ArtifactSource, DurableRun, DurableRunState, DurableToolCall, RunArtifact,
    RunEvent, RunEventKind, SessionCommand, SessionCommandOutcome, SessionControlAction,
    SessionPortError, SessionSummary, SessionVisibility, SubmitTurn,
};
use super::wake::{ComputeWakeState, TeamSessionMeta};
use crate::agent::contract::display_types::AgentDisplay;
use crate::agent::contract::dto::{AgentProjection, PromptMention};
use serde_json::{Value, json};
use std::sync::Arc;

/// Local observation, not a wire event. Only compare `display_revision` with
/// the revision of the same session feed, never with a run's event sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedRun {
    pub id: String,
    pub state: DurableRunState,
    pub display_revision: u64,
}

/// The session as its machine reports it, beside its display: which session
/// and runtime it is, whether a turn is going out, running, stopping or
/// waiting for the person, the machine's own controls and commands, team
/// ownership, the compute's wake state and what went wrong.
///
/// The conversation itself is not here: it comes only through the display
/// feed ([`AgentSessionPort::read_display`]).
#[derive(Clone, Debug, Default)]
pub struct SessionStatus {
    pub session_id: Option<String>,
    pub observed_run: Option<ObservedRun>,
    pub record_title: Option<String>,
    pub runtime_id: Option<String>,
    pub runtime_label: Option<String>,
    pub runtime_icon_key: Option<String>,
    pub binding_mode: SessionBindingMode,
    /// The session has no turn yet.
    pub runs_empty: bool,
    pub loading: bool,
    pub submitting: bool,
    pub running: bool,
    pub stopping: bool,
    pub resolving: bool,
    pub taking_over: bool,
    pub reconnecting: bool,
    pub wake_state: ComputeWakeState,
    pub can_release: bool,
    pub pending_request_id: Option<String>,
    pub pending_prompt: Option<String>,
    /// A draft the machine wrote itself (a seeded prompt, a draft restored
    /// after a failed send); the client adopts each revision once.
    pub draft_override: Option<DraftOverride>,
    pub team: TeamSessionMeta,
    pub diagnostic: Option<SessionDiagnostic>,
    pub exceptional_state: Option<String>,
    pub exceptional_code: Option<String>,
    /// Why the last run ended that way, in words ([`DurableRun::error_message`]).
    pub exceptional_message: Option<String>,
    pub controls: Vec<SessionControlSpec>,
    pub commands: Vec<SlashCommandSpec>,
    pub waiting_approval: bool,
    pub waiting_question: bool,
    /// The Agent state of a machine that reports it
    /// ([`MachineCapabilities::reports_session_state`]): its runtimes and
    /// their readiness, the session's controls and preparation, staged
    /// references, display recovery and stop requests. Its draft and
    /// display are not read: the draft is the client's and the display the
    /// feed's. A machine that does not report it is described by the fields
    /// above alone.
    pub agent: Option<Box<AgentControllerState>>,
    /// Preview URLs of the draft's staged references, by reference id.
    pub reference_previews: Vec<(String, String)>,
}

/// Receives a [`SessionCommand`]'s outcome.
pub type CommandReply = Box<dyn FnOnce(Result<SessionCommandOutcome, SessionPortError>) + Send>;

/// A draft written by the machine rather than the person (see
/// [`SessionStatus::draft_override`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DraftOverride {
    /// Grows with every draft the machine writes.
    pub revision: u64,
    pub text: String,
    pub mentions: Vec<PromptMention>,
}

/// Unified Channel 1 session port implemented identically across:
/// - **Local** (`This Computer` in-process adapter),
/// - **Remote Host** (`Other Computer` / self-hosted VPS over `russh` `puppyone-agent-session`),
/// - **Cloud** (PuppyOne Cloud over `HTTP/SSE`).
pub trait AgentSessionPort: Send + Sync {
    /// Advertises this machine's provider, attachment, and collaboration profile.
    fn capabilities(&self) -> MachineCapabilities;

    /// Read a private session selection or remove exactly the displayed one.
    fn chat_computer(
        &self,
        _session_id: String,
        _remove: Option<super::ChatComputer>,
    ) -> Result<Option<super::ChatComputer>, SessionPortError> {
        Err(SessionPortError::unsupported(
            "Chat computers require local Host support.",
        ))
    }

    /// Private local Host only. A missing update is a read.
    fn chat_computers(
        &self,
        _session_id: String,
        _update: Option<super::ChatComputerUpdate>,
    ) -> Result<Vec<super::ChatComputer>, SessionPortError> {
        Err(SessionPortError::unsupported(
            "Chat computers require local Host support.",
        ))
    }

    /// Lists recent sessions on this machine.
    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError>;

    /// Sends a turn; its run is the receipt (which session it went to, how
    /// far it got). Idempotent by `turn.request_id`: the same request again
    /// answers with the same run. The turn itself shows in the display.
    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError>;

    /// Applies a control action (`Stop`, `ResolveApproval`, `Steer`, etc.) to `run_id`.
    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError>;

    /// The session's status. `session_id` names the session for a machine
    /// that serves several through one port; a port bound to one chat
    /// answers for its own. Answers at once from what the port holds.
    fn status(&self, session_id: Option<&str>) -> SessionStatus;

    /// The session's display after `after_revision` (see [`DisplayRead`]),
    /// the one way the conversation reaches the chat. A port that wakes its
    /// subscribers ([`Self::subscribe_wake`]) answers at once; any other may
    /// wait a while for changes and is read on a worker thread.
    fn read_display(
        &self,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError>;

    /// Calls `wake` whenever the session's status or display changes, for a
    /// port that knows when they do; returns the unsubscribe. `None`: the
    /// client follows the display by reading it.
    fn subscribe_wake(
        &self,
        _wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Option<Box<dyn FnOnce() + Send>> {
        None
    }

    /// Whether the backend's compute sandbox is already live (Cloud Dual-Plane
    /// returns `false` while sleeping so typing/submit emits `ComputeIntent`).
    fn has_live_compute(&self) -> bool {
        true
    }

    /// Optional Cloud project / machine ID for workspace drag-and-drop validation.
    fn project_id(&self) -> Option<String> {
        None
    }

    /// Optional draft synchronization hook for drivers that persist or inspect
    /// the live composer draft (`mentions` are its reference spans).
    fn sync_draft(&self, _draft: &str, _mentions: &[PromptMention]) {}

    /// Runs a session-level command (see [`SessionCommand`]). Blocks until the
    /// machine has carried it out.
    fn command(&self, _command: SessionCommand) -> Result<SessionCommandOutcome, SessionPortError> {
        Err(SessionPortError::unsupported(
            "This machine does not take session commands.",
        ))
    }

    /// Runs `command` and hands its outcome to `reply`. A port whose calls
    /// return at once ([`Self::calls_return_at_once`]) answers later without
    /// blocking the caller; the default answers before it returns.
    fn send_command(&self, command: SessionCommand, reply: CommandReply) {
        reply(self.command(command));
    }

    /// Every call only queues work and returns at once, so a client may call
    /// the port on its own thread. Ports that wait on a network or another
    /// process answer `false` and are called on worker threads.
    fn calls_return_at_once(&self) -> bool {
        false
    }

    /// The folder on this machine the session works in, when the client can
    /// read it directly (images and files the Agent writes there).
    fn workspace_root(&self) -> Option<String> {
        None
    }

    /// Optional explicit retry hook (e.g., re-submitting a pending Cloud receipt
    /// or re-running failed local readiness discovery).
    fn retry(&self) -> Result<(), SessionPortError> {
        Err(SessionPortError::unsupported(
            "Backend does not support explicit retry.",
        ))
    }

    /// Optional cleanup hook invoked when the enclosing tab closes.
    fn close_session(&self) {}
}

/// Applies one cursor-ordered [`RunEvent`] onto a [`DurableRun`] snapshot.
///
/// Returns `true` when the run mutated and `false` for duplicate/stale events
/// (`event.seq <= run.sequence` on incremental events). `Reset` and `Terminal`
/// always reconcile authoritatively when `event.seq >= run.sequence`.
pub fn apply_run_event(run: &mut DurableRun, event: &RunEvent) -> bool {
    if event.run_id != run.id
        || matches!(&event.kind, RunEventKind::Terminal { run } if !run.state.is_terminal())
    {
        return false;
    }
    match &event.kind {
        RunEventKind::Reset { run: snapshot } | RunEventKind::Terminal { run: snapshot } => {
            if snapshot.id != run.id
                || snapshot.session_id != run.session_id
                || !takes_record(run, snapshot, event.seq)
            {
                return false;
            }
            *run = (**snapshot).clone();
            if run.sequence < event.seq {
                run.sequence = event.seq;
            }
            true
        }
        other => {
            if run.state.is_terminal() || event.seq <= run.sequence {
                return false;
            }
            run.sequence = event.seq;
            match other {
                RunEventKind::TextDelta { delta } => {
                    run.append_reply(delta);
                }
                RunEventKind::ToolStarted { tool }
                | RunEventKind::ToolUpdated { tool }
                | RunEventKind::ToolCompleted { tool } => {
                    upsert_tool(&mut run.tools, tool.clone());
                }
                RunEventKind::QuestionsUpdated { questions } => {
                    run.questions = questions.clone();
                }
                RunEventKind::ArtifactPublished { artifact } => {
                    upsert_artifact(&mut run.artifacts, artifact.clone());
                }
                RunEventKind::StateChanged {
                    state,
                    error_code,
                    error_message,
                } => {
                    run.state = *state;
                    run.error_code = error_code.clone();
                    run.error_message = error_message.clone();
                }
                RunEventKind::Reset { .. } | RunEventKind::Terminal { .. } => unreachable!(),
            }
            true
        }
    }
}

/// One piece of a run as the chat shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Piece {
    /// What the Agent said, `assistant_text[start..end]`.
    Text { start: usize, end: usize },
    /// `tools[index]`.
    Tool(usize),
    Activity(usize),
}

/// A run's text and steps in the order they were written, with the reply
/// (`assistant_text[tail..]`) after them.
struct TextLayout {
    pieces: Vec<Piece>,
    tail: usize,
}

/// The old Host flattened every activity into a tool, even its own
/// recoverable display notice. Do this before splitting the reply: a
/// non-step must not break a paragraph or change its stable message id.
fn transcript_step(tool: &DurableToolCall) -> bool {
    // An old ACP host encoded empty reasoning as an unnamed call. Require
    // the boundary signature so unnamed real calls remain inspectable.
    if tool.origin.is_none()
        && tool.name.trim().is_empty()
        && !tool.is_error
        && tool.state != "waiting"
        && tool.output_text.is_empty()
        && tool.media.is_empty()
        && tool.input.get("boundary") == Some(&Value::Bool(true))
        && tool.input.get("delta").and_then(Value::as_str) == Some("")
        && !["tool", "command", "input", "path"]
            .iter()
            .any(|k| tool.input.get(*k).is_some())
    {
        return false;
    }
    if tool.origin.as_ref().is_some_and(|o| o.kind == "permission") {
        return false;
    }
    if tool.state == "waiting" && tool.origin.as_ref().is_some_and(|o| o.approval.is_some())
        && tool.output_text.is_empty() && tool.media.is_empty() && !tool.is_error
    {
        // The actionable approval dock already owns this pending operation.
        return false;
    }
    if tool.call_id.starts_with("provider-notice:")
        && tool.is_error
        && tool.name == "An Agent content item could not be displayed."
        && tool.input.get("recoverable").and_then(Value::as_bool) == Some(true)
        && tool.input.get("message").and_then(Value::as_str) == Some(tool.name.as_str())
    {
        return false;
    }
    // Automatic submission and shutdown hooks are covered by the turn's
    // progress. Keep actual tool results, blocked hooks and failures.
    !(tool.call_id.starts_with("hook:")
        && !tool.is_error
        && matches!(tool.state.as_str(), "executing" | "completed" | "rejected")
        && tool.input.get("kind").and_then(Value::as_str) == Some("hook")
        && matches!(
            tool.input
                .pointer("/metadata/hookEvent")
                .and_then(Value::as_str),
            Some("userPromptSubmit" | "stop" | "interrupt")
        ))
}

/// Cuts a run's text where its steps began ([`DurableToolCall::text_offset`]).
/// A record without offsets (an older machine, the Cloud) keeps its old
/// shape: every step, then the whole text. A step without an offset in a
/// record that has them stands at the end of the text so far.
fn text_layout(run: &DurableRun) -> TextLayout {
    let text = run.assistant_text.as_str();
    let visible = run
        .tools
        .iter()
        .enumerate()
        .filter(|(_, t)| transcript_step(t));
    if run.activities.is_empty() && !visible.clone().any(|(_, tool)| tool.text_offset.is_some()) {
        return TextLayout {
            pieces: visible.map(|(index, _)| Piece::Tool(index)).collect(),
            tail: 0,
        };
    }
    let at = |offset: Option<u64>| {
        let mut at = offset.map_or(text.len(), |offset| {
            usize::try_from(offset)
                .unwrap_or(usize::MAX)
                .min(text.len())
        });
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let mut steps: Vec<_> = visible
        .map(|(index, tool)| {
            (
                at(tool.text_offset),
                tool.origin.as_ref().map_or(i64::MAX, |o| o.sequence),
                Piece::Tool(index),
            )
        })
        .collect();
    for (index, record) in run.activities.iter().enumerate() {
        let a = &record.activity;
        if !crate::agent::contract::activity_semantics::is_transcript_activity(a)
            || crate::agent::contract::activity_semantics::is_tool_activity(a)
            || matches!(a.kind.as_str(), "usage" | "permission" | "question")
        {
            continue;
        }
        // A boundary only signals thinking. Once superseded it must not
        // fragment a reply, replay a spinner, or create a history row.
        if a.kind == "reasoning"
            && a.detail
                .text("delta")
                .unwrap_or(&a.output)
                .trim()
                .is_empty()
            && (run.state.is_terminal() || record.text_offset < text.len() as u64)
        {
            continue;
        }
        steps.push((
            at(Some(record.text_offset)),
            a.sequence,
            Piece::Activity(index),
        ));
    }
    steps.sort_by_key(|&(offset, sequence, _)| (offset, sequence));
    let mut pieces = Vec::with_capacity(steps.len() * 2);
    let mut cursor = 0;
    for (offset, _, piece) in steps {
        if offset > cursor {
            pieces.push(Piece::Text {
                start: cursor,
                end: offset,
            });
            cursor = offset;
        }
        pieces.push(piece);
    }
    TextLayout {
        pieces,
        tail: cursor,
    }
}

/// The id of the part of a run's text that starts at `start`: the first
/// keeps the run's one reply id, so a run read before it had steps keeps
/// its message.
fn assistant_part_id(run_id: &str, start: usize) -> String {
    if start == 0 {
        format!("{run_id}:assistant")
    } else {
        format!("{run_id}:assistant@{start}")
    }
}

fn upsert_tool(tools: &mut Vec<DurableToolCall>, next: DurableToolCall) {
    if let Some(existing) = tools.iter_mut().find(|t| t.call_id == next.call_id) {
        *existing = next;
    } else {
        tools.push(next);
    }
}

fn upsert_artifact(artifacts: &mut Vec<RunArtifact>, next: RunArtifact) {
    if let Some(existing) = artifacts.iter_mut().find(|a| a.id == next.id) {
        *existing = next;
    } else {
        artifacts.push(next);
    }
}

fn artifact_kind_str(kind: ArtifactKind) -> &'static str {
    kind.as_str()
}

fn terminal_state(state: DurableRunState) -> Option<&'static str> {
    match state {
        DurableRunState::Succeeded => Some("completed"),
        DurableRunState::Stopped => Some("interrupted"),
        DurableRunState::Failed | DurableRunState::Conflict => Some("failed"),
        _ => None,
    }
}

/// Whether `known` takes a whole record of itself at `sequence`.
/// A finished run never runs again (a late reset or old history cannot
/// revive it), but a newer record of it that is still finished is its own:
/// a takeover hands it to another sender, for one.
pub(super) fn takes_record(known: &DurableRun, next: &DurableRun, sequence: u64) -> bool {
    if known.session_id != next.session_id
        || known.id != next.id
        || (!known.request_id.is_empty()
            && !next.request_id.is_empty()
            && known.request_id != next.request_id)
    {
        return false;
    }
    if known.state.is_terminal() {
        // A later metadata update (such as a handoff) can enrich a result,
        // but cannot rewrite it. An unknown outcome is not a confirmed result.
        return sequence > known.sequence
            && (known.state == next.state
                || known.state == DurableRunState::OutcomeUnknown && next.state.is_terminal());
    }
    if sequence != known.sequence || next.state.is_terminal() {
        return sequence >= known.sequence;
    }
    // Older machines can acknowledge a control without advancing the cursor.
    // A concurrent read at that cursor must not undo a decision or a Stop.
    if known.stop_requested && !next.stop_requested {
        return false;
    }
    !next.tools.iter().any(|tool| {
        tool.state == "waiting"
            && known.tools.iter().any(|old| {
                old.call_id == tool.call_id
                    && matches!(
                        old.state.as_str(),
                        "approved" | "rejected" | "completed" | "failed"
                    )
            })
    })
}

/// A queued request can be displayed immediately without taking control
/// (Stop, questions, approvals) away from the executing turn.
pub(super) fn current_run(runs: &[DurableRun]) -> Option<&DurableRun> {
    runs.iter()
        .rev()
        .find(|r| r.state.is_active() && r.state != DurableRunState::Queued)
        .or_else(|| runs.iter().find(|r| r.state == DurableRunState::Queued))
        .or_else(|| runs.last())
}

fn run_phase(run: Option<&DurableRun>) -> &'static str {
    match run {
        Some(run)
            if run.has_pending_approval()
                || (run.accepts_answers() && !run.questions.is_empty()) =>
        {
            "waiting"
        }
        Some(run) if run.state == DurableRunState::Queued => "waiting",
        Some(run) if run.state.is_active() => "running",
        _ => "ready",
    }
}

fn presentation_state(run: Option<&DurableRun>) -> &'static str {
    let Some(run) = run else {
        return "idle";
    };
    if run.state == DurableRunState::OutcomeUnknown {
        return "outcome-unknown";
    }
    if run.state == DurableRunState::Queued {
        return "idle";
    }
    if run.state.is_active() {
        return "running";
    }
    terminal_state(run.state).unwrap_or("idle")
}

fn tool_kind(tool: &DurableToolCall) -> &'static str {
    match tool.origin.as_ref().map(|o| o.kind.as_str()) {
        Some("command") => return "command",
        Some("file-change") => return "file-change",
        Some("tool") => return "tool",
        _ => {}
    }
    match tool.name.as_str() {
        "bash" => "command",
        "write" | "edit" => "file-change",
        _ => "tool",
    }
}

fn map_tool_status(tool: &DurableToolCall, run: DurableRunState) -> &'static str {
    if tool.is_error {
        return "failed";
    }
    match tool.state.as_str() {
        // The last event need not include a final tool patch. Keep the
        // evidence, but don't spin forever or invent a successful result.
        "waiting" | "approved" | "executing" | "running" | "pending" | "blocked"
            if run.is_terminal() =>
        {
            if run == DurableRunState::Stopped {
                "interrupted"
            } else {
                "unknown"
            }
        }
        "waiting" | "approved" | "executing" | "running" => "running",
        "pending" => "pending",
        "blocked" => "blocked",
        "interrupted" => "interrupted",
        "rejected" | "cancelled" | "canceled" => "cancelled",
        "failed" | "error" => "failed",
        "completed" | "succeeded" | "done" => "completed",
        _ => "unknown",
    }
}

/// Projects a slice of unified [`DurableRun`]s into the transcript-ready
/// [`AgentProjection`] consumed by `TranscriptView` and `ChatSessionShell`.
pub fn project_durable_runs(runs: &[DurableRun], current_user_id: Option<&str>) -> AgentProjection {
    let current = current_run(runs);
    let active =
        current.is_some_and(|run| run.state.is_active() && run.state != DurableRunState::Queued);
    let is_shared_session = runs.iter().any(|r| {
        r.visibility == SessionVisibility::Project
            || r.sender_id
                .as_deref()
                .is_some_and(|uid| current_user_id.is_some_and(|me| !me.is_empty() && uid != me))
    });

    let mut messages = Vec::new();
    let mut activities = Vec::new();
    let mut approvals = Vec::new();
    let mut turns = Vec::new();

    for (index, run) in runs.iter().enumerate() {
        let base_seq = (index as u64 + 1) * 1_000;
        let updated_seq = base_seq + run.sequence.max(1);
        let mut part_ids = Vec::new();

        // 1. User message.
        let user_id = format!("{}:user", run.id);
        let sender_is_self = run
            .sender_id
            .as_deref()
            .zip(current_user_id)
            .map(|(uid, me)| uid == me);
        let mut user_msg = json!({
            "id": user_id,
            "turnId": run.id,
            "itemId": null,
            "role": "user",
            // A push can arrive before submit returns. Preserve the caller's
            // opaque request id so the preview and this row have one identity.
            // Older history can omit the id; never match turns by their text.
            "submissionId": (!run.request_id.trim().is_empty()).then_some(&run.request_id),
            "text": run.prompt,
            "streaming": false,
            "deliveryStatus": if run.state == DurableRunState::Queued { "queued" } else { "accepted" },
            "sequence": base_seq,
            "updatedSequence": base_seq,
        });
        if is_shared_session {
            if let Some(uid) = run.sender_id.as_deref() {
                user_msg["senderId"] = json!(uid);
            }
            if let Some(name) = run.sender_name.as_deref() {
                user_msg["senderName"] = json!(name);
            }
            if let Some(is_self) = sender_is_self {
                user_msg["senderIsSelf"] = json!(is_self);
            }
        }
        part_ids.push(user_id);
        messages.push(user_msg);

        // 2. The run's text and its steps (preserving inline `ActivityMedia`)
        // in the order they were written: what the Agent said before a step
        // shows above it (see [`text_layout`]).
        let text = run.assistant_text.as_str();
        let layout = text_layout(run);
        let mut next_at = base_seq + 10;
        for piece in &layout.pieces {
            let tool = match *piece {
                Piece::Text { start, end } => {
                    let said = text[start..end].trim_matches('\n');
                    if said.is_empty() {
                        continue;
                    }
                    let said_id = assistant_part_id(&run.id, start);
                    part_ids.push(said_id.clone());
                    messages.push(json!({
                        "id": said_id,
                        "turnId": run.id,
                        "itemId": null,
                        "role": "assistant",
                        "text": said,
                        "streaming": false,
                        "terminalState": null,
                        "sequence": next_at,
                        "updatedSequence": updated_seq,
                    }));
                    next_at += 1;
                    continue;
                }
                Piece::Activity(index) => {
                    let mut a = run.activities[index].activity.clone();
                    a.id = format!("{}:activity:{}", run.id, a.id);
                    a.turn_id = Some(run.id.clone());
                    a.sequence = next_at as i64;
                    a.updated_sequence = Some(a.sequence);
                    if run.state.is_terminal()
                        && matches!(a.status.as_str(), "running" | "pending" | "in-progress")
                    {
                        a.status = if run.state == DurableRunState::Stopped {
                            "interrupted"
                        } else {
                            "unknown"
                        }
                        .into();
                    }
                    part_ids.push(a.id.clone());
                    activities.push(json!(a));
                    next_at += 1;
                    continue;
                }
                Piece::Tool(index) => &run.tools[index],
            };
            let at = next_at;
            next_at += 1;
            let part_id = format!("{}:tool:{}", run.id, tool.call_id);
            let mut detail = match &tool.input {
                Value::Object(map) => map.clone(),
                _ => serde_json::Map::new(),
            };
            detail.insert("toolName".into(), json!(tool.name));
            detail.insert("callId".into(), json!(tool.call_id));
            let mut act = json!({
                "id": part_id,
                "turnId": run.id,
                "itemId": tool.call_id,
                "kind": tool_kind(tool),
                "label": tool.name,
                "labelCode": tool.origin.as_ref().and_then(|o| o.label_code.as_deref()),
                "createdAtMs": tool.origin.as_ref().and_then(|o| o.created_at_ms),
                "status": map_tool_status(tool, run.state),
                "detail": Value::Object(detail),
                "output": tool.output_text,
                "sequence": at,
                "updatedSequence": at,
            });
            if !tool.media.is_empty() {
                act["media"] = serde_json::to_value(&tool.media).unwrap_or_default();
            }
            part_ids.push(part_id);
            activities.push(act);
        }

        if Some(&run.id) == current.map(|c| &c.id) && run.accepts_answers() {
            for tool in run.tools.iter().filter(|t| t.state == "waiting") {
                let at = next_at;
                next_at += 1;
                if let Some(request) = tool.origin.as_ref().and_then(|o| o.approval.as_ref()) {
                    let mut request = request.clone();
                    request.request_id = tool.call_id.clone();
                    request.turn_id = run.id.clone();
                    request.sequence = at as i64;
                    approvals.push(json!(request));
                    continue;
                }
                approvals.push(json!({
                    "requestId": tool.call_id,
                    "turnId": run.id,
                    "itemId": tool.call_id,
                    "kind": if tool.name == "bash" { "command" } else { "file-change" },
                    "title": tool.name,
                    "command": tool.input.get("command").and_then(Value::as_str),
                    "cwd": null,
                    "commandActions": [],
                    "networkApprovalContext": null,
                    "grantRoot": tool.input.get("path").and_then(Value::as_str),
                    "policyChangeRequested": false,
                    "reason": null,
                    "availableDecisions": ["accept", "decline"],
                    "sequence": at,
                }));
            }
        }

        // 2b. First-class visual/rich artifacts (HTML, SVG, images, documents).
        for (art_index, artifact) in run.artifacts.iter().enumerate() {
            let at = base_seq + 500 + art_index as u64;
            let part_id = format!("{}:artifact:{}", run.id, artifact.id);
            let mut detail = serde_json::Map::new();
            detail.insert("artifactId".into(), json!(artifact.id));
            detail.insert(
                "artifactKind".into(),
                json!(artifact_kind_str(artifact.kind)),
            );
            if let Some(tool) = artifact.created_by_tool.as_deref() {
                detail.insert("toolName".into(), json!(tool));
            }
            if let Some(rev) = artifact.content_revision.as_deref() {
                detail.insert("artifactRevision".into(), json!(rev));
            }
            let mut media = Vec::new();
            match &artifact.source {
                ArtifactSource::WorkspacePath { relative_path } => {
                    detail.insert("path".into(), json!(relative_path));
                }
                ArtifactSource::InlineHtml { html } => {
                    detail.insert("inlineHtml".into(), json!(html));
                }
                ArtifactSource::InlineBlob {
                    mime_type,
                    data_base64,
                } => {
                    media.push(json!({
                        "mimeType": mime_type,
                        "dataBase64": data_base64,
                        "alt": artifact.title.clone(),
                    }));
                }
                ArtifactSource::ExternalUrl { url } => {
                    detail.insert("url".into(), json!(url));
                }
            }
            if media.is_empty()
                && let Some(preview_b64) = artifact.preview_png_base64.as_deref()
                && !preview_b64.trim().is_empty()
            {
                media.push(json!({
                    "mimeType": "image/png",
                    "dataBase64": preview_b64,
                    "alt": artifact.title.clone(),
                }));
            }
            let label = artifact
                .title
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| match &artifact.source {
                    ArtifactSource::WorkspacePath { relative_path } => relative_path.clone(),
                    ArtifactSource::InlineHtml { .. } => "HTML Preview".into(),
                    ArtifactSource::InlineBlob { .. } => "Artifact".into(),
                    ArtifactSource::ExternalUrl { url } => url.clone(),
                });
            let mut act = json!({
                "id": part_id,
                "turnId": run.id,
                "itemId": artifact.id,
                "kind": "tool",
                "label": label,
                "status": "completed",
                "detail": Value::Object(detail),
                "output": "",
                "sequence": at,
                "updatedSequence": at,
            });
            if !media.is_empty() {
                act["media"] = Value::Array(media);
            }
            part_ids.push(part_id);
            activities.push(act);
        }

        // 3. Assistant reply: the text after the last step.
        let reply = match &text[layout.tail..] {
            rest if layout.tail > 0 => rest.trim_start_matches('\n'),
            rest => rest,
        };
        // Keep the same status slot when a run is stopped before any
        // visible output. No empty reply is added after real steps.
        let stopped_before_output =
            run.state == DurableRunState::Stopped && text.is_empty() && layout.pieces.is_empty();
        if !reply.is_empty()
            || stopped_before_output
            || (run.state.is_active() && run.state != DurableRunState::Queued)
        {
            let asst_id = assistant_part_id(&run.id, layout.tail);
            part_ids.push(asst_id.clone());
            messages.push(json!({
                "id": asst_id,
                "turnId": run.id,
                "itemId": null,
                "role": "assistant",
                "text": reply,
                "streaming": run.reply_streaming(),
                "terminalState": terminal_state(run.state),
                "sequence": base_seq + 999,
                "updatedSequence": updated_seq,
            }));
        }

        let turn_status = if run.state == DurableRunState::Queued {
            "queued"
        } else if run.state == DurableRunState::OutcomeUnknown {
            "outcome-unknown"
        } else if run.state.is_active() {
            "running"
        } else {
            terminal_state(run.state).unwrap_or("completed")
        };
        // The machine stamps a run when it accepts it and on every change;
        // a finished run's last stamp is its end. Without a stamp the turn
        // has no clock, and the chat says so instead of counting from zero.
        let started_at_ms = crate::clock::date_parse(&run.created_at);
        let duration_ms = started_at_ms
            .filter(|_| run.state.is_terminal())
            .zip(crate::clock::date_parse(&run.updated_at))
            .and_then(|(start, end)| (end >= start).then_some(end - start));
        turns.push(json!({
            "id": run.id,
            "startedAtMs": started_at_ms,
            "durationMs": duration_ms,
            "status": turn_status,
            "startedAtSequence": base_seq,
            "completedAtSequence": run.state.is_terminal().then_some(base_seq + 999),
            "partIds": part_ids,
        }));
    }

    let questions = current
        .filter(|r| r.accepts_answers())
        .map(|r| serde_json::to_value(&r.questions).unwrap_or_else(|_| Value::Array(Vec::new())))
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let full = runs.len() == 100;
    let value = json!({
        "schemaVersion": 1,
        "sessionState": if current.is_some() { "active" } else { "empty" },
        "lastSequence": runs.iter().map(|run| run.sequence).sum::<u64>(),
        "history": {
            "coverage": if full { "partial" } else { "complete" },
            "reason": if full { Value::from("read-limit") } else { Value::Null }
        },
        "displayWindow": { "truncated": full },
        "missingRanges": [],
        "messages": messages,
        "activities": activities,
        "approvals": approvals,
        "questions": questions,
        "turns": turns,
        "parts": [],
        "rows": [],
        "connectionStatus": null,
        "runningTurnId": if active {
            current.map(|run| Value::from(run.id.as_str())).unwrap_or(Value::Null)
        } else {
            Value::Null
        },
        "terminalState": current.and_then(|r| terminal_state(r.state)),
        "usage": null,
        "presentation": {
            "phase": run_phase(current),
            "terminalState": presentation_state(current),
            "pendingPrompt": null,
            "submitting": false,
            "stopping": current.is_some_and(DurableRun::stop_pending),
        },
    });
    let display =
        AgentDisplay::from_value(&value).expect("durable projection has every collection");
    AgentProjection::project(&display, None).expect("durable projection reads as a display")
}
