//! One open chat, run by desktop's own session client
//! ([`UnifiedSessionController`]) over the Cloud's hosted Agent
//! ([`CloudHostedSessionPort`] on a per-computer [`Hub`]): history, the
//! running turn as it streams, send, stop and approvals all go over the
//! Control Plane, without waking the computer until a turn needs it. What the
//! phone shows is the session's display projected per turn, with the same
//! step labels and lanes desktop's chat uses.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use po_contracts::agent::contract::dto::{AgentProjection, Part};
use po_contracts::agent::contract::session_port::AgentSessionPort;
use po_contracts::wake::Wake;
use po_session::features::chat_session::domain::activity_presentation::{
    agent_activity_summary, command_metadata, format_agent_activity_label, output_for_activity,
};
use po_session::features::chat_session::domain::stream_presentation::{
    heal_streaming_markdown_tail, split_streaming_blocks,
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
    /// What it did (`Ran command`, `Read`, `Edited 2 files`…), as desktop says it.
    pub label: String,
    /// What it did it to: the command, the path, the query.
    pub summary: String,
    pub output: String,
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
    /// The Agent's answer, Markdown; grows while the turn streams.
    pub answer: String,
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

/// The display, one entry per turn: the prompt, its steps and the answer.
fn turns(projection: &AgentProjection) -> Vec<TurnInfo> {
    let parts: HashMap<&str, &Part> = projection.parts.iter().map(|p| (p.id.as_str(), p.as_ref())).collect();
    let running_turn = projection.running_turn();
    projection
        .turns
        .iter()
        .map(|turn| {
            let mut prompt = String::new();
            let mut sender = None;
            let mut answer: Vec<&str> = Vec::new();
            let mut steps = Vec::new();
            for part in turn.part_ids.iter().filter_map(|id| parts.get(id.as_str())) {
                match part.kind.as_str() {
                    "user" => {
                        if prompt.is_empty() {
                            prompt = part.text.clone();
                            if part.sender_is_self == Some(false) {
                                sender = part.sender_name.clone();
                            }
                        }
                    }
                    "assistant" => {
                        if !part.text.trim().is_empty() {
                            answer.push(&part.text);
                        }
                    }
                    _ => {
                        if let Some(step) = step(part) {
                            steps.push(step);
                        }
                    }
                }
            }
            let running = turn.status == "running" || running_turn == Some(turn.id.as_str());
            let mut answer = answer.join("\n\n");
            if running {
                // The block still streaming is closed the way desktop closes it.
                let (stable, tail) = split_streaming_blocks(&answer);
                answer = format!("{stable}{}", heal_streaming_markdown_tail(tail).0);
            }
            TurnInfo {
                id: turn.id.clone(),
                prompt,
                sender,
                steps,
                answer,
                running,
                status: turn.status.clone(),
                started_at_ms: turn.started_at_ms,
                duration_ms: turn.duration_ms,
            }
        })
        .collect()
}

fn step(part: &Part) -> Option<StepInfo> {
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
        running: matches!(status, "queued" | "running" | "pending" | "in-progress"),
        failed: matches!(status, "failed" | "blocked" | "declined" | "error"),
        duration_ms,
    })
}
