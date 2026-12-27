//! Channel 1 golden contract (`contracts/host-agent-session-v2.json`).
//!
//! The Cloud backend speaks Channel 1 to a cloud computer's Server from Python
//! (`src/platform/hosts/agent_client.py`), so the wire shapes cannot be
//! shared as Rust types. This module writes one canonical example of every
//! request and reply from the Server's own types, pins the file's digest, and
//! checks that every example decodes back to itself. The Cloud keeps a
//! byte-identical copy and checks its client against the same examples
//! (`tests/platform/hosts/contract/test_agent_session_protocol.py`).
//!
//! After a deliberate wire change, regenerate and re-pin:
//! `PUPPYONE_WRITE_AGENT_SESSION_CONTRACT=1 cargo test -p po-client agent_session::contract`,
//! then copy the file to `puppyone-cloud/contracts/` and update both pins.
use super::local_socket::LOCAL_CHANNEL1_SOCKET;
use super::protocol::{
    AGENT_SESSION_PROTOCOL_VERSION, AGENT_SESSION_SUBSYSTEM, AGENT_SESSION_V1_OPS,
    AGENT_SESSION_V2_OPS, AgentSessionRequest, AgentSessionResponse, MAX_AGENT_SESSION_LINE_BYTES,
    MAX_SESSION_REQUESTS_IN_FLIGHT, WirePush, WireRequest, WireResponse,
};
use crate::agent::contract::dto::{
    ActivityMedia, DraftReference, EntryType, Question, QuestionPrompt, ReferenceKind,
    ReferenceStatus,
};
use crate::agent::contract::session_port::{
    ArtifactKind, ArtifactSource, AttachmentKind, BackgroundProcessInfo, BackgroundProcessOutput,
    BackgroundProcessState, DurableRun, DurableRunState, DurableToolCall, ServerManagedComputeInfo,
    ServerModelConnectionInfo, InlineAttachment, InputPart, MachineCapabilities,
    ModelConnectionsRead, ProviderAccountStatus, ProviderBillingMode, ProviderCapability,
    QuestionAnswerEntry, RunArtifact, RunEvent, RunEventKind, SessionControlAction,
    SessionPortError, SessionPortErrorCode, SessionSummary, SessionVisibility, StageReferenceInput,
    SubmitTurn,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

/// Repository-relative location of the pinned contract.
const CONTRACT_FILE: &str = "contracts/host-agent-session-v2.json";
/// SHA-256 of the pinned contract; the Cloud's copy pins the same digest.
const PINNED_SHA256: &str = "9d6e3bba63bddfe376ba213c96bfc575bca35bcf9b6112aaf6fad1739f81b479";
const WRITE_ENV: &str = "PUPPYONE_WRITE_AGENT_SESSION_CONTRACT";

const RUN_STATES: [DurableRunState; 9] = [
    DurableRunState::Queued,
    DurableRunState::Running,
    DurableRunState::WaitingApproval,
    DurableRunState::Publishing,
    DurableRunState::Succeeded,
    DurableRunState::Stopped,
    DurableRunState::Failed,
    DurableRunState::Conflict,
    DurableRunState::OutcomeUnknown,
];

const ERROR_CODES: [SessionPortErrorCode; 11] = [
    SessionPortErrorCode::InvalidInput,
    SessionPortErrorCode::PayloadTooLarge,
    SessionPortErrorCode::Unauthorized,
    SessionPortErrorCode::PermissionDenied,
    SessionPortErrorCode::NotFound,
    SessionPortErrorCode::Conflict,
    SessionPortErrorCode::Unsupported,
    SessionPortErrorCode::AppNotRunning,
    SessionPortErrorCode::Unavailable,
    SessionPortErrorCode::OutcomeUnknown,
    SessionPortErrorCode::Internal,
];

/// A new variant fails to compile here until it joins [`RUN_STATES`].
fn _every_run_state(state: DurableRunState) {
    match state {
        DurableRunState::Queued
        | DurableRunState::Running
        | DurableRunState::WaitingApproval
        | DurableRunState::Publishing
        | DurableRunState::Succeeded
        | DurableRunState::Stopped
        | DurableRunState::Failed
        | DurableRunState::Conflict
        | DurableRunState::OutcomeUnknown => {}
    }
}

/// A new variant fails to compile here until it joins [`ERROR_CODES`].
fn _every_error_code(code: SessionPortErrorCode) {
    match code {
        SessionPortErrorCode::InvalidInput
        | SessionPortErrorCode::PayloadTooLarge
        | SessionPortErrorCode::Unauthorized
        | SessionPortErrorCode::PermissionDenied
        | SessionPortErrorCode::NotFound
        | SessionPortErrorCode::Conflict
        | SessionPortErrorCode::Unsupported
        | SessionPortErrorCode::AppNotRunning
        | SessionPortErrorCode::Unavailable
        | SessionPortErrorCode::OutcomeUnknown
        | SessionPortErrorCode::Internal => {}
    }
}

fn control_action_name(action: &SessionControlAction) -> &'static str {
    match action {
        SessionControlAction::Stop => "stop",
        SessionControlAction::ResolveApproval { .. } => "resolve_approval",
        SessionControlAction::Steer { .. } => "steer",
        SessionControlAction::AnswerQuestion { .. } => "answer_question",
        SessionControlAction::ResolveQuestion { .. } => "resolve_question",
        SessionControlAction::SetControls { .. } => "set_controls",
        SessionControlAction::SetVisibility { .. } => "set_visibility",
        SessionControlAction::Takeover => "takeover",
        SessionControlAction::Retry => "retry",
    }
}
const CONTROL_ACTIONS: [&str; 9] = [
    "stop",
    "resolve_approval",
    "steer",
    "answer_question",
    "resolve_question",
    "set_controls",
    "set_visibility",
    "takeover",
    "retry",
];

