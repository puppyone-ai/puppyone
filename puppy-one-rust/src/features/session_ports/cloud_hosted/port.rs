//! Cloud Channel 1 adapters implementing the unified [`AgentSessionPort`]
//! contract:
//! - [`CloudHostedSessionPort`]: production Dual-Plane driver backed by
//!   [`super::Hub`] + durable receipts + SWR `transcript_cache` + SSE streaming
//!   + team collaboration + structured error diagnostics.
//! - [`CloudAgentSessionPort`]: lightweight direct [`Client`] adapter for
//!   stateless Channel 1 unit/parity tests.
#![allow(dead_code)]
use super::controller::{CloudAgentController, CloudAgentState, CloudHistory, Hub, LABEL};
use super::projection::project_cloud_agent_runs_with_context;
use crate::agent::contract::dto::ActivityMedia;
use crate::agent::contract::session_port::{
    AgentSessionPort, ComputeWakeState, DisplayRead, DurableRun, DurableRunState,
    DurableToolCall, MachineCapabilities, RunEvent, RunEventKind, RunSessions,
    SessionBindingMode, SessionControlAction, SessionDiagnostic, SessionPortError,
    SessionPortErrorCode, SessionStatus, SessionSummary, SessionVisibility, SnapshotDisplayFeed,
    SnapshotRunFeed, SubmitTurn, TeamSessionMeta,
};
use crate::cloud::auth::Cancellation;
use crate::wake::Wake;
use crate::workspace::cloud::agent::{
    Client, CloudAttachment, Error as CloudError, Event as CloudEvent, Run as CloudRun,
    Session as CloudSession, Submission, Tool as CloudTool,
};
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

/// The hosted runtime's id (`CloudAgentHistory`'s `cloud-pi`).
pub const HOSTED_RUNTIME_ID: &str = "cloud-pi";
/// `iconKey: "puppyone-agent"`.
pub const HOSTED_ICON_KEY: &str = "puppyone-agent";

/// Classify a hosted Agent refusal strictly by `(status, allowlisted code)` so
/// an unrelated HTTP 409 (e.g. unconfigured model, unready project, stale
/// workbench) is never mislabeled as `cloud.agent.busy`.
pub(crate) fn error_label_key(status: Option<u16>, code: Option<&str>) -> &'static str {
    match (status, code) {
        (Some(401), _) => "cloud.auth.signInRequired",
        (Some(403), _) => "cloud.agent.permissionDenied",
        (Some(409), Some("agent_session_busy")) => "cloud.agent.busy",
        (Some(409), Some("agent_model_unconfigured")) => "native.cloudAgent.modelUnconfigured",
        (Some(409), Some("project_agent_not_ready")) => "native.cloudAgent.projectNotReady",
        (Some(409), Some("agent_unavailable")) => "native.cloudAgent.unavailable",
        (Some(409), Some("agent_request_conflict")) => "native.cloudAgent.requestConflict",
        (
            Some(409 | 404),
            Some(
                "interactive_workspace_required"
                | "workbench_not_running"
                | "workbench_generation_changed"
                | "workbench_not_found",
            ),
        ) => "native.cloudAgent.workspaceChanged",
        (Some(503), Some("managed_agent_inference_disabled" | "cloud_workbench_unavailable")) => {
            "native.cloudAgent.serviceUnavailable"
        }
        (Some(409), _) => "native.cloudAgent.conflict",
        (Some(422), _) => "cloud.agent.channel.upgradeRequired",
        _ => "cloud.agent.connectionError",
    }
}

pub(crate) fn error_diagnostic_lines(chat: &CloudAgentState, error: String) -> Vec<String> {
    let mut lines = Vec::new();
    match (chat.error_status, chat.error_code) {
        (Some(status), Some(code)) => lines.push(format!("HTTP {status} · {code}")),
        (Some(status), None) => lines.push(format!("HTTP {status}")),
        (None, Some(code)) => lines.push(code.to_owned()),
        (None, None) => {}
    }
    if let Some(request_id) = &chat.error_request_id {
        lines.push(format!("Request ID: {request_id}"));
    }
    if !error.is_empty() {
        lines.push(error);
    }
    lines
}

