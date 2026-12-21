//! Pure incremental projector transforming live `po-agent` [`AgentProjection`]
//! snapshots (updated in-memory via `AgentProjection::apply(&display_patch)`)
//! into cursor-ordered Channel 1 [`RunEventKind`] deltas.
//!
//! Shared by BOTH Local (`LocalAgentSessionPort`) and Remote Host
//! (`RuntimeHostAgentExecutor`) so neither polls `ResumeSession` during normal
//! streaming.
use super::types::{
    ArtifactKind, ArtifactSource, DurableRunState, DurableToolCall, ReplyPhase, RunArtifact,
    RunEventKind,
};
use crate::agent::contract::dto::{Activity, AgentProjection, Question, TranscriptMessage};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// What separates two of a turn's assistant messages in its run text.
pub const MESSAGE_GAP: &str = "\n\n";

/// The assistant messages of the turns `in_turn` accepts that hold text, in
/// the order they were written.
fn written_messages<'a>(
    projection: &'a AgentProjection,
    in_turn: &dyn Fn(Option<&str>) -> bool,
) -> Vec<&'a TranscriptMessage> {
    let mut messages: Vec<&TranscriptMessage> = projection
        .messages
        .iter()
        .map(|m| m.as_ref())
        .filter(|m| m.role == "assistant" && in_turn(m.turn_id.as_deref()) && !m.text.is_empty())
        .collect();
    messages.sort_by_key(|m| m.sequence);
    messages
}

/// A turn's assistant text as one run text: every message it wrote, in
/// order, [`MESSAGE_GAP`] between two. An Agent that says what it will do,
/// works, then answers keeps both what it said and its answer.
pub fn turn_assistant_text(
    projection: &AgentProjection,
    in_turn: &dyn Fn(Option<&str>) -> bool,
) -> String {
    written_messages(projection, in_turn)
        .iter()
        .map(|m| m.text.as_str())
        .collect::<Vec<_>>()
        .join(MESSAGE_GAP)
}

fn reply_phase(message: &TranscriptMessage) -> ReplyPhase {
    if message.streaming {
        ReplyPhase::Streaming
    } else {
        ReplyPhase::Completed
    }
}

/// Stored history and live frames use the same message order and boundary.
pub fn turn_reply_phase(
    projection: &AgentProjection,
    in_turn: &dyn Fn(Option<&str>) -> bool,
) -> Option<ReplyPhase> {
    written_messages(projection, in_turn)
        .last()
        .map(|m| reply_phase(m))
}

/// Where a step written at `sequence` stands in [`turn_assistant_text`]:
/// after every message written before it ([`DurableToolCall::text_offset`]).
pub fn text_offset_before(
    projection: &AgentProjection,
    in_turn: &dyn Fn(Option<&str>) -> bool,
    sequence: i64,
) -> u64 {
    let before: Vec<usize> = written_messages(projection, in_turn)
        .iter()
        .filter(|m| m.sequence < sequence)
        .map(|m| m.text.len())
        .collect();
    let gaps = before.len().saturating_sub(1) * MESSAGE_GAP.len();
    (before.iter().sum::<usize>() + gaps) as u64
}

/// Why a turn of the turns `in_turn` accepts failed, in the Agent's own
/// words: the last error it reported there (an [`Activity`] of kind
/// `error`, labelled with the Agent's sentence).
pub fn turn_failure_reason(
    projection: &AgentProjection,
    in_turn: &dyn Fn(Option<&str>) -> bool,
) -> Option<String> {
    projection
        .activities
        .iter()
        .filter(|a| a.kind == "error" && in_turn(a.turn_id.as_deref()))
        .max_by_key(|a| a.sequence)
        .map(|a| a.label.trim().to_owned())
        .filter(|label| !label.is_empty())
}

