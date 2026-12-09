//! One open chat, run by desktop's own session client
//! ([`UnifiedSessionController`]) over the Cloud's hosted Agent
//! ([`CloudHostedSessionPort`] on a per-computer [`Hub`]): history, the
//! running turn as it streams, send, stop and approvals all go over the
//! Control Plane, without waking the computer until a turn needs it. What the
//! phone shows is the session's display projected per turn, with the same
//! step labels and lanes desktop's chat uses.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use po_contracts::agent::contract::activity_semantics::is_tool_activity;
use po_contracts::agent::contract::dto::{AgentProjection, Part};
use po_contracts::agent::contract::session_port::AgentSessionPort;
use po_contracts::wake::Wake;
use po_session::features::chat_session::domain::activity_presentation::{
    agent_activity_summary, command_metadata, format_agent_activity_label, output_for_activity,
};
use po_session::features::chat_session::domain::agent_tool_steps::{
    AgentToolStepSegment, agent_tool_step_segments_with, is_active_tool_status,
};
use po_session::features::chat_session::domain::folding_policy::{FoldingPolicy, StepGroupKind};
use po_session::features::chat_session::domain::stream_presentation::{
    heal_streaming_markdown_tail, split_streaming_blocks,
};
use po_session::features::chat_session::domain::transcript_rows::{
    STANDARD_CONTROL_SIZE, build_agent_timeline,
};
use po_session::features::chat_session::domain::turn_timeline::{TimelineLane, classify_part_lane};
use po_session::features::chat_session::session::UnifiedSessionController;
use po_session::features::session_ports::cloud_byo::{
    self as byo_store, ByoSessionRecord, CloudByoSessionPort, default_cloud_byo_agent,
    reasoning_effort_from_str,
};
use po_session::features::session_ports::cloud_hosted::{CloudHostedSessionPort, Hub, storage_dir};
use po_workspace::cloud::auth::Cancellation;
use po_workspace::workspace::cloud::{agent, agent_compute_api, services};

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

#[derive(uniffi::Record, Clone, Debug)]
pub struct ChatInfo {
    /// Set once the Cloud has the session (after its first message).
    pub session_id: Option<String>,
    pub title: Option<String>,
    pub turns: Vec<TurnInfo>,
    /// The message on its way out, before the Cloud shows its turn.
    pub pending_prompt: Option<String>,
    pub loading: bool,
    pub running: bool,
    pub submitting: bool,
    pub stopping: bool,
    pub approval: Option<ApprovalInfo>,
    pub error: Option<String>,
    /// Owned by someone else in a shared Project: read-only here.
    pub teammate: bool,
}

#[derive(uniffi::Object)]
pub struct LiveChat {
    controller: UnifiedSessionController,
    byo: Option<(Arc<Shared>, String, Arc<CloudByoSessionPort>)>,
    closed: Arc<AtomicBool>,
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
    let binding = shared.broker.signed_in_binding().ok_or(MobileError::Failed { reason: "Not signed in.".into() })?;
    let target = agent::AgentTarget::control_plane(shared.broker.clone(), binding.clone(), computer_id.clone())
        .ok_or(MobileError::Failed { reason: "This computer can’t be reached.".into() })?;
    let hub = hub(shared, &target);
    let parsed_cli = cli_id.as_deref().and_then(agent_compute_api::CliAgentId::parse);
    let parsed_effort = effort.as_deref().and_then(reasoning_effort_from_str);
    let is_byo_restore = session_id.as_deref().is_some_and(byo_store::is_byo_session_id);

    let (port, byo): (Arc<dyn AgentSessionPort>, Option<(Arc<Shared>, String, Arc<CloudByoSessionPort>)>) =
        if is_byo_restore {
            let sid = session_id.as_deref().unwrap();
            let exec_ctx = crate::agents::capture_byo_exec_context(shared, &computer_id);
            let (record, needs_cloud_hydrate) = if let Some(local) = byo_store::load(hub.dir(), hub.storage(), sid) {
                (local, false)
            } else if let Some(summary) = byo_store::summary_for(hub.dir(), hub.storage(), sid) {
                let mut rec = ByoSessionRecord::fallback(
                    summary.session_id,
                    computer_id.clone(),
                    summary.cli,
                    Some(&summary.title),
                );
                rec.runtime_id = summary.runtime_id;
                if !summary.created_at.trim().is_empty() {
                    rec.created_at = summary.created_at;
                }
                if !summary.updated_at.trim().is_empty() {
                    rec.updated_at = summary.updated_at;
                }
                rec.updated_at_ms = summary.updated_at_ms;
                if let Some(psid) = summary.provider_session_id {
                    rec.provider_sessions.insert(summary.cli, psid);
                }
                (rec, true)
            } else {
                (
                    ByoSessionRecord::fallback(
                        sid.to_owned(),
                        computer_id.clone(),
                        parsed_cli.unwrap_or_else(default_cloud_byo_agent),
                        None,
                    ),
                    true,
                )
            };
            let byo_port = Arc::new(
                CloudByoSessionPort::from_restored(hub, record, exec_ctx, needs_cloud_hydrate)
                    .map_err(|reason| MobileError::Failed { reason })?,
            );
            (byo_port.clone(), Some((shared.clone(), computer_id, byo_port)))
        } else if session_id.is_none() && let Some(cli) = parsed_cli {
            let exec_ctx = crate::agents::capture_byo_exec_context(shared, &computer_id);
            let sel = shared.agents.active_selection(&computer_id).filter(|s| s.agent_id == cli);
            let chosen_model = model.filter(|m| !m.trim().is_empty()).or_else(|| sel.as_ref().and_then(|s| s.model.clone()));
            let chosen_effort = parsed_effort.or_else(|| sel.as_ref().and_then(|s| s.reasoning_effort));
            let byo_port = Arc::new(
                CloudByoSessionPort::new_fresh(hub, cli, chosen_model, chosen_effort, exec_ctx)
                    .map_err(|reason| MobileError::Failed { reason })?,
            );
            (byo_port.clone(), Some((shared.clone(), computer_id, byo_port)))
        } else {
            let saved = session_id.as_ref().and_then(|id| {
                let places = shared.places.lock().unwrap();
                places.sessions.get(&computer_id)?.iter().find(|s| &s.id == id).cloned()
            });
            let shared_session = saved.as_ref().is_some_and(|s| s.is_shared());
            // Receipts of messages on their way out persist per chat, as desktop's tabs do.
            let key = format!("mobile:{}", session_id.clone().unwrap_or_else(|| uuid_like()));
            let port = CloudHostedSessionPort::new(hub, &key, saved, shared_session)
                .map_err(|reason| MobileError::Failed { reason })?;
            (Arc::new(port), None)
        };