fn hosted_title_hint(chat: &CloudAgentState, history: &CloudHistory) -> String {
    let titled = |id: &str| {
        history
            .sessions
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.title.clone())
            .filter(|t| !t.is_empty())
    };
    chat.runs
        .first()
        .map(|run| run.prompt.chars().take(80).collect::<String>())
        .filter(|t| !t.is_empty())
        .or_else(|| chat.session_id.as_deref().and_then(titled))
        .or_else(|| chat.seed_title.clone().filter(|t| !t.trim().is_empty()))
        .unwrap_or_else(|| LABEL.into())
}

struct HostedBridge {
    controller: CloudAgentController,
    /// Turns sent through the port, by request id, until the Cloud names
    /// their runs.
    sent: Mutex<HashMap<String, DurableRun>>,
    feed: SnapshotRunFeed,
    /// The chat's display, built from the Cloud's runs when read.
    display: SnapshotDisplayFeed,
    listeners: Arc<Mutex<Vec<(u64, Arc<dyn Fn() + Send + Sync>)>>>,
    next_listener: AtomicU64,
    closed: Arc<AtomicBool>,
}

impl HostedBridge {
    /// Builds the display from the chat's runs as they are now.
    fn refresh_display(&self) {
        let chat = self.controller.snapshot();
        let is_team_context = chat.team_machine
            || chat.is_shared()
            || chat.is_teammate_task()
            || chat.runs.iter().any(|r| {
                r.user_id.as_deref().is_some_and(|uid| {
                    chat.current_user
                        .as_deref()
                        .is_some_and(|me| !me.is_empty() && uid != me)
                })
            });
        self.display.publish(&project_cloud_agent_runs_with_context(
            &chat.runs,
            chat.current_user.as_deref(),
            is_team_context,
        ));
    }
}

impl Drop for HostedBridge {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

/// Production Dual-Plane Cloud Hosted (`cloud-pi`) Channel 1 driver over [`Hub`]
/// implementing [`AgentSessionPort`] with SWR cache, durable receipts, SSE
/// resumption, team visibility, takeover, and structured error diagnostics.
#[derive(Clone)]
pub struct CloudHostedSessionPort {
    bridge: Arc<HostedBridge>,
}

impl CloudHostedSessionPort {
    pub fn new(
        hub: Arc<Hub>,
        key: &str,
        session: Option<CloudSession>,
        shared: bool,
    ) -> Result<Self, String> {
        let (wake, rx) = Wake::channel();
        let controller = CloudAgentController::new_with_shared(hub, key, session, shared, wake)?;
        let listeners: Arc<Mutex<Vec<(u64, Arc<dyn Fn() + Send + Sync>)>>> = Arc::default();
        let closed = Arc::new(AtomicBool::new(false));
        let listeners_bg = listeners.clone();
        let closed_bg = closed.clone();
        std::thread::spawn(move || {
            while rx.recv_blocking().is_ok() {
                if closed_bg.load(Ordering::SeqCst) {
                    break;
                }
                while rx.try_recv().is_ok() {}
                let cbs: Vec<Arc<dyn Fn() + Send + Sync>> = listeners_bg
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(_, cb)| cb.clone())
                    .collect();
                for cb in cbs {
                    cb();
                }
            }
        });
        Ok(Self {
            bridge: Arc::new(HostedBridge {
                controller,
                sent: Mutex::default(),
                feed: SnapshotRunFeed::default(),
                display: SnapshotDisplayFeed::default(),
                listeners,
                next_listener: AtomicU64::new(1),
                closed,
            }),
        })
    }

    pub fn submit_initial_with_attachments(
        &self,
        prompt: String,
        attachments: Vec<CloudAttachment>,
    ) {
        if !attachments.is_empty() {
            self.bridge
                .controller
                .submit_with_attachments(prompt, attachments);
        } else if !prompt.trim().is_empty() {
            self.bridge.controller.submit(prompt);
        }
    }

    pub fn hub(&self) -> &Arc<Hub> {
        self.bridge.controller.hub()
    }

    #[cfg(test)]
    pub(crate) fn hosted_state_for_test(&self) -> CloudAgentState {
        self.bridge.controller.snapshot()
    }
}