/// Output of observing one incremental [`AgentProjection`] frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IncrementalStep {
    /// Ordered incremental Channel 1 events produced since the previous frame.
    pub events: Vec<RunEventKind>,
    /// Completion may arrive without a text delta. Match the UTF-8 extent so a
    /// delayed boundary cannot close a newer answer in this same turn.
    pub completed_reply_bytes: Option<usize>,
    /// Set once the target turn reaches a terminal state (`Succeeded`, `Stopped`, `Failed`).
    pub terminal: Option<DurableRunState>,
    /// Why the turn failed, when it did and the Agent said why
    /// ([`turn_failure_reason`]).
    pub terminal_reason: Option<String>,
    /// Standalone request placeholders no longer in the native pending set.
    /// Their disappearance alone does not say whether access was granted.
    pub retired_approvals: Vec<String>,
    /// True when the turn is currently paused waiting on a user approval decision.
    pub waiting_approval: bool,
    /// True when the turn is currently paused waiting on a user question answer.
    pub waiting_question: bool,
}

/// Stateful per-run incremental projector emitting exact `TextDelta`,
/// `ToolStarted` / `ToolUpdated` / `ToolCompleted` (preserving `ActivityMedia`),
/// `ArtifactPublished`, and `StateChanged` transitions from live `SessionFrame::Delta` updates.
#[derive(Clone, Debug)]
pub struct IncrementalRunProjector {
    turn_id: Option<String>,
    prior_turn_ids: HashSet<String>,
    /// Bytes of the run text sent so far, gaps included.
    emitted_text_bytes: usize,
    /// Each assistant message sent so far, with the bytes of it sent.
    emitted_messages: Vec<(String, usize)>,
    emitted_tools: HashMap<String, DurableToolCall>,
    emitted_questions: Vec<Question>,
    emitted_artifacts: HashMap<String, RunArtifact>,
    last_state: DurableRunState,
    saw_running: bool,
}

impl IncrementalRunProjector {
    pub fn new(turn_id: Option<String>) -> Self {
        Self {
            turn_id,
            prior_turn_ids: HashSet::new(),
            emitted_text_bytes: 0,
            emitted_messages: Vec::new(),
            emitted_tools: HashMap::new(),
            emitted_questions: Vec::new(),
            emitted_artifacts: HashMap::new(),
            last_state: DurableRunState::Running,
            saw_running: false,
        }
    }

    /// Creates a projector for a brand-new turn on an existing session,
    /// recording all already-present turn IDs so stale frames from earlier
    /// turns can never prematurely complete the new run.
    pub fn for_next_turn(baseline: &AgentProjection) -> Self {
        let mut prior_turn_ids: HashSet<String> =
            baseline.turns.iter().map(|t| t.id.clone()).collect();
        for msg in &baseline.messages {
            if let Some(tid) = msg.turn_id.as_ref() {
                prior_turn_ids.insert(tid.clone());
            }
        }
        Self {
            turn_id: None,
            prior_turn_ids,
            emitted_text_bytes: 0,
            emitted_messages: Vec::new(),
            emitted_tools: HashMap::new(),
            emitted_questions: Vec::new(),
            emitted_artifacts: HashMap::new(),
            last_state: DurableRunState::Running,
            saw_running: false,
        }
    }

    pub fn turn_id(&self) -> Option<&str> {
        self.turn_id.as_deref()
    }

    pub fn set_turn_id(&mut self, turn_id: String) {
        if !turn_id.is_empty() {
            self.prior_turn_ids.remove(&turn_id);
            self.turn_id = Some(turn_id);
        }
    }

