//! Cloud Channel 1 adapter implementing the unified [`AgentSessionPort`]
//! contract over [`crate::workspace::cloud::agent::Client`].
#![allow(dead_code)]
use crate::agent::contract::dto::ActivityMedia;
use crate::agent::contract::session_port::{
    AgentSessionPort, DurableRun, DurableRunState, DurableToolCall, MachineCapabilities, RunEvent,
    RunEventKind, SessionControlAction, SessionPortError, SessionPortErrorCode, SessionSummary,
    SessionVisibility, SubmitTurn,
};
use crate::cloud::auth::Cancellation;
use crate::workspace::cloud::agent::{
    Client, CloudAttachment, Error as CloudError, Event as CloudEvent, Run as CloudRun,
    Session as CloudSession, Submission, Tool as CloudTool,
};

/// Cloud implementation of Channel 1 (`AgentSessionPort`) backed by PuppyOne
/// Cloud's durable HTTP/SSE Agent API.
#[derive(Clone)]
pub struct CloudAgentSessionPort {
    client: Client,
    agent_id: Option<String>,
}

impl CloudAgentSessionPort {
    pub fn new(client: Client, agent_id: Option<String>) -> Self {
        Self { client, agent_id }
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
            for agent_id in self.client.project_agents().map_err(map_cloud_error)? {
                if let Ok(rows) = self.client.sessions(&agent_id) {
                    sessions.extend(rows);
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
        let run = self.client.submit(&submission).map_err(map_cloud_error)?;
        Ok(map_run(run))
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
                let run = self.client.stop(run_id).map_err(map_cloud_error)?;
                Ok(map_run(run))
            }
            SessionControlAction::ResolveApproval {
                call_id,
                decision_id,
                allow,
            } => {
                let run = self
                    .client
                    .approve(run_id, &call_id, &decision_id, allow)
                    .map_err(map_cloud_error)?;
                Ok(map_run(run))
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
}

fn map_session(session: CloudSession) -> SessionSummary {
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
mod tests {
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