impl AgentSessionPort for CloudHostedSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        MachineCapabilities::cloud_hosted()
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        let mut sessions: Vec<SessionSummary> = self
            .bridge
            .controller
            .hub()
            .history()
            .sessions
            .into_iter()
            .map(map_session)
            .collect();
        // This tab's own session, before the History catalog has it.
        let chat = self.bridge.controller.snapshot();
        if let Some(id) = chat.session_id.clone()
            && !sessions.iter().any(|s| s.id == id)
        {
            sessions.insert(
                0,
                SessionSummary {
                    id,
                    title: chat.seed_title.clone(),
                    provider_id: Some(HOSTED_RUNTIME_ID.into()),
                    updated_at: chat
                        .runs
                        .last()
                        .map(|r| r.updated_at.clone())
                        .unwrap_or_default(),
                    ..SessionSummary::default()
                },
            );
        }
        if limit > 0 {
            sessions.truncate(limit);
        }
        Ok(sessions)
    }

    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        let snap = self.bridge.controller.snapshot();
        Ok(snap
            .runs
            .into_iter()
            .map(map_run)
            .filter(|r| session_id.is_empty() || r.session_id == session_id)
            .collect())
    }

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        if let Some(run) = self.receipt(&turn.request_id)? {
            return Ok(run);
        }
        let caps = self.capabilities();
        turn.validate_for(&caps)?;
        let prompt = turn.prompt_text();
        let attachments: Vec<CloudAttachment> = turn
            .image_attachments()
            .into_iter()
            .map(|att| CloudAttachment {
                kind: "image".into(),
                name: att.name.clone(),
                mime_type: att.mime_type.clone(),
                data_base64: att.data_base64.clone(),
            })
            .collect();
        let run = DurableRun {
            id: turn.request_id.clone(),
            session_id: self
                .bridge
                .controller
                .snapshot()
                .session_id
                .unwrap_or_default(),
            request_id: turn.request_id.clone(),
            provider_id: Some(HOSTED_RUNTIME_ID.into()),
            prompt: prompt.clone(),
            state: DurableRunState::Queued,
            ..Default::default()
        };
        self.bridge
            .sent
            .lock()
            .unwrap()
            .insert(turn.request_id.clone(), run.clone());
        self.bridge
            .controller
            .submit_request(turn.request_id, prompt, attachments);
        Ok(run)
    }

    fn receipt(&self, request_id: &str) -> Result<Option<DurableRun>, SessionPortError> {
        let chat = self.bridge.controller.snapshot();
        if let Some(run) = chat.runs.into_iter().find(|r| r.request_id == request_id) {
            return Ok(Some(map_run(run)));
        }
        Ok(self.bridge.sent.lock().unwrap().get(request_id).cloned())
    }

    /// The run read back from the Cloud, one event per change.
    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        let chat = self.bridge.controller.snapshot();
        let current = match chat
            .runs
            .into_iter()
            .find(|r| r.id == run_id || r.request_id == run_id)
        {
            Some(run) => map_run(run),
            None => {
                let Some(mut sent) = self.bridge.sent.lock().unwrap().get(run_id).cloned() else {
                    return Err(SessionPortError::not_found("No such run in this chat."));
                };
                let pending = chat
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.request_id == run_id);
                // The Cloud refused it (or the chat was busy): it ends
                // without running.
                if !chat.submitting && !pending {
                    sent.state = DurableRunState::Failed;
                    sent.error_code = Some("cloud_refused".into());
                }
                sent
            }
        };
        Ok(self.bridge.feed.read(run_id, &current, after_seq))
    }

    fn control(
        &self,
        _: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        match action {
            SessionControlAction::Stop => {
                self.bridge.controller.stop();
                Ok(DurableRun::default())
            }
            SessionControlAction::ResolveApproval { call_id, allow, .. } => {
                self.bridge.controller.approve(call_id, allow);
                Ok(DurableRun::default())
            }
            SessionControlAction::SetVisibility { visibility } => {
                let shared = visibility == SessionVisibility::Project;
                let snap = self.bridge.controller.snapshot();
                if snap.session_id.is_none() && snap.runs.is_empty() && !snap.submitting {
                    self.bridge.controller.set_shared(shared);
                } else {
                    self.bridge.controller.update_visibility(shared);
                }
                Ok(DurableRun {
                    visibility,
                    ..Default::default()
                })
            }
            SessionControlAction::Takeover => {
                self.bridge.controller.takeover_task();
                Ok(DurableRun::default())
            }
            SessionControlAction::Retry => {
                self.bridge.controller.retry();
                Ok(DurableRun::default())
            }
            _ => Err(SessionPortError::unsupported(
                "Cloud hosted sessions do not support this control action.",
            )),
        }
    }

    /// The chat's status; a run waiting for an approval shows as one in the
    /// display.
    fn status(&self, _session_id: Option<&str>) -> SessionStatus {
        let chat = self.bridge.controller.snapshot();
        let hub = self.bridge.controller.hub();
        let history = hub.history();
        let exceptional_state = chat
            .runs
            .last()
            .map(|r| r.state.as_str())
            .filter(|s| matches!(*s, "conflict" | "outcome_unknown" | "failed"))
            .map(str::to_owned);
        let exceptional_code = chat
            .runs
            .last()
            .and_then(|r| r.snapshot.code.clone());
        let diagnostic = chat.error.clone().map(|error| SessionDiagnostic {
            label_key: Some(error_label_key(chat.error_status, chat.error_code).to_owned()),
            summary: error.clone(),
            status_code: chat.error_status,
            error_code: chat.error_code.map(str::to_owned),
            request_id: chat.error_request_id.clone(),
            lines: error_diagnostic_lines(&chat, error),
            retryable: true,
            blocking: true,
        });
        let wake_state = if chat.waking_compute {
            ComputeWakeState::Waking
        } else if hub.has_workbench() {
            ComputeWakeState::Live
        } else {
            ComputeWakeState::Sleeping
        };
        let visibility = if chat.is_shared() {
            SessionVisibility::Project
        } else {
            SessionVisibility::Private
        };
        let effective_owner_id = chat
            .owner_user_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                chat.runs
                    .last()
                    .and_then(|r| r.session_owner_user_id.as_deref())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| {
                chat.runs
                    .first()
                    .and_then(|r| r.user_id.as_deref())
                    .filter(|s| !s.is_empty())
            })
            .map(str::to_owned);
        let team = TeamSessionMeta {
            team_machine: chat.team_machine,
            visibility,
            owner_user_id: effective_owner_id,
            owner_name: chat.owner_display_name(),
            taken_over_notice: chat.taken_over_notice.clone(),
        };
        let run = chat.runs.last();
        SessionStatus {
            session_id: chat.session_id.clone(),
            title_hint: Some(hosted_title_hint(&chat, &history)),
            runtime_id: Some(HOSTED_RUNTIME_ID.into()),
            runtime_label: Some(LABEL.into()),
            runtime_icon_key: Some(HOSTED_ICON_KEY.into()),
            binding_mode: SessionBindingMode::Unbound,
            runs_empty: chat.runs.is_empty(),
            loading: chat.loading,
            submitting: chat.submitting,
            running: chat.running(),
            stopping: run.is_some_and(|r| r.stop_requested)
                || matches!(chat.resolving.as_deref(), Some("stop" | "takeover")),
            resolving: chat.resolving.is_some(),
            taking_over: chat.resolving.as_deref() == Some("takeover"),
            reconnecting: chat.reconnecting,
            wake_state,
            can_release: self.bridge.controller.can_release(),
            pending_request_id: chat.pending.as_ref().map(|p| p.request_id.clone()),
            pending_prompt: chat
                .pending
                .as_ref()
                .filter(|_| chat.submitting)
                .map(|p| p.prompt.clone()),
            draft_override: None,
            team,
            diagnostic,
            exceptional_state,
            exceptional_code,
            controls: Vec::new(),
            commands: Vec::new(),
            waiting_approval: false,
            waiting_question: false,
            engine: None,
            reference_previews: Vec::new(),
        }
    }

    fn read_display(
        &self,
        _session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        self.bridge.refresh_display();
        Ok(self.bridge.display.read(after_revision))
    }

    fn subscribe_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) -> Option<Box<dyn FnOnce() + Send>> {
        let id = self.bridge.next_listener.fetch_add(1, Ordering::SeqCst);
        self.bridge.listeners.lock().unwrap().push((id, wake));
        let listeners = self.bridge.listeners.clone();
        Some(Box::new(move || {
            listeners.lock().unwrap().retain(|(k, _)| *k != id);
        }))
    }

    fn has_live_compute(&self) -> bool {
        self.bridge.controller.hub().has_workbench()
    }

    fn project_id(&self) -> Option<String> {
        Some(self.bridge.controller.hub().project().to_owned())
    }

    fn sync_draft(&self, draft: &str, _mentions: &[crate::agent::contract::dto::PromptMention]) {
        self.bridge.controller.set_draft(draft.to_owned());
    }

    fn retry(&self) -> Result<(), SessionPortError> {
        self.bridge.controller.retry();
        Ok(())
    }
}