    /// Computes exact incremental [`RunEventKind`] deltas from `projection`.
    pub fn observe(&mut self, projection: &AgentProjection) -> IncrementalStep {
        if self.turn_id.is_none() {
            if let Some(running) = projection
                .running_turn_id
                .as_ref()
                .filter(|id| !self.prior_turn_ids.contains(id.as_str()))
            {
                self.turn_id = Some(running.clone());
            } else if let Some(last) = projection
                .turns
                .last()
                .filter(|t| !self.prior_turn_ids.contains(t.id.as_str()))
            {
                self.turn_id = Some(last.id.clone());
            } else if !self.prior_turn_ids.is_empty() {
                // New turn has not appeared in the session projection yet; ignore prior turns.
                return IncrementalStep::default();
            }
        }
        let target_turn_owned = self.turn_id.clone();
        let target_turn = target_turn_owned.as_deref();
        let matches_turn = |tid: Option<&str>| match target_turn {
            Some(expected) => tid == Some(expected),
            None => true,
        };

        let mut step = IncrementalStep::default();

        // 1. Collect pending approvals for this turn so matching tools mark `waiting`.
        let mut approval_ids = std::collections::HashSet::new();
        for approval in &projection.approvals {
            if matches_turn(Some(approval.turn_id.as_str())) {
                approval_ids.insert(approval.request_id.clone());
            }
        }

        // 2. Diff tool activities (preserving structured `ActivityMedia`).
        for activity in &projection.activities {
            if !matches_turn(activity.turn_id.as_deref()) {
                continue;
            }
            let call_id = activity
                .item_id
                .clone()
                .unwrap_or_else(|| activity.id.clone());
            let mut state = match activity.status.as_str() {
                "running" => "executing".to_owned(),
                "failed" => "failed".to_owned(),
                "cancelled" => "rejected".to_owned(),
                _ => "completed".to_owned(),
            };
            if approval_ids.contains(&call_id) {
                state = "waiting".to_owned();
            }
            let next_tool = DurableToolCall {
                call_id: call_id.clone(),
                name: activity.label.clone(),
                input: serde_json::to_value(&activity.detail).unwrap_or(Value::Null),
                state,
                output_text: activity.output.clone(),
                media: activity.media.clone(),
                is_error: activity.status == "failed",
                text_offset: Some(text_offset_before(
                    projection,
                    &matches_turn,
                    activity.sequence,
                )),
            };
            self.emit_tool_if_changed(next_tool, &mut step.events);
            if activity.status != "running"
                && activity.status != "failed"
                && activity.status != "cancelled"
                && let Some(artifact) = extract_activity_artifact(activity)
            {
                self.emit_artifact_if_changed(artifact, &mut step.events);
            }
        }

        // 3. Emit standalone pending approvals that do not yet have a matching activity row.
        for approval in &projection.approvals {
            if !matches_turn(Some(approval.turn_id.as_str())) {
                continue;
            }
            if !self.emitted_tools.contains_key(&approval.request_id) {
                let next_tool = DurableToolCall {
                    call_id: approval.request_id.clone(),
                    name: approval.title.clone(),
                    input: json!({
                        "command": approval.command,
                        "path": approval.grant_root,
                    }),
                    state: "waiting".into(),
                    output_text: String::new(),
                    media: Vec::new(),
                    is_error: false,
                    text_offset: Some(text_offset_before(
                        projection,
                        &matches_turn,
                        approval.sequence,
                    )),
                };
                self.emit_tool_if_changed(next_tool, &mut step.events);
            }
        }

        // A standalone permission has no activity to emit a later ToolUpdated.
        // Ignore frames for a different turn. Matched activities have already
        // advanced above, and must keep their real output and state.
        if target_turn.is_some_and(|id| {
            projection.running_turn_id.as_deref() == Some(id)
                || projection.turns.iter().any(|turn| turn.id == id)
        }) {
            self.emitted_tools.retain(|id, tool| {
                if tool.state == "waiting" && !approval_ids.contains(id) {
                    step.retired_approvals.push(id.clone());
                    return false;
                }
                true
            });
            step.retired_approvals.sort_unstable();
        }

        // 3b. Emit pending structured questions when changed.
        let pending_questions: Vec<Question> = projection
            .questions
            .iter()
            .filter(|q| matches_turn(Some(q.turn_id.as_str())))
            .map(|q| (**q).clone())
            .collect();
        if pending_questions != self.emitted_questions {
            self.emitted_questions = pending_questions.clone();
            step.events.push(RunEventKind::QuestionsUpdated {
                questions: pending_questions.clone(),
            });
        }

        // 4. Emit what each assistant message wrote since the last frame
        // (UTF-8 safe suffixes). A turn can write several messages (what it
        // will do, then its answer after the steps): each is sent in order,
        // a new one after a gap, so the run text holds all of them.
        let messages = written_messages(projection, &matches_turn);
        if messages
            .last()
            .is_some_and(|m| reply_phase(m) == ReplyPhase::Completed)
        {
            step.completed_reply_bytes = Some(
                messages.iter().map(|m| m.text.len()).sum::<usize>()
                    + messages.len().saturating_sub(1) * MESSAGE_GAP.len(),
            );
        }
        for msg in messages {
            let index = match self.emitted_messages.iter().position(|(id, _)| *id == msg.id) {
                Some(index) => index,
                None => {
                    self.emitted_messages.push((msg.id.clone(), 0));
                    self.emitted_messages.len() - 1
                }
            };
            let sent = self.emitted_messages[index].1;
            if msg.text.len() <= sent || !msg.text.is_char_boundary(sent) {
                continue;
            }
            let mut delta = String::new();
            if sent == 0 && self.emitted_text_bytes > 0 {
                delta.push_str(MESSAGE_GAP);
            }
            delta.push_str(&msg.text[sent..]);
            self.emitted_messages[index].1 = msg.text.len();
            self.emitted_text_bytes += delta.len();
            step.events.push(RunEventKind::TextDelta { delta });
        }

        // 5. Evaluate turn lifecycle transitions (WaitingApproval / WaitingQuestion / Running / Terminal).
        if !approval_ids.is_empty() {
            step.waiting_approval = true;
            if self.last_state != DurableRunState::WaitingApproval {
                self.last_state = DurableRunState::WaitingApproval;
                step.events.push(RunEventKind::StateChanged {
                    state: DurableRunState::WaitingApproval,
                    error_code: None,
                    error_message: None,
                });
            }
            return step;
        }

        if !pending_questions.is_empty() {
            step.waiting_question = true;
            if self.last_state != DurableRunState::Running {
                self.last_state = DurableRunState::Running;
                step.events.push(RunEventKind::StateChanged {
                    state: DurableRunState::Running,
                    error_code: None,
                    error_message: None,
                });
            }
            return step;
        }

        let is_running_target = match (projection.running_turn_id.as_deref(), target_turn) {
            (Some(running), Some(expected)) => running == expected,
            (Some(_), None) => true,
            _ => false,
        };
        if is_running_target {
            self.saw_running = true;
            if self.last_state != DurableRunState::Running {
                self.last_state = DurableRunState::Running;
                step.events.push(RunEventKind::StateChanged {
                    state: DurableRunState::Running,
                    error_code: None,
                    error_message: None,
                });
            }
            return step;
        }

        // Check explicit terminal markers on turn, assistant message, or presentation.
        let turn_record = match target_turn {
            Some(expected) => projection.turns.iter().find(|t| t.id == expected),
            None => projection.turns.last(),
        };
        let turn_terminal = turn_record.and_then(|t| match t.status.as_str() {
            "completed" => Some(DurableRunState::Succeeded),
            "interrupted" | "cancelled" | "canceled" => Some(DurableRunState::Stopped),
            "failed" => Some(DurableRunState::Failed),
            _ => None,
        });
        let msg_terminal = projection
            .messages
            .iter()
            .rev()
            .find(|m| m.role == "assistant" && matches_turn(m.turn_id.as_deref()))
            .and_then(|m| m.terminal_state.as_deref())
            .and_then(map_terminal_str);
        let pres_terminal = projection
            .presentation
            .as_ref()
            .and_then(|p| map_terminal_str(p.terminal_state.as_str()));

        let progressed =
            self.saw_running || self.emitted_text_bytes > 0 || !self.emitted_tools.is_empty();
        let final_state = turn_terminal
            .or(msg_terminal)
            .or(pres_terminal.filter(|_| progressed));

        if let Some(state) = final_state {
            self.last_state = state;
            step.terminal = Some(state);
            if state == DurableRunState::Failed {
                step.terminal_reason = turn_failure_reason(projection, &matches_turn);
            }
        }
        step
    }