fn response_kind_name(response: &AgentSessionResponse) -> &'static str {
    match response {
        AgentSessionResponse::Projects { .. } => "projects",
        AgentSessionResponse::LocalDirectory { .. } => "local_directory",
        AgentSessionResponse::ChatComputer { .. } => "chat_computer",
        AgentSessionResponse::ChatComputers { .. } => "chat_computers",
        AgentSessionResponse::Capabilities { .. } => "capabilities",
        AgentSessionResponse::Sessions { .. } => "sessions",
        AgentSessionResponse::Runs { .. } => "runs",
        AgentSessionResponse::Run { .. } => "run",
        AgentSessionResponse::Receipt { .. } => "receipt",
        AgentSessionResponse::Events { .. } => "events",
        AgentSessionResponse::Session { .. } => "session",
        AgentSessionResponse::SessionArchived { .. } => "session_archived",
        AgentSessionResponse::SessionDeleted { .. } => "session_deleted",
        AgentSessionResponse::SessionCompacted { .. } => "session_compacted",
        AgentSessionResponse::References { .. } => "references",
        AgentSessionResponse::Revoked { .. } => "revoked",
        AgentSessionResponse::ModelConnections { .. } => "model_connections",
        AgentSessionResponse::Account { .. } => "account",
        AgentSessionResponse::BackgroundProcesses { .. } => "background_processes",
        AgentSessionResponse::BackgroundProcessOutput { .. } => "background_process_output",
        AgentSessionResponse::BackgroundProcess { .. } => "background_process",
        AgentSessionResponse::Subscribed { .. } => "subscribed",
        AgentSessionResponse::Unsubscribed { .. } => "unsubscribed",
    }
}
const RESPONSE_KINDS: [&str; 19] = [
    "capabilities",
    "sessions",
    "runs",
    "run",
    "receipt",
    "events",
    "session",
    "session_archived",
    "session_deleted",
    "session_compacted",
    "references",
    "revoked",
    "model_connections",
    "account",
    "background_processes",
    "background_process_output",
    "background_process",
    "subscribed",
    "unsubscribed",
];

fn event_kind_name(kind: &RunEventKind) -> &'static str {
    match kind {
        RunEventKind::TextDelta { .. } => "text_delta",
        RunEventKind::ToolStarted { .. } => "tool_started",
        RunEventKind::ToolUpdated { .. } => "tool_updated",
        RunEventKind::ToolCompleted { .. } => "tool_completed",
        RunEventKind::QuestionsUpdated { .. } => "questions_updated",
        RunEventKind::ArtifactPublished { .. } => "artifact_published",
        RunEventKind::StateChanged { .. } => "state_changed",
        RunEventKind::Reset { .. } => "reset",
        RunEventKind::Terminal { .. } => "terminal",
    }
}
const EVENT_KINDS: [&str; 9] = [
    "text_delta",
    "tool_started",
    "tool_updated",
    "tool_completed",
    "questions_updated",
    "artifact_published",
    "state_changed",
    "reset",
    "terminal",
];

fn push_kind_name(push: &WirePush) -> &'static str {
    match push {
        WirePush::ProjectDirectoryChanged => "project_directory_changed",
        WirePush::AgentCatalogChanged => "agent_catalog_changed",
        WirePush::RunEvents { .. } => "run_events",
        WirePush::SubscriptionClosed { .. } => "subscription_closed",
    }
}
const PUSH_KINDS: [&str; 3] = ["run_events", "subscription_closed", "agent_catalog_changed"];

fn wire_name<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .expect("unit variant serializes as a string")
}

// --- Canonical sample values -------------------------------------------------

const RUN_ID: &str = "run-1";
const SESSION_ID: &str = "sess-1";
const REQUEST_ID: &str = "req-1";
const PROVIDER_ID: &str = "puppyone-agent";
const PROMPT: &str = "Summarise the notes";
const IMAGE_BASE64: &str = "iVBORw0KGgo=";

fn image_attachment() -> InlineAttachment {
    InlineAttachment {
        kind: AttachmentKind::Image,
        name: "shot.png".into(),
        mime_type: "image/png".into(),
        data_base64: IMAGE_BASE64.into(),
    }
}

fn tool(state: &str, output: &str, media: bool) -> DurableToolCall {
    DurableToolCall {
        call_id: "call-1".into(),
        name: "bash".into(),
        input: json!({ "command": "ls" }),
        state: state.into(),
        output_text: output.into(),
        media: if media {
            vec![ActivityMedia {
                mime_type: "image/png".into(),
                data_base64: IMAGE_BASE64.into(),
                alt: None,
            }]
        } else {
            Vec::new()
        },
        is_error: false,
        text_offset: None,
        origin: None,
    }
}