/// Cloud implementation of Channel 1 (`AgentSessionPort`) backed by PuppyOne
/// Cloud's durable HTTP/SSE Agent API.
#[derive(Clone)]
pub struct CloudAgentSessionPort {
    client: Client,
    agent_id: Option<String>,
    sessions: Arc<RunSessions>,
}

impl CloudAgentSessionPort {
    pub fn new(client: Client, agent_id: Option<String>) -> Self {
        Self {
            client,
            agent_id,
            sessions: Arc::new(RunSessions::new(None)),
        }
    }

    #[allow(dead_code)]
    pub fn client(&self) -> &Client {
        &self.client
    }
}

impl AgentSessionPort for CloudAgentSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        MachineCapabilities::cloud_hosted()
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        let mut sessions = Vec::new();
        if let Some(agent_id) = self.agent_id.as_deref() {
            sessions.extend(self.client.sessions(agent_id).map_err(map_cloud_error)?);
        } else {
            let discovered = self.client.project_agents().unwrap_or_default();
            for agent_id in discovered {
                if let Ok(rows) = self.client.sessions(&agent_id) {
                    sessions.extend(rows);
                }
            }
            if sessions.is_empty() {
                match self.client.project_sessions() {
                    Ok(rows) => sessions.extend(rows),
                    Err(e) if matches!(e.status, Some(400 | 404 | 405 | 422)) => {}
                    Err(e) => return Err(map_cloud_error(e)),
                }
            }
        }
        sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        if limit > 0 {
            sessions.truncate(limit);
        }
        Ok(sessions.into_iter().map(map_session).collect())
    }

    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        let runs = self.client.runs(session_id).map_err(map_cloud_error)?;
        Ok(runs.into_iter().map(map_run).collect())
    }

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        let caps = self.capabilities();
        turn.validate_for(&caps)?;

        let prompt = turn.prompt_text();
        let attachments: Vec<CloudAttachment> = turn
            .image_attachments()
            .into_iter()
            .map(|att| CloudAttachment {
                kind: "image".into(),
                name: att.name.clone(),
                mime_type: att.mime_type.clone(),
                data_base64: att.data_base64.clone(),
            })
            .collect();
        let session_visibility = turn.visibility.map(|v| v.as_str().to_owned());
        let submission = Submission {
            request_id: turn.request_id,
            prompt: if prompt.trim().is_empty() && !attachments.is_empty() {
                "Inspect the attached image(s).".into()
            } else {
                prompt
            },
            session_id: turn.session_id,
            agent_id: self.agent_id.clone(),
            session_visibility,
            attachments,
        };
        let run = map_run(self.client.submit(&submission).map_err(map_cloud_error)?);
        self.sessions.track(&run);
        Ok(run)
    }

    fn receipt(&self, request_id: &str) -> Result<Option<DurableRun>, SessionPortError> {
        match self.client.receipt(request_id) {
            Ok(run) => Ok(Some(map_run(run))),
            Err(err) if err.status == Some(404) => Ok(None),
            Err(err) => Err(map_cloud_error(err)),
        }
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        let cancel = Cancellation::default();
        let raw = self
            .client
            .events(run_id, after_seq, &cancel)
            .map_err(map_cloud_error)?;
        Ok(raw
            .into_iter()
            .filter_map(|event| map_event(run_id, event))
            .collect())
    }

    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        match action {
            SessionControlAction::Stop => {
                let run = map_run(self.client.stop(run_id).map_err(map_cloud_error)?);
                self.sessions.track(&run);
                Ok(run)
            }
            SessionControlAction::ResolveApproval {
                call_id,
                decision_id,
                allow,
                ..
            } => {
                let run = map_run(
                    self.client
                        .approve(run_id, &call_id, &decision_id, allow)
                        .map_err(map_cloud_error)?,
                );
                self.sessions.track(&run);
                Ok(run)
            }
            SessionControlAction::SetVisibility { visibility } => {
                let updated = self
                    .client
                    .set_session_visibility(run_id, visibility.as_str())
                    .map_err(map_cloud_error)?;
                Ok(DurableRun {
                    session_id: updated.id,
                    visibility: SessionVisibility::from_wire(updated.visibility.as_deref()),
                    ..DurableRun::default()
                })
            }
            SessionControlAction::Takeover => {
                let updated = self
                    .client
                    .takeover_session(run_id)
                    .map_err(map_cloud_error)?;
                Ok(DurableRun {
                    session_id: updated.id,
                    visibility: SessionVisibility::from_wire(updated.visibility.as_deref()),
                    sender_id: updated.owner_user_id,
                    sender_name: updated.owner_name,
                    ..DurableRun::default()
                })
            }
            SessionControlAction::Steer { .. }
            | SessionControlAction::AnswerQuestion { .. }
            | SessionControlAction::ResolveQuestion { .. }
            | SessionControlAction::SetControls { .. }
            | SessionControlAction::Retry => {
                Err(SessionPortError::unsupported(
                    "Cloud hosted runs do not support live steer or interactive question answers yet.",
                ))
            }
        }
    }

    fn status(&self, session_id: Option<&str>) -> SessionStatus {
        self.sessions.status(session_id)
    }

    fn read_display(
        &self,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        self.sessions.read_display(self, session_id, after_revision)
    }
}