    fn emit_tool_if_changed(&mut self, next: DurableToolCall, out: &mut Vec<RunEventKind>) {
        let is_terminal = matches!(next.state.as_str(), "completed" | "failed" | "rejected");
        match self.emitted_tools.get(&next.call_id) {
            None => {
                let kind = if is_terminal {
                    RunEventKind::ToolCompleted { tool: next.clone() }
                } else {
                    RunEventKind::ToolStarted { tool: next.clone() }
                };
                self.emitted_tools.insert(next.call_id.clone(), next);
                out.push(kind);
            }
            Some(prev) if prev != &next => {
                let kind = if is_terminal {
                    RunEventKind::ToolCompleted { tool: next.clone() }
                } else {
                    RunEventKind::ToolUpdated { tool: next.clone() }
                };
                self.emitted_tools.insert(next.call_id.clone(), next);
                out.push(kind);
            }
            Some(_) => {}
        }
    }
    fn emit_artifact_if_changed(&mut self, next: RunArtifact, out: &mut Vec<RunEventKind>) {
        match self.emitted_artifacts.get(&next.id) {
            Some(prev) if prev == &next => {}
            _ => {
                self.emitted_artifacts.insert(next.id.clone(), next.clone());
                out.push(RunEventKind::ArtifactPublished { artifact: next });
            }
        }
    }
}