    let (wake, changes) = Wake::channel();
    let controller = UnifiedSessionController::new(port, session_id, Some(binding.user.clone()), wake);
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
    Ok(Arc::new(LiveChat { controller, byo, closed }))
}

/// The computer's Hub for this sign-in (`HostedChats::register` on desktop).
fn hub(shared: &Arc<Shared>, target: &agent::AgentTarget) -> Arc<Hub> {
    let identity = format!("{}#{}#{}", target.storage, target.binding.instance, target.binding.epoch);
    let mut hubs = shared.hubs.lock().unwrap();
    hubs.entry(identity)
        .or_insert_with(|| {
            let transport = Arc::new(agent::BrokerTransport {
                broker: target.broker.clone(),
                binding: target.binding.clone(),
                cancel: Cancellation::default(),
                wait: agent::BATCH_WAIT,
            });
            let s = Arc::downgrade(shared);
            let project = target.project.clone();
            let hub = Hub::new_with_user(
                agent::Client::new_optional(transport, target.project.clone(), None),
                target.storage.clone(),
                storage_dir(),
                Some(target.binding.user.clone()),
                // The computer's chats changed (a new one, a new title): reload its list.
                Box::new(move || {
                    if let Some(s) = s.upgrade() {
                        crate::places::load_sessions(&s, project.clone());
                    }
                }),
            );
            hub.set_personal_agent_client(agent_compute_api::Client::new(Arc::new(services::BrokerTransport {
                broker: target.broker.clone(),
                binding: target.binding.clone(),
                cancel: Cancellation::default(),
            })));
            hub
        })
        .clone()
}

fn uuid_like() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("new-{nanos:x}")
}

#[uniffi::export]
impl LiveChat {
    /// What the chat shows now.
    pub fn info(&self) -> ChatInfo {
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
        ChatInfo {
            session_id: state.session_id.clone(),
            title: state.title_hint.clone().filter(|t| !t.trim().is_empty()),
            turns: turns(&projection),
            pending_prompt: state.pending_prompt.clone().filter(|p| !p.trim().is_empty()),
            loading: state.loading,
            running: state.is_running,
            submitting: state.submitting,
            stopping: state.stopping,
            approval,
            error: state.error.as_ref().map(|e| e.message.clone()),
            teammate,
        }
    }

    /// Sends a message (a new chat's first message creates its session).
    pub fn send(&self, text: String) -> Result<(), MobileError> {
        if let Some((shared, computer_id, byo_port)) = &self.byo {
            byo_port.update_exec_context(crate::agents::capture_byo_exec_context(shared, computer_id));
        }
        self.controller.set_draft(text);
        self.controller.submit_draft().map(|_| ()).map_err(|e| MobileError::Failed { reason: e.message })
    }

    pub fn stop(&self) {
        self.controller.stop();
    }

    pub fn approve(&self, request_id: String, decision: ApprovalDecision) {
        let (allow, id) = match decision {
            ApprovalDecision::Once => (true, "accept"),
            ApprovalDecision::Always => (true, "acceptForSession"),
            ApprovalDecision::Deny => (false, "decline"),
        };
        self.controller.resolve_approval(request_id, uuid_like(), allow, Some(id.into()));
    }

    pub fn dismiss_error(&self) {
        self.controller.dismiss_error();
    }

    /// The chat left the screen (`close` is taken by Kotlin's `AutoCloseable`).
    pub fn leave(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.controller.close();
    }
}

/// Projects `AgentProjection` into turns using core's `transcript_rows`,
/// `agent_tool_steps`, `folding_policy`, and `domain::markdown`.
fn turns(projection: &AgentProjection) -> Vec<TurnInfo> {
    let timeline = build_agent_timeline(projection, STANDARD_CONTROL_SIZE, None);
    let visible_ids: HashSet<&str> = timeline.rows.iter().map(|r| r.part_id.as_str()).collect();
    let running_turn = projection.running_turn();

    projection
        .turns
        .iter()
        .map(|turn| {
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

            let running = turn.status == "running" || running_turn == Some(turn.id.as_str());
            let mut answer = answer_parts.join("\n\n");
            if running {
                // The block still streaming is closed the way desktop closes it.
                let (stable, tail) = split_streaming_blocks(&answer);
                answer = format!("{stable}{}", heal_streaming_markdown_tail(tail).0);
            }
            let answer_blocks = markdown::parse_str(&answer);
            TurnInfo {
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
            }
        })
        .collect()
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

        let result = turns(&projection);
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
}