pub(super) fn map_session(session: CloudSession) -> SessionSummary {
    SessionSummary {
        id: session.id,
        title: session.title,
        provider_id: Some("cloud-pi".into()),
        visibility: SessionVisibility::from_wire(session.visibility.as_deref()),
        owner_user_id: session.owner_user_id,
        owner_name: session.owner_name,
        updated_at: session.updated_at,
    }
}

pub(crate) fn map_run(run: CloudRun) -> DurableRun {
    DurableRun {
        id: run.id,
        session_id: run.session_id,
        request_id: run.request_id,
        provider_id: Some("cloud-pi".into()),
        prompt: run.prompt,
        attachments: Vec::new(),
        state: DurableRunState::from_wire(&run.state),
        sequence: run.sequence,
        stop_requested: run.stop_requested,
        assistant_text: run.snapshot.text.unwrap_or_default(),
        error_code: run.snapshot.code,
        tools: run
            .tools
            .unwrap_or_default()
            .into_iter()
            .map(map_tool)
            .collect(),
        questions: Vec::new(),
        artifacts: Vec::new(),
        sender_id: run.user_id,
        sender_name: run.sender_name,
        visibility: SessionVisibility::from_wire(run.session_visibility.as_deref()),
        created_at: run.created_at,
        updated_at: run.updated_at,
    }
}