fn extract_activity_artifact(activity: &Activity) -> Option<RunArtifact> {
    let kind_str = activity.detail.text("artifactKind");
    let inline_html = activity
        .detail
        .text("inlineHtml")
        .filter(|s| !s.trim().is_empty());
    if kind_str.is_none() && inline_html.is_none() {
        return None;
    }
    let kind = kind_str
        .and_then(ArtifactKind::from_wire)
        .unwrap_or(ArtifactKind::Html);
    let source = if let Some(html) = inline_html {
        ArtifactSource::InlineHtml {
            html: html.to_owned(),
        }
    } else if let Some(path) = activity
        .detail
        .text("path")
        .filter(|s| !s.trim().is_empty())
    {
        ArtifactSource::WorkspacePath {
            relative_path: path.to_owned(),
        }
    } else {
        let url = activity.detail.text("url").filter(|s| !s.trim().is_empty())?;
        ArtifactSource::ExternalUrl {
            url: url.to_owned(),
        }
    };
    let id = activity
        .detail
        .text("artifactId")
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| activity.item_id.clone())
        .unwrap_or_else(|| activity.id.clone());
    let title = activity
        .detail
        .text("artifactTitle")
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| (!activity.label.trim().is_empty()).then(|| activity.label.clone()));
    let created_by_tool = activity
        .detail
        .text("discoveredBy")
        .or_else(|| activity.detail.text("toolName"))
        .map(str::to_owned);
    let content_revision = activity.detail.text("artifactRevision").map(str::to_owned);
    let preview_png_base64 = activity
        .media
        .iter()
        .find(|m| !m.data_base64.trim().is_empty())
        .map(|m| m.data_base64.clone());
    Some(RunArtifact {
        id,
        kind,
        title,
        source,
        preview_png_base64,
        created_by_tool,
        content_revision,
    })
}

fn map_terminal_str(raw: &str) -> Option<DurableRunState> {
    match raw {
        "completed" | "succeeded" => Some(DurableRunState::Succeeded),
        "interrupted" | "stopped" | "cancelled" | "canceled" => Some(DurableRunState::Stopped),
        "failed" => Some(DurableRunState::Failed),
        _ => None,
    }
}