fn question() -> Question {
    Question {
        request_id: "q-1".into(),
        turn_id: "turn-1".into(),
        questions: vec![QuestionPrompt {
            header: "Colour".into(),
            question: "Which colour should the chart use?".into(),
            ..QuestionPrompt::default()
        }],
        sequence: 1,
        ..Question::default()
    }
}

fn artifact() -> RunArtifact {
    RunArtifact {
        id: "art-1".into(),
        kind: ArtifactKind::Html,
        title: Some("Report".into()),
        source: ArtifactSource::WorkspacePath {
            relative_path: "report.html".into(),
        },
        preview_png_base64: None,
        created_by_tool: Some("write".into()),
        content_revision: Some("120:1765443600000".into()),
    }
}

/// The receipt `submit` and `control` answer with: admitted, nothing yet.
fn queued_run() -> DurableRun {
    DurableRun {
        id: RUN_ID.into(),
        session_id: SESSION_ID.into(),
        request_id: REQUEST_ID.into(),
        provider_id: Some(PROVIDER_ID.into()),
        prompt: PROMPT.into(),
        attachments: vec![image_attachment()],
        state: DurableRunState::Queued,
        sequence: 0,
        visibility: SessionVisibility::Private,
        created_at: "2026-12-11T09:00:00Z".into(),
        updated_at: "2026-12-11T09:00:00Z".into(),
        ..DurableRun::default()
    }
}