fn map_tool(tool: CloudTool) -> DurableToolCall {
    let mut output_parts = Vec::new();
    let mut media = Vec::new();
    let mut is_error = false;
    if let Some(result) = tool.result {
        is_error = result.is_error;
        for part in result.content {
            match part["type"].as_str() {
                Some("text") => {
                    if let Some(t) = part["text"].as_str() {
                        output_parts.push(t.to_owned());
                    }
                }
                Some("image") => {
                    if let Some(raw) = part["data"]
                        .as_str()
                        .or_else(|| part["dataBase64"].as_str())
                        .or_else(|| part["data_base64"].as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        let (inferred, data_base64) = if let Some(rest) = raw.strip_prefix("data:")
                            && let Some((mime, body)) = rest.split_once(";base64,")
                        {
                            (Some(mime), body.trim())
                        } else {
                            (None, raw)
                        };
                        let mime_type = part["mimeType"]
                            .as_str()
                            .or_else(|| part["mime_type"].as_str())
                            .or(inferred)
                            .unwrap_or("image/png")
                            .to_owned();
                        media.push(ActivityMedia {
                            mime_type,
                            data_base64: data_base64.to_owned(),
                            alt: part["alt"].as_str().map(str::to_owned),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    DurableToolCall {
        call_id: tool.call_id,
        name: tool.name,
        input: tool.input,
        state: tool.state,
        output_text: output_parts.join("\n"),
        media,
        is_error,
    }
}

fn map_event(run_id: &str, event: CloudEvent) -> Option<RunEvent> {
    let kind = match event.event.as_str() {
        "text" => {
            let delta = event.data["delta"]
                .as_str()
                .or_else(|| event.data["text"].as_str())
                .unwrap_or_default()
                .to_owned();
            RunEventKind::TextDelta { delta }
        }
        "reset" => {
            let run: CloudRun = serde_json::from_value(event.data).ok()?;
            RunEventKind::Reset {
                run: Box::new(map_run(run)),
            }
        }
        "terminal" => {
            let run: CloudRun = serde_json::from_value(event.data).ok()?;
            RunEventKind::Terminal {
                run: Box::new(map_run(run)),
            }
        }
        "state" => {
            let state =
                DurableRunState::from_wire(event.data["state"].as_str().unwrap_or("running"));
            let error_code = event.data["code"].as_str().map(str::to_owned);
            RunEventKind::StateChanged { state, error_code }
        }
        "tool_start" | "tool_end" | "tool" => {
            let tool: CloudTool = serde_json::from_value(event.data).ok()?;
            let mapped = map_tool(tool);
            if event.event == "tool_start" {
                RunEventKind::ToolStarted { tool: mapped }
            } else {
                RunEventKind::ToolCompleted { tool: mapped }
            }
        }
        _ => return None,
    };
    Some(RunEvent {
        run_id: run_id.to_owned(),
        seq: event.id,
        kind,
    })
}

fn map_cloud_error(err: CloudError) -> SessionPortError {
    if err.unknown {
        return SessionPortError::outcome_unknown(err.message);
    }
    let code = match err.status {
        Some(401) => SessionPortErrorCode::Unauthorized,
        Some(403) => SessionPortErrorCode::PermissionDenied,
        Some(404) => SessionPortErrorCode::NotFound,
        Some(409) => SessionPortErrorCode::Conflict,
        Some(413) => SessionPortErrorCode::PayloadTooLarge,
        Some(400 | 422) => SessionPortErrorCode::InvalidInput,
        Some(500..=599) | None => SessionPortErrorCode::Unavailable,
        _ => SessionPortErrorCode::Internal,
    };
    SessionPortError::new(
        code,
        err.message,
        matches!(err.status, None | Some(500..=599)),
    )
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::agent::contract::session_port::{
        AttachmentKind, InlineAttachment, InputPart, MachineKind,
    };
    use crate::cloud::auth::model::ApiRequest;
    use crate::workspace::cloud::agent::Transport;
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};

    struct FakeCloudTransport {
        seen_bodies: Mutex<Vec<Value>>,
        reply_run: Value,
        events: Vec<CloudEvent>,
    }

    impl Transport for FakeCloudTransport {
        fn request(&self, req: ApiRequest) -> crate::workspace::cloud::agent::Result<Value> {
            if let Some(body) = req.body {
                self.seen_bodies.lock().unwrap().push(body);
            }
            if req.path.ends_with("/runs") && req.method == reqwest::Method::GET {
                return Ok(json!({ "data": [self.reply_run.clone()] }));
            }
            Ok(json!({ "data": self.reply_run.clone() }))
        }
        fn events(
            &self,
            _: &str,
            after: u64,
            _: &Cancellation,
        ) -> crate::workspace::cloud::agent::Result<Vec<CloudEvent>> {
            Ok(self
                .events
                .iter()
                .filter(|e| e.id > after)
                .cloned()
                .collect())
        }
    }

    fn sample_cloud_run() -> Value {
        json!({
            "id": "run-100",
            "project_id": "proj-1",
            "workbench_id": "wb-1",
            "agent_id": "agent-1",
            "session_id": "sess-1",
            "request_id": "req-100",
            "prompt": "Describe this",
            "state": "succeeded",
            "sequence": 3,
            "stop_requested": false,
            "snapshot": { "text": "It is a dashboard." },
            "tools": [{
                "call_id": "c1",
                "name": "browser_screenshot",
                "input": { "url": "http://localhost:3000" },
                "state": "completed",
                "result": {
                    "content": [
                        { "type": "text", "text": "Captured" },
                        { "type": "image", "mimeType": "image/png", "data": "iVBORw0KGgo=" }
                    ],
                    "isError": false
                }
            }],
            "created_at": "2026-12-05T00:00:00Z",
            "updated_at": "2026-12-05T00:00:01Z"
        })
    }

    #[test]
    fn cloud_session_port_submits_multimodal_images_and_maps_tool_media() {
        let transport = Arc::new(FakeCloudTransport {
            seen_bodies: Mutex::default(),
            reply_run: sample_cloud_run(),
            events: vec![CloudEvent {
                id: 1,
                event: "text".into(),
                data: json!({ "delta": "Hello!" }),
            }],
        });
        let client = Client::new(transport.clone(), "proj-1".into(), "wb-1".into());
        let port = CloudAgentSessionPort::new(client, Some("agent-1".into()));

        let caps = port.capabilities();
        assert_eq!(caps.machine_kind, MachineKind::Cloud);
        assert!(caps.attachments.images);
        assert!(!caps.attachments.files);

        let submitted = port
            .submit(SubmitTurn {
                request_id: "req-100".into(),
                parts: vec![
                    InputPart::Text {
                        text: "Describe this".into(),
                    },
                    InputPart::Attachment(InlineAttachment {
                        kind: AttachmentKind::Image,
                        name: "shot.png".into(),
                        mime_type: "image/png".into(),
                        data_base64: "iVBORw0KGgo=".into(),
                    }),
                ],
                ..Default::default()
            })
            .expect("submit multimodal turn");
        assert_eq!(submitted.id, "run-100");
        assert_eq!(submitted.tools.len(), 1);
        assert_eq!(submitted.tools[0].media.len(), 1);
        assert_eq!(submitted.tools[0].media[0].mime_type, "image/png");

        let sent = &transport.seen_bodies.lock().unwrap()[0];
        assert_eq!(sent["attachments"][0]["kind"], "image");
        assert_eq!(sent["attachments"][0]["mime_type"], "image/png");
        assert_eq!(sent["attachments"][0]["data_base64"], "iVBORw0KGgo=");

        let events = port.poll_events("run-100", 0).expect("poll events");
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0].kind,
            RunEventKind::TextDelta {
                delta: "Hello!".into()
            }
        );
    }

    #[test]
    fn cloud_session_port_rejects_raw_file_attachment_via_capability_contract() {
        let transport = Arc::new(FakeCloudTransport {
            seen_bodies: Mutex::default(),
            reply_run: sample_cloud_run(),
            events: Vec::new(),
        });
        let client = Client::new(transport, "proj-1".into(), "wb-1".into());
        let port = CloudAgentSessionPort::new(client, Some("agent-1".into()));

        let err = port
            .submit(SubmitTurn {
                request_id: "req-bad".into(),
                parts: vec![InputPart::Attachment(InlineAttachment {
                    kind: AttachmentKind::File,
                    name: "archive.zip".into(),
                    mime_type: "application/zip".into(),
                    data_base64: "UEsDBAo=".into(),
                })],
                ..Default::default()
            })
            .unwrap_err();
        assert_eq!(err.code, SessionPortErrorCode::Unsupported);

        let steer_err = port
            .control(
                "run-100",
                SessionControlAction::Steer {
                    text: "pivot".into(),
                },
            )
            .unwrap_err();
        assert_eq!(steer_err.code, SessionPortErrorCode::Unsupported);
    }
}