/// A finished run as `get_runs`, `receipt`, `reset` and `terminal` carry it.
fn succeeded_run() -> DurableRun {
    DurableRun {
        state: DurableRunState::Succeeded,
        sequence: 9,
        assistant_text: "Here is the summary.".into(),
        tools: vec![tool("completed", "notes.md\n", true)],
        artifacts: vec![artifact()],
        sender_id: Some("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into()),
        sender_name: Some("Alice".into()),
        updated_at: "2026-12-11T09:00:05Z".into(),
        ..queued_run()
    }
}

fn event(seq: u64, kind: RunEventKind) -> RunEvent {
    RunEvent {
        run_id: RUN_ID.into(),
        seq,
        kind,
    }
}

/// One turn from admission to success, touching every incremental event kind.
fn streamed_events() -> Vec<RunEvent> {
    vec![
        event(
            1,
            RunEventKind::StateChanged {
                state: DurableRunState::Running,
                error_code: None,
                error_message: None,
            },
        ),
        event(
            2,
            RunEventKind::TextDelta {
                delta: "Here is ".into(),
            },
        ),
        event(
            3,
            RunEventKind::ToolStarted {
                tool: tool("waiting", "", false),
            },
        ),
        event(
            4,
            RunEventKind::ToolUpdated {
                tool: tool("executing", "", false),
            },
        ),
        event(
            5,
            RunEventKind::ToolCompleted {
                tool: tool("completed", "notes.md\n", true),
            },
        ),
        event(
            6,
            RunEventKind::QuestionsUpdated {
                questions: vec![question()],
            },
        ),
        event(
            7,
            RunEventKind::ArtifactPublished {
                artifact: artifact(),
            },
        ),
        event(
            8,
            RunEventKind::TextDelta {
                delta: "the summary.".into(),
            },
        ),
        event(
            9,
            RunEventKind::StateChanged {
                state: DurableRunState::Succeeded,
                error_code: None,
                error_message: None,
            },
        ),
    ]
}

fn session_summary() -> SessionSummary {
    SessionSummary {
        id: SESSION_ID.into(),
        title: Some("Weekly report".into()),
        provider_id: Some(PROVIDER_ID.into()),
        visibility: SessionVisibility::Private,
        updated_at: "2026-12-11T09:00:05Z".into(),
        ..SessionSummary::default()
    }
}

fn capabilities() -> MachineCapabilities {
    let mut caps = MachineCapabilities::cloud_computer(vec![ProviderCapability {
        id: PROVIDER_ID.into(),
        display_name: "PuppyOne Agent".into(),
        models: vec!["gpt-5.1".into()],
        billing: ProviderBillingMode::ManagedBilled,
        ..ProviderCapability::default()
    }]);
    caps.protocol_version = AGENT_SESSION_PROTOCOL_VERSION;
    caps.supported_ops = AGENT_SESSION_V2_OPS
        .iter()
        .map(|op| (*op).to_owned())
        .collect();
    caps
}

fn background_process(state: BackgroundProcessState) -> BackgroundProcessInfo {
    BackgroundProcessInfo {
        id: "proc-1".into(),
        session_id: Some(SESSION_ID.into()),
        kind: Some("shell".into()),
        command: "npm run dev".into(),
        pid: Some(4242),
        state,
        exit_code: None,
        rss_bytes: Some(52_428_800),
        started_at: "2026-12-11T09:00:01Z".into(),
        updated_at: None,
    }
}

fn reference() -> DraftReference {
    DraftReference {
        id: "ref-1".into(),
        kind: ReferenceKind::WorkspaceEntry,
        entry_type: Some(EntryType::File),
        relative_path: Some("notes.md".into()),
        display_name: "notes.md".into(),
        mime: Some("text/markdown".into()),
        size: Some(120.0),
        status: ReferenceStatus::Ready,
        ..DraftReference::default()
    }
}

// --- Canonical requests and replies -----------------------------------------

fn requests() -> Vec<(&'static str, AgentSessionRequest)> {
    let control = |action| AgentSessionRequest::Control {
        run_id: RUN_ID.into(),
        action,
    };
    vec![
        (
            "capabilities",
            AgentSessionRequest::Capabilities {
                catalog: None,
                runtime_id: None,
                refresh: false,
            },
        ),
        (
            "list_sessions",
            AgentSessionRequest::ListSessions {
                limit: 50,
                include_archived: false,
            },
        ),
        (
            "get_runs",
            AgentSessionRequest::GetRuns {
                session_id: SESSION_ID.into(),
            },
        ),
        (
            "submit",
            AgentSessionRequest::Submit {
                turn: SubmitTurn {
                    request_id: REQUEST_ID.into(),
                    session_id: Some(SESSION_ID.into()),
                    provider_id: Some(PROVIDER_ID.into()),
                    model_id: Some("gpt-5.1".into()),
                    effort: Some("high".into()),
                    parts: vec![
                        InputPart::Text {
                            text: PROMPT.into(),
                        },
                        InputPart::Attachment(image_attachment()),
                    ],
                    ..SubmitTurn::default()
                },
            },
        ),
        (
            "receipt",
            AgentSessionRequest::Receipt {
                request_id: REQUEST_ID.into(),
            },
        ),
        (
            "poll_events",
            AgentSessionRequest::PollEvents {
                run_id: RUN_ID.into(),
                after_seq: 3,
            },
        ),
        ("control_stop", control(SessionControlAction::Stop)),
        (
            "control_resolve_approval",
            control(SessionControlAction::ResolveApproval {
                call_id: "call-1".into(),
                decision_id: "dec-1".into(),
                allow: true,
                decision: Some("accept".into()),
            }),
        ),
        (
            "control_steer",
            control(SessionControlAction::Steer {
                text: "Use the newer file".into(),
            }),
        ),
        (
            "control_answer_question",
            control(SessionControlAction::AnswerQuestion {
                request_id: "q-1".into(),
                answer: "Blue".into(),
            }),
        ),
        (
            "control_resolve_question",
            control(SessionControlAction::ResolveQuestion {
                request_id: "q-1".into(),
                answers: vec![QuestionAnswerEntry {
                    question_id: "q-1-0".into(),
                    answers: vec!["Blue".into()],
                }],
                rejected: false,
            }),
        ),
        (
            "control_set_controls",
            control(SessionControlAction::SetControls {
                model: Some("gpt-5.1".into()),
                effort: Some("medium".into()),
                mode: None,
            }),
        ),
        (
            "control_set_visibility",
            control(SessionControlAction::SetVisibility {
                visibility: SessionVisibility::Private,
            }),
        ),
        ("control_takeover", control(SessionControlAction::Takeover)),
        ("control_retry", control(SessionControlAction::Retry)),
        (
            "fork_session",
            AgentSessionRequest::ForkSession {
                session_id: SESSION_ID.into(),
                message_id: Some("msg-3".into()),
            },
        ),
        (
            "rename_session",
            AgentSessionRequest::RenameSession {
                session_id: SESSION_ID.into(),
                title: "Release notes".into(),
            },
        ),
        (
            "archive_session",
            AgentSessionRequest::ArchiveSession {
                session_id: SESSION_ID.into(),
                archived: true,
                archive_native: false,
            },
        ),
        (
            "delete_session",
            AgentSessionRequest::DeleteSession {
                session_id: SESSION_ID.into(),
                delete_native: false,
            },
        ),
        (
            "compact_session",
            AgentSessionRequest::CompactSession {
                session_id: SESSION_ID.into(),
            },
        ),
        (
            "stage_references",
            AgentSessionRequest::StageReferences {
                epoch: "epoch-1".into(),
                files: vec![StageReferenceInput {
                    name: "shot.png".into(),
                    mime_type: "image/png".into(),
                    path: None,
                    data_base64: Some(IMAGE_BASE64.into()),
                }],
            },
        ),
        (
            "revoke_references",
            AgentSessionRequest::RevokeReferences {
                tokens: vec!["grant-1".into()],
            },
        ),
        (
            "resolve_workspace_references",
            AgentSessionRequest::ResolveWorkspaceReferences {
                paths: vec!["notes.md".into()],
            },
        ),
        (
            "list_model_connections",
            AgentSessionRequest::ListModelConnections { refresh: false },
        ),
        (
            "read_account",
            AgentSessionRequest::ReadAccount {
                runtime_id: Some("codex".into()),
                refresh: false,
            },
        ),
        (
            "list_background_processes",
            AgentSessionRequest::ListBackgroundProcesses {
                session_id: Some(SESSION_ID.into()),
            },
        ),
        (
            "read_background_process_output",
            AgentSessionRequest::ReadBackgroundProcessOutput {
                process_id: "proc-1".into(),
                offset: 0,
                max_bytes: 65_536,
            },
        ),
        (
            "stop_background_process",
            AgentSessionRequest::StopBackgroundProcess {
                process_id: "proc-1".into(),
                force: false,
            },
        ),
        (
            "subscribe_events",
            AgentSessionRequest::SubscribeEvents {
                run_id: Some(RUN_ID.into()),
                session_id: None,
                after_seq: 3,
                admissions_only: false,
            },
        ),
        (
            "unsubscribe_events",
            AgentSessionRequest::UnsubscribeEvents {
                subscription_id: "sub-1".into(),
            },
        ),
    ]
}

fn responses() -> Vec<(&'static str, WireResponse)> {
    let ok = |result| WireResponse::ok(1, result);
    let terminal = succeeded_run();
    let failed = DurableRun {
        state: DurableRunState::Failed,
        sequence: 2,
        error_code: Some("provider_error".into()),
        ..queued_run()
    };
    vec![
        (
            "capabilities",
            ok(AgentSessionResponse::Capabilities {
                capabilities: capabilities(),
            }),
        ),
        (
            "sessions",
            ok(AgentSessionResponse::Sessions {
                sessions: vec![session_summary()],
            }),
        ),
        (
            "runs",
            ok(AgentSessionResponse::Runs {
                session: None, // v1 fixture: a Server before session bindings
                runs: vec![terminal.clone()],
            }),
        ),
        ("run", ok(AgentSessionResponse::Run { run: queued_run() })),
        (
            "receipt",
            ok(AgentSessionResponse::Receipt {
                run: Some(terminal.clone()),
            }),
        ),
        (
            "receipt_unknown",
            ok(AgentSessionResponse::Receipt { run: None }),
        ),
        (
            "events_stream",
            ok(AgentSessionResponse::Events {
                events: streamed_events(),
            }),
        ),
        (
            "events_failed",
            ok(AgentSessionResponse::Events {
                events: vec![event(
                    2,
                    RunEventKind::StateChanged {
                        state: DurableRunState::Failed,
                        error_code: Some("provider_error".into()),
                        error_message: None,
                    },
                )],
            }),
        ),
        (
            "events_snapshots",
            ok(AgentSessionResponse::Events {
                events: vec![
                    event(
                        2,
                        RunEventKind::Reset {
                            run: Box::new(failed),
                        },
                    ),
                    event(
                        9,
                        RunEventKind::Terminal {
                            run: Box::new(terminal),
                        },
                    ),
                ],
            }),
        ),
        (
            "session",
            ok(AgentSessionResponse::Session {
                session: session_summary(),
            }),
        ),
        (
            "session_archived",
            ok(AgentSessionResponse::SessionArchived {
                session_id: SESSION_ID.into(),
                archived: true,
            }),
        ),
        (
            "session_deleted",
            ok(AgentSessionResponse::SessionDeleted {
                session_id: SESSION_ID.into(),
                deleted: true,
                native_deleted: false,
            }),
        ),
        (
            "session_compacted",
            ok(AgentSessionResponse::SessionCompacted {
                session_id: SESSION_ID.into(),
                compacted: true,
            }),
        ),
        (
            "references",
            ok(AgentSessionResponse::References {
                references: vec![reference()],
            }),
        ),
        (
            "revoked",
            ok(AgentSessionResponse::Revoked { revoked_count: 1 }),
        ),
        (
            "model_connections",
            ok(AgentSessionResponse::ModelConnections {
                snapshot: ModelConnectionsRead {
                    revision: 3,
                    connections: vec![ServerModelConnectionInfo {
                        id: "conn-1".into(),
                        name: "OpenAI".into(),
                        driver: "openai".into(),
                        source_kind: "own_key".into(),
                        managed: false,
                        default_model_id: Some("gpt-5.1".into()),
                        models: vec!["gpt-5.1".into()],
                        catalog_status: "ready".into(),
                        ..ServerModelConnectionInfo::default()
                    }],
                    managed: ServerManagedComputeInfo {
                        payments_enabled: true,
                        signed_in: true,
                        available: true,
                        reason: "ready".into(),
                        balance_micro_usd: Some(5_000_000),
                        ..ServerManagedComputeInfo::default()
                    },
                },
            }),
        ),
        (
            "account",
            ok(AgentSessionResponse::Account {
                status: ProviderAccountStatus {
                    runtime_id: Some("codex".into()),
                    ..ProviderAccountStatus::default()
                },
            }),
        ),
        (
            "background_processes",
            ok(AgentSessionResponse::BackgroundProcesses {
                processes: vec![background_process(BackgroundProcessState::Running)],
            }),
        ),
        (
            "background_process_output",
            ok(AgentSessionResponse::BackgroundProcessOutput {
                output: BackgroundProcessOutput {
                    process_id: "proc-1".into(),
                    next_offset: 26,
                    output: "ready on http://localhost\n".into(),
                    truncated: false,
                    state: BackgroundProcessState::Running,
                    exit_code: None,
                },
            }),
        ),
        (
            "background_process",
            ok(AgentSessionResponse::BackgroundProcess {
                process: BackgroundProcessInfo {
                    exit_code: Some(0),
                    updated_at: Some("2026-12-11T09:10:00Z".into()),
                    ..background_process(BackgroundProcessState::Exited)
                },
            }),
        ),
        (
            "subscribed",
            ok(AgentSessionResponse::Subscribed {
                subscription_id: "sub-1".into(),
            }),
        ),
        (
            "unsubscribed",
            ok(AgentSessionResponse::Unsubscribed {
                subscription_id: "sub-1".into(),
                removed: true,
            }),
        ),
        (
            "error_conflict",
            WireResponse::err(
                1,
                SessionPortError::conflict("The approval was already resolved."),
            ),
        ),
        (
            "error_unsupported",
            WireResponse::err(
                1,
                SessionPortError::unsupported("Unknown Channel 1 operation: rename_session"),
            ),
        ),
        (
            "push_run_events",
            WireResponse::push(WirePush::RunEvents {
                subscription_id: "sub-1".into(),
                events: vec![event(
                    4,
                    RunEventKind::TextDelta {
                        delta: "Here is ".into(),
                    },
                )],
            }),
        ),
        (
            "push_agent_catalog_changed",
            WireResponse::push(WirePush::AgentCatalogChanged),
        ),
        (
            "push_subscription_closed",
            WireResponse::push(WirePush::SubscriptionClosed {
                subscription_id: "sub-1".into(),
                reason: Some("run_finished".into()),
            }),
        ),
    ]
}

fn document() -> Value {
    let mut request_map = Map::new();
    for (name, request) in requests() {
        let wire = WireRequest {
            id: 1,
            workspace_session: None,
            request,
        };
        request_map.insert(name.into(), serde_json::to_value(wire).unwrap());
    }
    let mut response_map = Map::new();
    for (name, response) in responses() {
        response_map.insert(name.into(), serde_json::to_value(response).unwrap());
    }
    let (active, terminal): (Vec<_>, Vec<_>) =
        RUN_STATES.iter().partition(|state| state.is_active());
    json!({
        "contract": "puppyone.host-agent-session",
        "version": AGENT_SESSION_PROTOCOL_VERSION,
        "status": "Generated from the Rust Host's own types by core/workspace/src/workspace/hosts/agent_session/contract.rs; do not edit by hand. The Cloud keeps a byte-identical copy that backend/tests/platform/hosts/contract/test_agent_session_protocol.py checks the Python client against. Both pin its SHA-256.",
        "transport": {
            "ssh_subsystem": AGENT_SESSION_SUBSYSTEM,
            "local_socket": LOCAL_CHANNEL1_SOCKET,
            "framing": "one UTF-8 JSON object per line, terminated by \\n",
            "max_line_bytes": MAX_AGENT_SESSION_LINE_BYTES,
            "max_requests_in_flight_per_channel": MAX_SESSION_REQUESTS_IN_FLIGHT,
            "request": "{id: u64 >= 1, request: {op, ...}}",
            "reply": "{id, result: {kind, ...}} or {id, error: {code, message, retryable}}",
            "push": "{id: 0, push: {type, ...}}, only after subscribe_events",
            "unknown_op": "error unsupported; the channel stays open",
            "version_negotiation": "capabilities.protocolVersion and capabilities.supportedOps; a v1 Host omits both and serves only operations.v1"
        },
        "operations": {
            "v1": AGENT_SESSION_V1_OPS,
            "v2": AGENT_SESSION_V2_OPS,
        },
        "control_actions": CONTROL_ACTIONS,
        "event_kinds": EVENT_KINDS,
        "error_codes": ERROR_CODES.iter().map(wire_name).collect::<Vec<_>>(),
        "run_states": {
            "active": active.into_iter().map(wire_name).collect::<Vec<_>>(),
            "terminal": terminal.into_iter().map(wire_name).collect::<Vec<_>>(),
        },
        "requests": request_map,
        "responses": response_map,
    })
}

fn rendered() -> String {
    let mut text = serde_json::to_string_pretty(&document()).unwrap();
    text.push('\n');
    text
}

/// The pinned contract as compiled in.
const CONTRACT: &str = include_str!("../../../../../../contracts/host-agent-session-v2.json");

/// Regenerates the pinned file (only under [`WRITE_ENV`], after a deliberate
/// wire change); the new content is compiled in on the next build.
fn write_contract(text: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(CONTRACT_FILE);
    std::fs::write(path, text).expect("contract file is writable");
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn pinned() -> Value {
    serde_json::from_str(CONTRACT).expect("contract is JSON")
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    /// The pinned file is exactly what the Server's types produce today.
    #[test]
    fn the_contract_file_is_what_the_server_types_produce() {
        let generated = rendered();
        if std::env::var_os(WRITE_ENV).is_some() {
            write_contract(&generated);
            panic!(
                "wrote {CONTRACT_FILE}; pin sha256 {} here and in the Cloud copy, then rerun without {WRITE_ENV}",
                sha256_hex(generated.as_bytes())
            );
        }
        assert!(
            CONTRACT == generated,
            "{CONTRACT_FILE} no longer matches the Channel 1 types. If the wire change is \
             deliberate, regenerate with {WRITE_ENV}=1, copy it to puppyone-cloud/contracts/ \
             and update both pins"
        );
        assert_eq!(
            sha256_hex(CONTRACT.as_bytes()),
            PINNED_SHA256,
            "the contract changed: update the pin here and in the Cloud's contract test"
        );
    }

    /// What the Python backend sends, the Server decodes to the same request.
    #[test]
    fn ade_replay_matches_the_pinned_receipt_at_every_resume_cursor() {
        use crate::agent::contract::session_port::{apply_run_event, project_durable_runs};
        let replies = &pinned()["responses"];
        let base: DurableRun =
            serde_json::from_value(replies["run"]["result"]["run"].clone()).unwrap();
        let events: Vec<RunEvent> =
            serde_json::from_value(replies["events_stream"]["result"]["events"].clone()).unwrap();
        let receipt: DurableRun =
            serde_json::from_value(replies["receipt"]["result"]["run"].clone()).unwrap();
        for cursor in 0..=events.len() {
            let mut run = base.clone();
            for ev in &events[..cursor] {
                assert!(apply_run_event(&mut run, ev));
            }
            // A reconnect can replay a prefix, including the last accepted frame.
            for ev in &events {
                assert_eq!(apply_run_event(&mut run, ev), ev.seq > cursor as u64);
            }
            assert_eq!(run.state, receipt.state);
            assert_eq!(run.sequence, receipt.sequence);
            assert_eq!(run.assistant_text, receipt.assistant_text);
            assert_eq!(run.tools.len(), 1);
            assert_eq!(run.tools[0].state, "completed");
            let view = project_durable_runs(&[run], None);
            assert_eq!(view.messages.len(), 2);
            assert_eq!(view.activities.len(), 2); // tool and published artifact
            assert_eq!(view.activities[0].media.len(), 1);
        }
    }

    #[test]
    fn every_request_example_decodes_to_itself() {
        let contract = pinned();
        let requests = contract["requests"].as_object().unwrap();
        for (name, wire) in requests {
            let decoded: WireRequest = serde_json::from_value(wire.clone())
                .unwrap_or_else(|err| panic!("request {name} does not decode: {err}"));
            assert_eq!(
                &serde_json::to_value(&decoded).unwrap(),
                wire,
                "request {name} loses or renames fields"
            );
        }
    }

    /// What the Server sends, decodes back to the same reply (no silent fields).
    #[test]
    fn every_reply_example_decodes_to_itself() {
        let contract = pinned();
        let responses = contract["responses"].as_object().unwrap();
        for (name, wire) in responses {
            let decoded: WireResponse = serde_json::from_value(wire.clone())
                .unwrap_or_else(|err| panic!("reply {name} does not decode: {err}"));
            assert_eq!(
                &serde_json::to_value(&decoded).unwrap(),
                wire,
                "reply {name} loses or renames fields"
            );
        }
    }

    /// Every operation, control action, reply kind, event kind and push frame
    /// has an example, so no part of the vocabulary goes unchecked.
    #[test]
    fn the_examples_cover_the_whole_vocabulary() {
        let ops: BTreeSet<&str> = requests().iter().map(|(_, r)| r.op_name()).collect();
        assert_eq!(ops, AGENT_SESSION_V2_OPS.iter().copied().collect());
        assert!(
            AGENT_SESSION_V1_OPS
                .iter()
                .all(|op| AGENT_SESSION_V2_OPS.contains(op))
        );

        let actions: BTreeSet<&str> = requests()
            .iter()
            .filter_map(|(_, request)| match request {
                AgentSessionRequest::Control { action, .. } => Some(control_action_name(action)),
                _ => None,
            })
            .collect();
        assert_eq!(actions, CONTROL_ACTIONS.into_iter().collect());

        let replies = responses();
        let kinds: BTreeSet<&str> = replies
            .iter()
            .filter_map(|(_, wire)| wire.result.as_ref().map(response_kind_name))
            .collect();
        assert_eq!(kinds, RESPONSE_KINDS.into_iter().collect());

        let mut events = BTreeSet::new();
        for (_, wire) in &replies {
            let listed = match (&wire.result, &wire.push) {
                (Some(AgentSessionResponse::Events { events }), _) => events.as_slice(),
                (_, Some(WirePush::RunEvents { events, .. })) => events.as_slice(),
                _ => &[],
            };
            events.extend(listed.iter().map(|event| event_kind_name(&event.kind)));
        }
        assert_eq!(events, EVENT_KINDS.into_iter().collect());

        let pushes: BTreeSet<&str> = replies
            .iter()
            .filter_map(|(_, wire)| wire.push.as_ref().map(push_kind_name))
            .collect();
        assert_eq!(pushes, PUSH_KINDS.into_iter().collect());
        assert!(replies.iter().any(|(_, wire)| wire.error.is_some()));
    }

    #[test]
    fn workspace_hints_cannot_redirect_typed_operations_or_place_new_chats() {
        let read = AgentSessionRequest::GetRuns {
            session_id: SESSION_ID.into(),
        };
        assert_eq!(read.workspace_target(None).unwrap().unwrap(), SESSION_ID);
        assert!(read.workspace_target(Some("other")).unwrap().is_err());
        let receipt = AgentSessionRequest::Receipt {
            request_id: "request".into(),
        };
        assert_eq!(
            receipt.workspace_target(Some(SESSION_ID)).unwrap().unwrap(),
            SESSION_ID
        );
        let mut create = requests()
            .into_iter()
            .map(|(_, r)| r)
            .find(|r| matches!(r, AgentSessionRequest::Submit { .. }))
            .unwrap();
        if let AgentSessionRequest::Submit { turn } = &mut create {
            turn.session_id = None;
        }
        assert!(create.workspace_target(None).is_none());
        assert!(create.workspace_target(Some(SESSION_ID)).unwrap().is_err());
    }

    #[test]
    fn retired_directory_cursor_is_not_silently_treated_as_a_history_limit() {
        let history =
            serde_json::json!({"op":"list_sessions", "limit":20, "include_archived":true});
        assert!(matches!(
            AgentSessionRequest::decode(history.clone()),
            Ok(AgentSessionRequest::ListSessions {
                limit: 20,
                include_archived: true
            })
        ));
        let mut old = history;
        old["directory"] = serde_json::json!([100, "next"]);
        assert_eq!(
            AgentSessionRequest::decode(old).unwrap_err().code,
            SessionPortErrorCode::Unsupported
        );
    }

    #[test]
    fn personal_extensions_round_trip_without_changing_the_cloud_contract() {
        use crate::agent::contract::chat_directory::ProjectEdit;
        use crate::agent_session::protocol::PERSONAL_DIRECTORY_OPS;
        let requests = [
            AgentSessionRequest::ProjectDirectory {
                edits: vec![ProjectEdit::Assign {
                    session: SESSION_ID.into(),
                    project: None,
                }],
                offset: 0,
                revision: String::new(),
            },
            AgentSessionRequest::LocalDirectory {
                edits: vec![],
                after: 23,
            },
            AgentSessionRequest::ChatComputer {
                session_id: SESSION_ID.into(),
                remove: None,
            },
            AgentSessionRequest::ChatComputers {
                session_id: SESSION_ID.into(),
                update: None,
            },
        ];
        assert_eq!(
            requests.each_ref().map(|r| r.op_name()),
            PERSONAL_DIRECTORY_OPS
        );
        for request in requests {
            let wire = WireRequest {
                id: 1,
                workspace_session: Some(SESSION_ID.into()),
                request,
            };
            assert_eq!(
                serde_json::from_value::<WireRequest>(serde_json::to_value(&wire).unwrap())
                    .unwrap(),
                wire
            );
        }
        for reply in [
            WireResponse::ok(
                1,
                AgentSessionResponse::Projects {
                    directory: Default::default(),
                    next: 0,
                },
            ),
            WireResponse::ok(
                2,
                AgentSessionResponse::LocalDirectory {
                    changes: Default::default(),
                },
            ),
            WireResponse::ok(3, AgentSessionResponse::ChatComputer { selection: None }),
            WireResponse::ok(
                4,
                AgentSessionResponse::ChatComputers { selections: vec![] },
            ),
            WireResponse::push(WirePush::ProjectDirectoryChanged),
        ] {
            assert_eq!(
                serde_json::from_value::<WireResponse>(serde_json::to_value(&reply).unwrap())
                    .unwrap(),
                reply
            );
        }
    }

    /// The Python client only speaks v1 operations, so it works against v1
    /// and v2 ServerConnections alike; the contract says which those are.
    #[test]
    fn the_v1_operations_need_no_newer_server() {
        for (name, request) in requests() {
            let v1 = AGENT_SESSION_V1_OPS.contains(&request.op_name());
            assert_eq!(
                request.min_protocol_version() == 1,
                v1,
                "request {name} has the wrong minimum protocol version"
            );
        }
    }

    /// `capabilities` as ServerConnections before the per-runtime fields typed it.
    #[derive(Debug, serde::Deserialize, PartialEq)]
    #[serde(tag = "op", rename_all = "snake_case")]
    enum ServerBeforeRuntimeFields {
        Capabilities,
    }

    /// Asking one runtime's capabilities works with every Host: an older
    /// Server reads the request as a plain `capabilities` (and answers with
    /// every runtime), and a newer Server reads an older client's request as
    /// the whole manifest.
    #[test]
    fn a_runtime_capabilities_request_works_with_older_and_newer_servers() {
        let asked = serde_json::to_value(AgentSessionRequest::Capabilities {
            catalog: None,
            runtime_id: Some("codex".into()),
            refresh: true,
        })
        .unwrap();
        assert_eq!(
            asked,
            json!({"op": "capabilities", "runtime_id": "codex", "refresh": true})
        );
        assert_eq!(
            serde_json::from_value::<ServerBeforeRuntimeFields>(asked).unwrap(),
            ServerBeforeRuntimeFields::Capabilities
        );

        let whole = AgentSessionRequest::Capabilities {
            catalog: None,
            runtime_id: None,
            refresh: false,
        };
        assert_eq!(
            serde_json::to_value(&whole).unwrap(),
            json!({"op": "capabilities"})
        );
        assert_eq!(
            serde_json::from_value::<AgentSessionRequest>(json!({"op": "capabilities"})).unwrap(),
            whole
        );

        // The readiness of the asked runtime travels only when there is one.
        let mut caps = MachineCapabilities::local(Vec::new(), true, true);
        assert!(
            serde_json::to_value(&caps)
                .unwrap()
                .get("runtimeReadiness")
                .is_none()
        );
        caps.runtime_readiness = Some(Box::new(crate::agent::contract::dto::RuntimeReadiness {
            runtime_id: Some("codex".into()),
            provider: "codex".into(),
            status: "unavailable".into(),
            code: "AUTHENTICATION_REQUIRED".into(),
            ..crate::agent::contract::dto::RuntimeReadiness::default()
        }));
        let wire = serde_json::to_value(&caps).unwrap();
        assert_eq!(wire["runtimeReadiness"]["code"], "AUTHENTICATION_REQUIRED");
        assert_eq!(
            serde_json::from_value::<MachineCapabilities>(wire).unwrap(),
            caps
        );
    }
}
