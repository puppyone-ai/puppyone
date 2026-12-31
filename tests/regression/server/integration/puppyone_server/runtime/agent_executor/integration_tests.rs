use super::*;
use crate::agent::contract::display_types::AgentDisplay;
use crate::agent::contract::dto::ActivityMedia;
use crate::agent::contract::session_port::{
    AgentSessionPort, AttachmentKind, DurableToolCall, InlineAttachment, InputPart, RunSource,
    SessionControlAction, SessionPortErrorCode, SubmitTurn,
};
use crate::runtime::channel1::fake_with_agent_executor;
use po_client::server_access::connections::ServerConnections;
use po_server_runtime::testing::FOLDER;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "shared_chat.rs"]
mod shared_chat;

struct MockDriver {
    seen_roots: Mutex<Vec<PathBuf>>,
    seen_images: Mutex<Vec<usize>>,
    require_approval: AtomicBool,
    stopped_runs: Mutex<Vec<String>>,
}

impl MockDriver {
    fn new(require_approval: bool) -> Self {
        Self {
            seen_roots: Mutex::default(),
            seen_images: Mutex::default(),
            require_approval: AtomicBool::new(require_approval),
            stopped_runs: Mutex::default(),
        }
    }
}

impl ServerRuntimeDriver for MockDriver {
    fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError> {
        Ok(vec![
            ProviderCapability {
                id: "puppyone-agent".into(),
                display_name: "PuppyOne Agent".into(),
                icon_key: Some("puppyone-agent".into()),
                models: vec!["claude-sonnet-4".into()],
                modes: vec!["agent".into()],
                ..ProviderCapability::default()
            },
            ProviderCapability {
                id: "codex".into(),
                display_name: "Codex".into(),
                icon_key: Some("codex".into()),
                models: vec!["o3".into()],
                modes: vec!["agent".into()],
                ..ProviderCapability::default()
            },
        ])
    }

    fn run_turn(
        &self,
        root_path: &Path,
        ctx: &ServerExecutionContext,
    ) -> Result<ServerExecutionOutput, SessionPortError> {
        self.seen_roots
            .lock()
            .unwrap()
            .push(root_path.to_path_buf());
        let imgs = ctx.turn.image_attachments().len();
        self.seen_images.lock().unwrap().push(imgs);
        if self.require_approval.load(Ordering::SeqCst) {
            return Ok(ServerExecutionOutput {
                assistant_text: String::new(),
                tools: vec![DurableToolCall {
                    call_id: "call-approve-1".into(),
                    name: "bash".into(),
                    input: json!({ "command": "cargo check" }),
                    state: "waiting".into(),
                    output_text: String::new(),
                    media: Vec::new(),
                    is_error: false,
                    text_offset: None,
                    origin: None,
                }],
                state: DurableRunState::WaitingApproval,
                error_code: None,
            });
        }
        Ok(ServerExecutionOutput {
            assistant_text: format!(
                "host-driver:{} (root={}, imgs={imgs})",
                ctx.turn.prompt_text(),
                root_path.file_name().unwrap().to_string_lossy()
            ),
            tools: vec![DurableToolCall {
                call_id: "call-view-1".into(),
                name: "view_image".into(),
                input: json!({ "path": "diagram.png" }),
                state: "completed".into(),
                output_text: "Loaded diagram.png".into(),
                media: vec![ActivityMedia {
                    mime_type: "image/png".into(),
                    data_base64: "iVBORw0KGgo=".into(),
                    alt: Some("Diagram".into()),
                }],
                is_error: false,
                text_offset: None,
                origin: None,
            }],
            state: DurableRunState::Succeeded,
            error_code: None,
        })
    }

    fn resolve_approval(
        &self,
        _root_path: &Path,
        _run_id: &str,
        call_id: &str,
        allow: bool,
    ) -> Result<Option<ServerExecutionOutput>, SessionPortError> {
        Ok(Some(ServerExecutionOutput {
            assistant_text: if allow {
                "Approved and finished.".into()
            } else {
                "Declined.".into()
            },
            tools: vec![DurableToolCall {
                call_id: call_id.to_owned(),
                name: "bash".into(),
                input: json!({ "command": "cargo check" }),
                state: if allow { "completed" } else { "rejected" }.into(),
                output_text: if allow { "ok".into() } else { String::new() },
                media: Vec::new(),
                is_error: false,
                text_offset: None,
                origin: None,
            }],
            state: if allow {
                DurableRunState::Succeeded
            } else {
                DurableRunState::Stopped
            },
            error_code: None,
        }))
    }

    fn stop_run(
        &self,
        _root_path: &Path,
        run_id: &str,
        sink: ServerRunSink,
    ) -> Result<(), SessionPortError> {
        self.stopped_runs.lock().unwrap().push(run_id.to_owned());
        sink.finish(DurableRunState::Stopped, None);
        Ok(())
    }
}

/// Each CLI the Host can run is offered with its own models (not the
/// selected one's); one not signed in on this computer is not offered.
#[test]
fn each_runtime_is_offered_with_its_own_models() {
    let inspection =
        |value: serde_json::Value| -> RuntimeInspection { serde_json::from_value(value).unwrap() };
    let catalog = inspection(json!({
        "selectedRuntimeId": "codex",
        "runtimes": [
            {"descriptor": {"id": "codex", "displayName": "Codex"},
             "readiness": {"provider": "codex", "status": "ready", "code": "READY", "message": ""}},
            {"descriptor": {"id": "claude", "displayName": "Claude Code"},
             "readiness": {"provider": "claude", "status": "ready", "code": "READY", "message": ""}},
            {"descriptor": {"id": "github-copilot", "displayName": "GitHub Copilot"},
             "readiness": {"provider": "github-copilot", "status": "ready", "code": "READY", "message": ""}},
            {"descriptor": {"id": "cursor", "displayName": "Cursor"},
             "readiness": {"provider": "cursor", "status": "not-installed", "code": "RUNTIME_NOT_INSTALLED",
                           "message": "", "selectable": false}},
        ],
        "models": [{"id": "gpt-5.4", "model": "gpt-5.4"}],
        "capabilities": {"modeSelection": false},
        "modes": [{"id":"not-selectable"}],
    }));
    let mut asked = Vec::new();
    let offered = providers_from_inspection(&catalog, |id| {
        asked.push(id.to_owned());
        match id {
            "claude" => Some(inspection(json!({
                "models": [{"id": "sonnet", "model": "sonnet"}, {"id": "opus", "model": "opus"}],
                "capabilities": {"modeSelection": true},
                "modes": [{"id":"plan"}, {"id":"agent", "isDefault":true}],
            }))),
            "github-copilot" => Some(inspection(json!({
                "readiness": {"provider": "github-copilot", "status": "installed-not-authenticated",
                              "code": "AUTHENTICATION_REQUIRED", "message": "", "selectable": false},
            }))),
            _ => None,
        }
    });
    assert_eq!(asked, ["claude", "github-copilot"]);
    let ids: Vec<&str> = offered.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["codex", "claude"]);
    assert_eq!(offered[0].models, ["gpt-5.4"]);
    assert_eq!(offered[1].models, ["sonnet", "opus"]);
    assert!(offered[0].modes.is_empty());
    assert_eq!(offered[1].modes, ["agent", "plan"]);
}

#[test]
fn an_agent_not_signed_in_here_is_unauthorized() {
    let failure = |code: &str| OperationFailure {
        code: code.into(),
        message: "Sign in to Codex, then try again.".into(),
        retryable: true,
        ..OperationFailure::default()
    };
    for code in [
        "AUTHENTICATION_REQUIRED",
        "AUTHENTICATION_EXPIRED",
        "AUTH_REQUIRED",
        "AUTH_EXPIRED",
    ] {
        let error = engine_failure(failure(code));
        assert_eq!(error.code, SessionPortErrorCode::Unauthorized, "{code}");
        assert!(!error.retryable, "{code}: someone signs in first");
        assert_eq!(error.message, "Sign in to Codex, then try again.");
    }
    let other = engine_failure(failure("RUNTIME_UNAVAILABLE"));
    assert_eq!(other.code, SessionPortErrorCode::Unavailable);
    assert!(other.retryable);
}

#[test]
fn denies_execution_when_folder_root_is_missing_or_not_a_directory() {
    let driver = Arc::new(MockDriver::new(false));
    let executor = RuntimeAgentExecutor::new(driver.clone());
    let turn = SubmitTurn {
        request_id: "req-ungranted".into(),
        parts: vec![InputPart::Text {
            text: "hello".into(),
        }],
        ..SubmitTurn::default()
    };

    let missing = executor
        .execute(ServerExecutionContext {
            folder_id: "f-1".into(),
            folder_root: None,
            run_id: "run-1".into(),
            session_id: "sess-1".into(),
            turn: turn.clone(),
        })
        .unwrap_err();
    assert_eq!(missing.code, SessionPortErrorCode::PermissionDenied);

    let file_temp = tempfile::NamedTempFile::new().unwrap();
    let not_dir = executor
        .execute(ServerExecutionContext {
            folder_id: "f-1".into(),
            folder_root: Some(file_temp.path().to_path_buf()),
            run_id: "run-2".into(),
            session_id: "sess-1".into(),
            turn,
        })
        .unwrap_err();
    assert_eq!(not_dir.code, SessionPortErrorCode::PermissionDenied);
    assert!(driver.seen_roots.lock().unwrap().is_empty());
}

#[test]
fn discovers_providers_and_executes_multimodal_turn_over_russh_with_server_resolved_root() {
    let temp = tempfile::tempdir().unwrap();
    let shared_root = temp.path().join("granted-repo");
    std::fs::create_dir_all(&shared_root).unwrap();
    let canonical = crate::platform::paths::canonical_user_path(&shared_root).unwrap();

    let driver = Arc::new(MockDriver::new(false));
    let executor = Arc::new(RuntimeAgentExecutor::new(driver.clone()));
    let cloud = fake_with_agent_executor(canonical.clone(), executor);
    let servers = ServerConnections::new(cloud);
    let port = runtime()
        .block_on(servers.agent_session(FOLDER))
        .map(po_client::server_access::agent::RemoteAgentSessionPort::new)
        .expect("Channel 1 port over real russh");

    let caps = port.capabilities();
    assert_eq!(caps.providers.len(), 2);
    assert_eq!(caps.providers[0].id, "puppyone-agent");

    let run = port
        .submit(SubmitTurn {
            request_id: "req-host-1".into(),
            provider_id: Some("puppyone-agent".into()),
            parts: vec![
                InputPart::Text {
                    text: "Inspect diagram".into(),
                },
                InputPart::Attachment(InlineAttachment {
                    kind: AttachmentKind::Image,
                    name: "diagram.png".into(),
                    mime_type: "image/png".into(),
                    data_base64: "iVBORw0KGgo=".into(),
                }),
            ],
            ..SubmitTurn::default()
        })
        .expect("multimodal turn over russh");

    assert_eq!(run.state, DurableRunState::Succeeded);
    assert!(run.assistant_text.contains("host-driver:Inspect diagram"));
    assert!(run.assistant_text.contains("root=granted-repo"));
    assert!(run.assistant_text.contains("imgs=1"));
    assert_eq!(run.tools.len(), 1);
    assert_eq!(run.tools[0].media.len(), 1);
    assert_eq!(driver.seen_roots.lock().unwrap().as_slice(), &[canonical]);
    assert_eq!(driver.seen_images.lock().unwrap().as_slice(), &[1]);
}

#[test]
fn forwards_approval_resolution_and_stop_to_runtime_driver_over_russh() {
    let temp = tempfile::tempdir().unwrap();
    let canonical = crate::platform::paths::canonical_user_path(temp.path()).unwrap();

    let driver = Arc::new(MockDriver::new(true));
    let executor = Arc::new(RuntimeAgentExecutor::new(driver.clone()));
    let cloud = fake_with_agent_executor(canonical, executor);
    let servers = ServerConnections::new(cloud);
    let port = runtime()
        .block_on(servers.agent_session(FOLDER))
        .map(po_client::server_access::agent::RemoteAgentSessionPort::new)
        .expect("Channel 1 port over real russh");

    let waiting = port
        .submit(SubmitTurn {
            request_id: "req-approve-1".into(),
            parts: vec![InputPart::Text {
                text: "Run cargo check".into(),
            }],
            ..SubmitTurn::default()
        })
        .expect("waiting approval run");
    assert_eq!(waiting.state, DurableRunState::WaitingApproval);

    let resumed = port
        .control(
            &waiting.id,
            SessionControlAction::ResolveApproval {
                call_id: "call-approve-1".into(),
                decision_id: "dec-1".into(),
                allow: true,
                decision: None,
            },
        )
        .expect("approval forwarded to runtime driver");
    assert_eq!(resumed.state, DurableRunState::Succeeded);
    assert_eq!(resumed.assistant_text, "Approved and finished.");

    let waiting2 = port
        .submit(SubmitTurn {
            request_id: "req-stop-1".into(),
            parts: vec![InputPart::Text {
                text: "Another command".into(),
            }],
            ..SubmitTurn::default()
        })
        .expect("second waiting run");
    let stopped = port
        .control(&waiting2.id, SessionControlAction::Stop)
        .expect("stop forwarded");
    assert_eq!(stopped.state, DurableRunState::Stopped);
    assert_eq!(
        driver.stopped_runs.lock().unwrap().as_slice(),
        &[waiting2.id]
    );
}

#[test]
fn maps_agent_projection_to_server_execution_output_preserving_media_and_approvals() {
    let display = AgentDisplay::from_value(&json!({
        "schemaVersion": 1,
        "sessionState": "active",
        "lastSequence": 5,
        "history": { "coverage": "complete", "reason": null },
        "displayWindow": { "truncated": false },
        "missingRanges": [],
        "messages": [
            {
                "id": "m-1",
                "turnId": "t-1",
                "itemId": null,
                "role": "assistant",
                "text": "Checked the screenshot.",
                "streaming": false,
                "terminalState": "completed",
                "sequence": 4,
                "updatedSequence": 4
            }
        ],
        "activities": [
            {
                "id": "a-1",
                "turnId": "t-1",
                "itemId": "call-shot",
                "kind": "tool",
                "label": "browser_screenshot",
                "status": "completed",
                "detail": { "path": "out.png" },
                "output": "Captured",
                "media": [{ "mimeType": "image/png", "dataBase64": "iVBORw0KGgo=", "alt": "Shot" }],
                "sequence": 2,
                "updatedSequence": 2
            }
        ],
        "approvals": [],
        "questions": [],
        "turns": [],
        "parts": [],
        "rows": [],
        "connectionStatus": null,
        "runningTurnId": null,
        "terminalState": "completed",
        "usage": null,
        "presentation": {
            "phase": "ready",
            "terminalState": "completed",
            "pendingPrompt": null,
            "submitting": false,
            "stopping": false
        }
    }))
    .unwrap();
    let proj = AgentProjection::project(&display, None).unwrap();
    let out = project_to_server_output(&proj, Some("t-1"));
    assert_eq!(out.state, DurableRunState::Succeeded);
    assert_eq!(out.assistant_text, "Checked the screenshot.");
    assert_eq!(out.tools.len(), 1);
    assert_eq!(out.tools[0].call_id, "call-shot");
    assert_eq!(out.tools[0].media.len(), 1);
    assert_eq!(out.tools[0].media[0].mime_type, "image/png");
}

/// Reopened history keeps each turn's own clock: the engine's start, and
/// start + duration once finished. The session's last change (much later)
/// is never a turn's start, so a finished turn without a duration has no
/// end rather than a made-up one.
#[test]
fn history_turns_keep_their_own_clock_not_the_sessions() {
    let turn = |id: &str, status: &str, started: Value, duration: Value| {
        json!({
            "id": id, "status": status, "startedAtSequence": 1,
            "startedAtMs": started, "durationMs": duration,
            "completedAtSequence": if status == "running" { Value::Null } else { json!(2) },
            "partIds": [],
        })
    };
    let display = make_display(json!({
        "schemaVersion": 1,
        "sessionState": "active",
        "lastSequence": 9,
        "history": { "coverage": "complete", "reason": null },
        "displayWindow": { "truncated": false },
        "missingRanges": [],
        "messages": [], "activities": [], "approvals": [], "questions": [],
        "turns": [
            turn("t-1", "completed", json!(1_797_136_271_000_i64), json!(5_250)),
            turn("t-2", "completed", json!(1_797_136_300_000_i64), Value::Null),
            turn("t-3", "running", json!(1_797_136_400_000_i64), Value::Null),
            turn("t-4", "running", Value::Null, Value::Null),
        ],
        "parts": [], "rows": [], "connectionStatus": null,
        "runningTurnId": "t-3",
        "terminalState": null,
        "usage": null,
        "presentation": { "phase": "running", "terminalState": null, "pendingPrompt": null, "submitting": false, "stopping": false }
    }));
    let projection = AgentProjection::project(&display, None).unwrap();
    let session_changed = "2026-12-13T09:00:00.000Z";
    let runs = project_projection_to_durable_runs("s", Some("codex"), session_changed, 9, &projection);
    let clocks: Vec<(&str, &str)> = runs
        .iter()
        .map(|r| (r.created_at.as_str(), r.updated_at.as_str()))
        .collect();
    assert_eq!(
        clocks,
        vec![
            ("2026-12-13T04:31:11.000Z", "2026-12-13T04:31:16.250Z"),
            ("2026-12-13T04:31:40.000Z", ""),
            ("2026-12-13T04:33:20.000Z", session_changed),
            ("", session_changed),
        ]
    );
}

/// Reopened history keeps everything a turn said, in order: what it said it
/// would do, the step, then its answer (history used to keep only the last
/// message), with the step's place in the text.
#[test]
fn history_keeps_every_message_of_a_turn_and_where_its_steps_stand() {
    let message = |id: &str, text: &str, sequence: i64| {
        json!({
            "id": id, "turnId": "t-1", "itemId": id, "role": "assistant", "text": text,
            "streaming": false, "terminalState": null,
            "sequence": sequence, "updatedSequence": sequence,
        })
    };
    let display = make_display(json!({
        "schemaVersion": 1,
        "sessionState": "active",
        "lastSequence": 9,
        "history": { "coverage": "complete", "reason": null },
        "displayWindow": { "truncated": false },
        "missingRanges": [],
        "messages": [
            { "id": "u-1", "turnId": "t-1", "itemId": null, "role": "user", "text": "写斐波那契",
              "streaming": false, "sequence": 1, "updatedSequence": 1 },
            message("m-said", "我会写一个脚本。", 2),
            message("m-answer", "写好了：fib.py", 5),
        ],
        "activities": [{
            "id": "act-1", "turnId": "t-1", "itemId": "call-1", "kind": "command",
            "label": "python3 fib.py", "status": "completed", "detail": {"kind": "command"},
            "output": "0 1 1 2", "sequence": 3, "updatedSequence": 4,
        }],
        "approvals": [], "questions": [],
        "turns": [{ "id": "t-1", "status": "completed", "startedAtSequence": 1,
                    "completedAtSequence": 6, "partIds": [] }],
        "parts": [], "rows": [], "connectionStatus": null,
        "runningTurnId": null,
        "terminalState": "completed",
        "usage": null,
        "presentation": { "phase": "ready", "terminalState": "completed", "pendingPrompt": null, "submitting": false, "stopping": false }
    }));
    let projection = AgentProjection::project(&display, None).unwrap();
    let runs = project_projection_to_durable_runs("s", Some("codex"), "", 9, &projection);
    assert_eq!(runs.len(), 1);
    let said = "我会写一个脚本。";
    assert_eq!(runs[0].assistant_text, format!("{said}\n\n写好了：fib.py"));
    assert_eq!(runs[0].tools[0].text_offset, Some(said.len() as u64));
}

fn make_display(value: Value) -> AgentDisplay {
    AgentDisplay::from_value(&value).expect("valid test display")
}

fn make_snapshot(
    session_id: &str,
    stream_id: &str,
    revision: i64,
    display: AgentDisplay,
) -> SessionSnapshot {
    use crate::agent::contract::dto::{SessionControl, SessionCursor, SessionMetadata};
    SessionSnapshot {
        display,
        session: SessionMetadata {
            id: session_id.into(),
            instance_id: Some("inst-1".into()),
            ..Default::default()
        },
        runtime: None,
        account: None,
        providers: None,
        models: Vec::new(),
        modes: None,
        commands: None,
        capabilities: None,
        partial: false,
        first_available_sequence: 0,
        last_sequence: revision,
        cursor: SessionCursor {
            stream_id: stream_id.into(),
            revision,
        },
        control: SessionControl::default(),
        events: Vec::new(),
    }
}

#[test]
fn recovered_ids_are_repeatable_and_scoped_to_folder_and_session() {
    let id = recovered_run_id("f", "s", "turn-1");
    assert_eq!(id, recovered_run_id("f", "s", "turn-1"));
    assert_ne!(id, recovered_run_id("g", "s", "turn-1"));
    assert_ne!(id, recovered_run_id("f", "t", "turn-1"));
    assert_ne!(
        recovered_run_id("a", "bc", "t"),
        recovered_run_id("ab", "c", "t")
    );
}

#[test]
fn lifecycle_queued_command_and_resync_keep_independent_sinks_and_core_outcomes() {
    use crate::agent::contract::display_state::create_empty_agent_display;
    use crate::runtime::channel1::AgentSessionService;
    use po_client::server_access::agent_session::protocol::{
        AgentSessionRequest as Request, AgentSessionResponse as Response,
    };
    struct Queued(Arc<SessionFrameDispatcher>);
    impl ServerAgentExecutor for Queued {
        fn session_runtime(
            &self,
            _: &str,
            _: Option<&std::path::Path>,
            sid: &str,
        ) -> Result<Option<String>, SessionPortError> {
            Ok((sid == "s").then(|| "codex".to_owned()))
        }
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![]
        }
        fn execute(
            &self,
            _: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            unreachable!()
        }
        fn start_turn(
            &self,
            ctx: ServerExecutionContext,
            sink: ServerRunSink,
        ) -> Result<ServerExecutionMode, SessionPortError> {
            self.0
                .begin_run("sub", ctx.run_id.clone(), ctx.turn.request_id.clone(), sink)?;
            let receipt: Receipt = serde_json::from_value(match ctx.turn.request_id.as_str() {
                "first" => json!({"commandId":"first","turnId":"a"}),
                "second" => json!({"commandId":"second","turnId":"a","queued":true}),
                _ => json!({"commandId":"uncertain","outcomeUnknown":true}),
            })
            .unwrap();
            self.0.accept_start("sub", &ctx.run_id, &receipt);
            if ctx.turn.request_id != "first" {
                assert!(!self.0.bindings.lock().unwrap().contains_key(&ctx.run_id));
            }
            Ok(ServerExecutionMode::Streaming)
        }
    }
    let dispatcher = Arc::new(SessionFrameDispatcher::new());
    let empty = create_empty_agent_display();
    let initial = make_snapshot("s", "stream", 0, empty.clone());
    dispatcher
        .register_subscription("r".into(), "s".into(), None, "sub".into(), &initial)
        .unwrap();
    let service = AgentSessionService::new(Arc::new(Queued(dispatcher.clone())));
    for id in ["first", "second", "uncertain"] {
        service
            .handle(
                "folder",
                Request::Submit {
                    turn: SubmitTurn {
                        request_id: id.into(),
                        session_id: Some("s".into()),
                        parts: vec![InputPart::Text { text: id.into() }],
                        ..Default::default()
                    },
                },
            )
            .unwrap();
    }
    let state = |id: &str| {
        let Response::Receipt { run: Some(run) } = service
            .handle(
                "folder",
                Request::Receipt {
                    request_id: id.into(),
                },
            )
            .unwrap()
        else {
            panic!()
        };
        run.state
    };
    let mut warning = make_snapshot("s", "stream", 1, empty.clone());
    warning.control = serde_json::from_value(json!({"execution":{
        "activeTurnId":"a","status":"active","interruptUnconfirmed":true
    }}))
    .unwrap();
    dispatcher.resync_once("sub", "r", "s", &RecordingFeedControl::new(vec![warning]));
    let Response::Receipt { run: Some(pending) } = service
        .handle(
            "folder",
            Request::Receipt {
                request_id: "first".into(),
            },
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(pending.state, DurableRunState::Running);
    assert_eq!(
        pending.error_code.as_deref(),
        Some("interrupt_outcome_unknown")
    );
    let resync = |revision: i64, commands: Value, results: Value| {
        let mut snap = make_snapshot("s", "stream", revision + 1, empty.clone());
        snap.control = serde_json::from_value(json!({
            "schemaVersion":1,"commands":commands,"terminalOutcomes":results,
            "terminalTurns":results.as_object().unwrap().keys().collect::<Vec<_>>()
        }))
        .unwrap();
        dispatcher.resync_once("sub", "r", "s", &RecordingFeedControl::new(vec![snap]));
    };
    resync(
        1,
        json!([
            {"kind":"start","commandId":"second","status":"queued","targetTurnId":"a"},
            {"kind":"start","commandId":"uncertain","status":"outcome-unknown"}
        ]),
        json!({"a":"interrupted"}),
    );
    assert_eq!(state("first"), DurableRunState::Stopped);
    assert_eq!(state("second"), DurableRunState::Queued);
    assert_eq!(state("uncertain"), DurableRunState::Running);
    resync(
        2,
        json!([{"kind":"start","commandId":"second","status":"accepted","targetTurnId":"b","wasQueued":true}]),
        json!({"a":"interrupted","b":"completed"}),
    );
    assert_eq!(state("second"), DurableRunState::Succeeded);
    resync(
        3,
        json!([{"kind":"start","commandId":"uncertain","status":"accepted","targetTurnId":"c"}]),
        json!({}),
    );
    let Response::Receipt {
        run: Some(confirmed),
    } = service
        .handle(
            "folder",
            Request::Receipt {
                request_id: "uncertain".into(),
            },
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(confirmed.error_code, None);
    resync(4, json!([]), json!({"c":"failed"}));
    assert_eq!(state("uncertain"), DurableRunState::Failed);
    assert_eq!(state("first"), DurableRunState::Stopped);
}

struct RecordingFeedControl {
    acks: Mutex<Vec<FeedAck>>,
    resync_calls: Mutex<usize>,
    resync_queue: Mutex<std::collections::VecDeque<SessionSnapshot>>,
}

impl RecordingFeedControl {
    fn new(snapshots: Vec<SessionSnapshot>) -> Self {
        Self {
            acks: Mutex::default(),
            resync_calls: Mutex::new(0),
            resync_queue: Mutex::new(snapshots.into()),
        }
    }
}

impl FeedControl for RecordingFeedControl {
    fn acknowledge_feed(&self, ack: FeedAck) {
        self.acks.lock().unwrap().push(ack);
    }

    fn resync_once(
        &self,
        _root_path: &str,
        _session_id: &str,
    ) -> Result<Box<SessionSnapshot>, SessionPortError> {
        *self.resync_calls.lock().unwrap() += 1;
        self.resync_queue
            .lock()
            .unwrap()
            .pop_front()
            .map(Box::new)
            .ok_or_else(|| SessionPortError::unavailable("no queued resync snapshot"))
    }
}

struct DispatcherAttachExecutor {
    dispatcher: Arc<SessionFrameDispatcher>,
    subscription_id: String,
}

impl ServerAgentExecutor for DispatcherAttachExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        vec![ProviderCapability {
            id: "puppyone-agent".into(),
            display_name: "PuppyOne Agent".into(),
            ..Default::default()
        }]
    }

    fn execute(&self, _: ServerExecutionContext) -> Result<ServerExecutionOutput, SessionPortError> {
        unreachable!("uses start_turn")
    }

    fn start_turn(
        &self,
        ctx: ServerExecutionContext,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        self.dispatcher.begin_run(
            &self.subscription_id,
            ctx.run_id.clone(),
            ctx.turn.request_id.clone(),
            sink,
        )?;
        self.dispatcher.accept_start(
            &self.subscription_id,
            &ctx.run_id,
            &Receipt {
                turn_id: Some("turn-1".into()),
                ..Default::default()
            },
        );
        Ok(ServerExecutionMode::Streaming)
    }

    fn start_resolve_approval(
        &self,
        _folder_id: &str,
        run_id: &str,
        _call_id: &str,
        _allow: bool,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        self.dispatcher
            .resume_after_approval(&self.subscription_id, run_id, "turn-1", sink);
        Ok(ServerExecutionMode::Streaming)
    }
}

#[test]
fn a_finished_message_does_not_finish_its_run_or_keep_streaming() {
    for provider in ["codex", "claude", "pi", "cursor", "third-party"] {
        let display = make_display(json!({
            "schemaVersion":1,"sessionState":"active","lastSequence":2,
            "turns":[{"id":"t","status":"running","startedAtSequence":1,"partIds":["answer"]}],
            "runningTurnId":"t","messages":[{"id":"answer","turnId":"t","role":"assistant",
                "text":"Looking into it.","streaming":false,"sequence":2,"updatedSequence":2}],
            "activities":[],"approvals":[],"questions":[],"parts":[],"rows":[],"missingRanges":[]
        }));
        let p = AgentProjection::project(&display, None).unwrap();
        let runs = project_projection_to_durable_runs("s", Some(provider), "", 2, &p);
        let roundtrip =
            po_contracts::agent::contract::session_port::project_durable_runs(&runs, None);
        assert_eq!(roundtrip.running_turn(), Some("t"));
        let reply = roundtrip.messages.last().unwrap();
        assert_eq!(reply.text, "Looking into it.");
        assert!(
            !reply.streaming,
            "{provider}: a settled message must stay settled"
        );
    }
}

#[test]
fn session_frame_dispatcher_streams_delta_patches_with_zero_resume_calls_and_acks_every_frame() {
    use crate::agent::contract::display_state::{
        create_agent_display_patch, create_empty_agent_display,
    };
    use crate::agent::contract::dto::{DisplayPatch, SessionControl, SessionMetadata};
    use crate::agent::contract::session_port::RunEventKind;
    use crate::runtime::channel1::AgentSessionService;
    use po_client::server_access::agent_session::protocol::{
        AgentSessionRequest, AgentSessionResponse,
    };

    let dispatcher = Arc::new(SessionFrameDispatcher::new());
    let d0 = create_empty_agent_display();
    let baseline = make_snapshot("agent-sess-1", "stream-A", 0, d0.clone());
    dispatcher
        .register_subscription(
            "/tmp/repo".into(),
            "agent-sess-1".into(),
            Some("inst-1".into()),
            "sub-1".into(),
            &baseline,
        )
        .expect("register baseline");

    let service = AgentSessionService::new(Arc::new(DispatcherAttachExecutor {
        dispatcher: dispatcher.clone(),
        subscription_id: "sub-1".into(),
    }));
    let AgentSessionResponse::Run { run } = service
        .handle(
            "folder-1",
            AgentSessionRequest::Submit {
                turn: SubmitTurn {
                    request_id: "req-delta-1".into(),
                    provider_id: Some("puppyone-agent".into()),
                    parts: vec![InputPart::Text {
                        text: "Check build".into(),
                    }],
                    ..Default::default()
                },
            },
        )
        .expect("non-blocking submit")
    else {
        panic!("expected Run");
    };
    assert_eq!(run.state, DurableRunState::Running);
    assert_eq!(run.sequence, 0);

    let control = RecordingFeedControl::new(Vec::new());
    let session_meta = || {
        Box::new(SessionMetadata {
            id: "agent-sess-1".into(),
            instance_id: Some("inst-1".into()),
            ..Default::default()
        })
    };

    // Delta 1 (rev 0 -> 1): streaming assistant prefix "Checking "
    let d1 = make_display(json!({
        "schemaVersion": 1, "sessionState": "active", "lastSequence": 1,
        "history": { "coverage": "complete", "reason": null },
        "displayWindow": { "truncated": false }, "missingRanges": [],
        "messages": [{
            "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
            "text": "Checking ", "streaming": true, "terminalState": null,
            "sequence": 1, "updatedSequence": 1
        }],
        "activities": [{"id":"thinking","turnId":"turn-1","itemId":"r","kind":"reasoning",
            "label":"","status":"running","detail":{"delta":"","boundary":true},"output":"","sequence":2}],
        "approvals": [], "questions": [],
        "turns": [{ "id": "turn-1", "status": "running", "startedAtSequence": 1, "completedAtSequence": null, "partIds": ["m-1","thinking"] }],
        "parts": [], "rows": [], "connectionStatus": null,
        "runningTurnId": "turn-1", "terminalState": null, "usage": null,
        "presentation": { "phase": "running", "terminalState": "running", "pendingPrompt": null, "submitting": false, "stopping": false }
    }));
    dispatcher.handle_frame(
        SessionFrame::Delta {
            subscription_id: "sub-1".into(),
            stream_id: "stream-A".into(),
            base_revision: 0,
            revision: 1,
            control: Box::new(SessionControl::default()),
            display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(&d0, &d1)),
            session: session_meta(),
        },
        &control,
    );

    // Delta 2 (rev 1 -> 2): tool started + screenshot ActivityMedia + pending approval
    let d2 = make_display(json!({
        "schemaVersion": 1, "sessionState": "active", "lastSequence": 2,
        "history": { "coverage": "complete", "reason": null },
        "displayWindow": { "truncated": false }, "missingRanges": [],
        "messages": [{
            "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
            "text": "Checking layout...", "streaming": true, "terminalState": null,
            "sequence": 1, "updatedSequence": 2
        }],
        "activities": [{
            "id": "a-1", "turnId": "turn-1", "itemId": "call-shot", "kind": "tool",
            "label": "browser_screenshot", "status": "running",
            "detail": { "path": "shot.png" }, "output": "",
            "media": [{ "mimeType": "image/png", "dataBase64": "iVBORw0KGgo=", "alt": "Preview" }],
            "sequence": 2, "updatedSequence": 2
        }],
        "approvals": [{
            "requestId": "call-shot", "turnId": "turn-1", "itemId": "call-shot",
            "kind": "command", "title": "browser_screenshot", "command": null,
            "cwd": null, "commandActions": [], "networkApprovalContext": null,
            "grantRoot": "shot.png", "policyChangeRequested": false, "reason": null,
            "availableDecisions": ["accept", "decline"], "sequence": 2
        }],
        "questions": [],
        "turns": [{ "id": "turn-1", "status": "running", "startedAtSequence": 1, "completedAtSequence": null, "partIds": ["m-1", "a-1"] }],
        "parts": [], "rows": [], "connectionStatus": null,
        "runningTurnId": "turn-1", "terminalState": null, "usage": null,
        "presentation": { "phase": "waiting", "terminalState": "running", "pendingPrompt": null, "submitting": false, "stopping": false }
    }));
    dispatcher.handle_frame(
        SessionFrame::Delta {
            subscription_id: "sub-1".into(),
            stream_id: "stream-A".into(),
            base_revision: 1,
            revision: 2,
            control: Box::new(SessionControl::default()),
            display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(&d1, &d2)),
            session: session_meta(),
        },
        &control,
    );

    let AgentSessionResponse::Events { events: mid_events } = service
        .handle(
            "folder-1",
            AgentSessionRequest::PollEvents {
                run_id: run.id.clone(),
                after_seq: 0,
            },
        )
        .expect("mid-stream events")
    else {
        panic!("expected Events");
    };
    assert!(
        mid_events
            .iter()
            .any(|e| matches!(&e.kind, RunEventKind::TextDelta { delta } if delta == "Checking "))
    );
    assert!(
        mid_events
            .iter()
            .any(|e| matches!(&e.kind, RunEventKind::TextDelta { delta } if delta == "layout..."))
    );
    assert!(mid_events.iter().any(|e| matches!(
        &e.kind,
        RunEventKind::StateChanged {
            state: DurableRunState::WaitingApproval,
            ..
        }
    )));
    assert!(mid_events.iter().any(|e| matches!(&e.kind, RunEventKind::Reset { run }
        if run.activities.iter().any(|record| record.activity.kind == "reasoning") && run.tools.is_empty())));
    assert!(
        !mid_events
            .iter()
            .any(|e| matches!(&e.kind, RunEventKind::ToolStarted { tool } if tool.call_id == "r"))
    );
    let mid_cursor = mid_events.last().unwrap().seq;

    // Approve & resume streaming (non-blocking).
    let AgentSessionResponse::Run { run: resumed_run } = service
        .handle(
            "folder-1",
            AgentSessionRequest::Control {
                run_id: run.id.clone(),
                action: SessionControlAction::ResolveApproval {
                    call_id: "call-shot".into(),
                    decision_id: "dec-1".into(),
                    allow: true,
                    decision: None,
                },
            },
        )
        .expect("resolve approval")
    else {
        panic!("expected Run");
    };
    assert_eq!(resumed_run.state, DurableRunState::Running);

    // Delta 3 (rev 2 -> 3): approval cleared, tool completed with media, final text + completion.
    let d3 = make_display(json!({
        "schemaVersion": 1, "sessionState": "active", "lastSequence": 3,
        "history": { "coverage": "complete", "reason": null },
        "displayWindow": { "truncated": false }, "missingRanges": [],
        "messages": [{
            "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
            "text": "Checking layout... Done!", "streaming": false, "terminalState": "completed",
            "sequence": 1, "updatedSequence": 3
        }],
        "activities": [{
            "id": "a-1", "turnId": "turn-1", "itemId": "call-shot", "kind": "tool",
            "label": "browser_screenshot", "status": "completed",
            "detail": { "path": "shot.png" }, "output": "Captured",
            "media": [{ "mimeType": "image/png", "dataBase64": "iVBORw0KGgo=", "alt": "Preview" }],
            "sequence": 2, "updatedSequence": 3
        }],
        "approvals": [], "questions": [],
        "turns": [{ "id": "turn-1", "status": "completed", "startedAtSequence": 1, "completedAtSequence": 3, "partIds": ["m-1", "a-1"] }],
        "parts": [], "rows": [], "connectionStatus": null,
        "runningTurnId": null, "terminalState": "completed", "usage": null,
        "presentation": { "phase": "ready", "terminalState": "completed", "pendingPrompt": null, "submitting": false, "stopping": false }
    }));
    dispatcher.handle_frame(
        SessionFrame::Delta {
            subscription_id: "sub-1".into(),
            stream_id: "stream-A".into(),
            base_revision: 2,
            revision: 3,
            control: Default::default(),
            display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(&d2, &d3)),
            session: session_meta(),
        },
        &control,
    );
    let AgentSessionResponse::Receipt {
        run: Some(still_live),
    } = service
        .handle(
            "folder-1",
            AgentSessionRequest::Receipt {
                request_id: "req-delta-1".into(),
            },
        )
        .unwrap()
    else {
        panic!()
    };
    assert!(
        still_live.state.is_active(),
        "display completion alone cannot stop the run"
    );
    assert!(
        !still_live.reply_streaming(),
        "no terminal acknowledgement yet, but the last message is complete"
    );
    assert_eq!(
        still_live.reply_phase,
        Some(po_contracts::agent::contract::session_port::ReplyPhase::Completed)
    );
    dispatcher.handle_frame(
        SessionFrame::Delta {
            subscription_id: "sub-1".into(),
            stream_id: "stream-A".into(),
            base_revision: 3,
            revision: 4,
            control: Box::new(SessionControl {
                terminal_outcomes: [("turn-1".into(), "completed".into())].into(),
                ..Default::default()
            }),
            display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(&d3, &d3)),
            session: session_meta(),
        },
        &control,
    );

    let AgentSessionResponse::Events {
        events: tail_events,
    } = service
        .handle(
            "folder-1",
            AgentSessionRequest::PollEvents {
                run_id: run.id.clone(),
                after_seq: mid_cursor,
            },
        )
        .expect("tail events")
    else {
        panic!("expected Events");
    };
    assert!(tail_events.iter().any(|e| matches!(
        &e.kind,
        RunEventKind::ToolCompleted { tool } if tool.media.len() == 1 && tool.media[0].mime_type == "image/png"
    )));
    assert!(
        tail_events
            .iter()
            .any(|e| matches!(&e.kind, RunEventKind::TextDelta { delta } if delta == " Done!"))
    );
    assert!(matches!(
        tail_events.last().map(|e| &e.kind),
        Some(RunEventKind::Terminal { run }) if run.state == DurableRunState::Succeeded && run.assistant_text == "Checking layout... Done!"
    ));
    let boundaries = tail_events.iter().filter(|e| matches!(
        &e.kind, RunEventKind::Reset { run } if run.state.is_active() && run.reply_phase == still_live.reply_phase
            && run.sequence == still_live.sequence && !run.reply_streaming()
    )).count();
    assert_eq!(
        boundaries, 1,
        "the same boundary reaches a subscribed client before the outcome"
    );

    // CRITICAL INVARIANT: ZERO ResumeSession calls on the hot path, and every Delta acknowledged!
    assert_eq!(*control.resync_calls.lock().unwrap(), 0);
    let ack_revs: Vec<i64> = control
        .acks
        .lock()
        .unwrap()
        .iter()
        .map(|a| a.revision)
        .collect();
    assert_eq!(ack_revs, vec![1, 2, 3, 4]);
}

#[test]
fn session_frame_dispatcher_recovers_with_one_shot_resync_on_gap_or_resync_required() {
    use crate::agent::contract::display_state::{
        create_agent_display_patch, create_empty_agent_display,
    };
    use crate::agent::contract::dto::{DisplayPatch, SessionControl, SessionMetadata};
    use crate::agent::contract::session_port::RunEventKind;
    use crate::runtime::channel1::AgentSessionService;
    use po_client::server_access::agent_session::protocol::{
        AgentSessionRequest, AgentSessionResponse,
    };

    let dispatcher = Arc::new(SessionFrameDispatcher::new());
    let d0 = create_empty_agent_display();
    dispatcher
        .register_subscription(
            "/tmp/repo".into(),
            "agent-sess-gap".into(),
            Some("inst-1".into()),
            "sub-gap".into(),
            &make_snapshot("agent-sess-gap", "stream-1", 0, d0.clone()),
        )
        .expect("register baseline");

    let service = AgentSessionService::new(Arc::new(DispatcherAttachExecutor {
        dispatcher: dispatcher.clone(),
        subscription_id: "sub-gap".into(),
    }));
    let AgentSessionResponse::Run { run } = service
        .handle(
            "folder-1",
            AgentSessionRequest::Submit {
                turn: SubmitTurn {
                    request_id: "req-gap-1".into(),
                    provider_id: Some("puppyone-agent".into()),
                    parts: vec![InputPart::Text { text: "Go".into() }],
                    ..Default::default()
                },
            },
        )
        .expect("submit")
    else {
        panic!("expected Run");
    };

    let d_resync1 = make_display(json!({
        "schemaVersion": 1, "sessionState": "active", "lastSequence": 5,
        "history": { "coverage": "complete", "reason": null },
        "displayWindow": { "truncated": false }, "missingRanges": [],
        "messages": [{
            "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
            "text": "Recovered ", "streaming": true, "terminalState": null,
            "sequence": 1, "updatedSequence": 5
        }],
        "activities": [], "approvals": [], "questions": [],
        "turns": [{ "id": "turn-1", "status": "running", "startedAtSequence": 1, "completedAtSequence": null, "partIds": ["m-1"] }],
        "parts": [], "rows": [], "connectionStatus": null,
        "runningTurnId": "turn-1", "terminalState": null, "usage": null,
        "presentation": { "phase": "running", "terminalState": "running", "pendingPrompt": null, "submitting": false, "stopping": false }
    }));
    let d_cont = make_display(json!({
        "schemaVersion": 1, "sessionState": "active", "lastSequence": 6,
        "history": { "coverage": "complete", "reason": null },
        "displayWindow": { "truncated": false }, "missingRanges": [],
        "messages": [{
            "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
            "text": "Recovered seamlessly", "streaming": true, "terminalState": null,
            "sequence": 1, "updatedSequence": 6
        }],
        "activities": [], "approvals": [], "questions": [],
        "turns": [{ "id": "turn-1", "status": "running", "startedAtSequence": 1, "completedAtSequence": null, "partIds": ["m-1"] }],
        "parts": [], "rows": [], "connectionStatus": null,
        "runningTurnId": "turn-1", "terminalState": null, "usage": null,
        "presentation": { "phase": "running", "terminalState": "running", "pendingPrompt": null, "submitting": false, "stopping": false }
    }));
    let d_final = make_display(json!({
        "schemaVersion": 1, "sessionState": "active", "lastSequence": 8,
        "history": { "coverage": "complete", "reason": null },
        "displayWindow": { "truncated": false }, "missingRanges": [],
        "messages": [{
            "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
            "text": "Recovered seamlessly!", "streaming": false, "terminalState": "completed",
            "sequence": 1, "updatedSequence": 8
        }],
        "activities": [], "approvals": [], "questions": [],
        "turns": [{ "id": "turn-1", "status": "completed", "startedAtSequence": 1, "completedAtSequence": 8, "partIds": ["m-1"] }],
        "parts": [], "rows": [], "connectionStatus": null,
        "runningTurnId": null, "terminalState": "completed", "usage": null,
        "presentation": { "phase": "ready", "terminalState": "completed", "pendingPrompt": null, "submitting": false, "stopping": false }
    }));

    let control = RecordingFeedControl::new(vec![
        make_snapshot("agent-sess-gap", "stream-1", 5, d_resync1.clone()),
        {
            let mut final_snapshot =
                make_snapshot("agent-sess-gap", "stream-2", 8, d_final.clone());
            final_snapshot
                .control
                .terminal_outcomes
                .insert("turn-1".into(), "completed".into());
            final_snapshot
        },
    ]);

    // 1. Revision gap (`base_revision: 4 != 0`) triggers ONE-SHOT resync to rev 5.
    dispatcher.handle_frame(
        SessionFrame::Delta {
            subscription_id: "sub-gap".into(),
            stream_id: "stream-1".into(),
            base_revision: 4,
            revision: 5,
            control: Box::new(SessionControl::default()),
            display_patch: DisplayPatch::from_validated_value(json!({})),
            session: Box::new(SessionMetadata {
                id: "agent-sess-gap".into(),
                ..Default::default()
            }),
        },
        &control,
    );
    assert_eq!(*control.resync_calls.lock().unwrap(), 1);

    // 2. Subsequent contiguous Delta (rev 5 -> 6) applies in-memory with ZERO extra resync!
    dispatcher.handle_frame(
        SessionFrame::Delta {
            subscription_id: "sub-gap".into(),
            stream_id: "stream-1".into(),
            base_revision: 5,
            revision: 6,
            control: Box::new(SessionControl::default()),
            display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(
                &d_resync1, &d_cont,
            )),
            session: Box::new(SessionMetadata {
                id: "agent-sess-gap".into(),
                ..Default::default()
            }),
        },
        &control,
    );
    assert_eq!(*control.resync_calls.lock().unwrap(), 1);

    // 3. Explicit `ResyncRequired` triggers ONE-SHOT resync to rev 8 (terminal).
    dispatcher.handle_frame(
        SessionFrame::ResyncRequired {
            subscription_id: "sub-gap".into(),
            stream_id: "stream-2".into(),
            revision: 8,
        },
        &control,
    );
    assert_eq!(*control.resync_calls.lock().unwrap(), 2);

    let AgentSessionResponse::Events { events } = service
        .handle(
            "folder-1",
            AgentSessionRequest::PollEvents {
                run_id: run.id.clone(),
                after_seq: 0,
            },
        )
        .expect("events")
    else {
        panic!("expected Events");
    };
    let deltas: Vec<&str> = events
        .iter()
        .filter_map(|e| match &e.kind {
            RunEventKind::TextDelta { delta } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(deltas, vec!["Recovered ", "seamlessly", "!"]);
    assert!(matches!(
        events.last().map(|e| &e.kind),
        Some(RunEventKind::Terminal { run }) if run.state == DurableRunState::Succeeded && run.assistant_text == "Recovered seamlessly!"
    ));
}

#[test]
fn runtime_agent_executor_streams_incremental_deltas_over_real_russh() {
    use crate::agent::contract::session_port::{RunEventKind, apply_run_event};

    struct StreamingDriver {
        seen_roots: Mutex<Vec<PathBuf>>,
    }

    impl ServerRuntimeDriver for StreamingDriver {
        fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError> {
            Ok(vec![ProviderCapability {
                id: "puppyone-agent".into(),
                display_name: "PuppyOne Agent".into(),
                ..Default::default()
            }])
        }

        fn run_turn(
            &self,
            _: &Path,
            _: &ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            unreachable!("uses start_turn")
        }

        fn resolve_approval(
            &self,
            _: &Path,
            _: &str,
            _: &str,
            _: bool,
        ) -> Result<Option<ServerExecutionOutput>, SessionPortError> {
            Ok(None)
        }

        fn start_turn(
            &self,
            root_path: &Path,
            _ctx: &ServerExecutionContext,
            sink: ServerRunSink,
        ) -> Result<ServerExecutionMode, SessionPortError> {
            self.seen_roots
                .lock()
                .unwrap()
                .push(root_path.to_path_buf());
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(25));
                sink.emit(RunEventKind::TextDelta {
                    delta: "Stream ".into(),
                });
                std::thread::sleep(std::time::Duration::from_millis(25));
                sink.emit(RunEventKind::TextDelta {
                    delta: "ready!".into(),
                });
                sink.finish(DurableRunState::Succeeded, None);
            });
            Ok(ServerExecutionMode::Streaming)
        }

        fn stop_run(&self, _: &Path, _: &str, _: ServerRunSink) -> Result<(), SessionPortError> {
            Ok(())
        }
    }

    let temp = tempfile::tempdir().unwrap();
    let canonical = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let driver = Arc::new(StreamingDriver {
        seen_roots: Mutex::default(),
    });
    let executor = Arc::new(RuntimeAgentExecutor::new(driver.clone()));
    let cloud = fake_with_agent_executor(canonical.clone(), executor);
    let servers = ServerConnections::new(cloud);
    let port = runtime()
        .block_on(servers.agent_session(FOLDER))
        .map(po_client::server_access::agent::RemoteAgentSessionPort::new)
        .expect("Channel 1 port");

    let mut replica = port
        .submit(SubmitTurn {
            request_id: "req-stream-russh-1".into(),
            provider_id: Some("puppyone-agent".into()),
            parts: vec![InputPart::Text {
                text: "Stream test".into(),
            }],
            ..Default::default()
        })
        .expect("immediate submit");
    assert_eq!(replica.state, DurableRunState::Running);
    assert_eq!(replica.sequence, 0);

    let mut observed_chunks = Vec::new();
    while !replica.state.is_terminal() {
        let batch = port
            .poll_events(&replica.id, replica.sequence)
            .expect("long-poll events");
        for ev in &batch {
            if let RunEventKind::TextDelta { delta } = &ev.kind {
                observed_chunks.push(delta.clone());
            }
            apply_run_event(&mut replica, ev);
        }
    }
    assert_eq!(observed_chunks, vec!["Stream ", "ready!"]);
    assert_eq!(replica.assistant_text, "Stream ready!");
    assert_eq!(replica.state, DurableRunState::Succeeded);
    assert_eq!(driver.seen_roots.lock().unwrap().as_slice(), &[canonical]);
}

/// Sends one turn over real russh to a Host whose Channel 1 executor is
/// `turns`, with no window or root set up beforehand, until it ends.
/// Answers how it ended, the shared folder, and the sandbox of the Agent
/// that took the turn (the last one the engine started).
fn remote_turn(turns: RemoteTurns) -> (DurableRunState, PathBuf, Option<PathBuf>) {
    use crate::agent::contract::session_port::apply_run_event;
    let temp = tempfile::tempdir().unwrap();
    let shared_root = temp.path().join("granted-repo");
    std::fs::create_dir_all(&shared_root).unwrap();
    let root = crate::platform::paths::canonical_user_path(&shared_root).unwrap();
    let sandboxes = Sandboxes::default();
    let engine = start_observed_engine(
        temp.path().join("records/chats.sqlite"),
        false,
        sandboxes.clone(),
    );
    let executor = build_remote_agent_executor_with_models(engine.clone(), None, turns);
    let cloud = fake_with_agent_executor(root.clone(), executor);
    let servers = ServerConnections::new(cloud);
    let port = runtime()
        .block_on(servers.agent_session(FOLDER))
        .map(po_client::server_access::agent::RemoteAgentSessionPort::new)
        .expect("Channel 1 port over real russh");

    if turns == RemoteTurns::Guest {
        let denied = port
            .submit(SubmitTurn {
                request_id: "req-guest-change-permission".into(),
                provider_id: Some("codex".into()),
                mode_id: Some(crate::agent::contract::session_port::permission::NEVER.into()),
                parts: vec![InputPart::Text {
                    text: "test".into(),
                }],
                ..SubmitTurn::default()
            })
            .unwrap_err();
        assert_eq!(denied.code, SessionPortErrorCode::InvalidInput);
        assert!(sandboxes.lock().unwrap().is_empty());
    }
    let mut run = port
        .submit(SubmitTurn {
            request_id: "req-remote-turn-1".into(),
            provider_id: Some("codex".into()),
            parts: vec![InputPart::Text {
                text: "Hello from another computer".into(),
            }],
            ..SubmitTurn::default()
        })
        .expect("the turn is accepted");
    while !run.state.is_terminal() {
        for event in port.poll_events(&run.id, run.sequence).expect("events") {
            apply_run_event(&mut run, &event);
        }
    }
    runtime().block_on(engine.shutdown());
    assert_eq!(
        sandboxes.lock().unwrap().len(),
        1,
        "one adapter must execute the turn"
    );
    let sandbox = sandboxes
        .lock()
        .unwrap()
        .last()
        .cloned()
        .expect("an Agent started");
    (run.state, root, sandbox)
}

/// Nothing besides the Host opens the shared folder for its engine: the
/// folder the Host resolved from the active grant is enough for another
/// computer's turn, which runs sandboxed to that folder.
#[test]
fn another_computers_turn_runs_sandboxed_in_the_shared_folder_with_no_window_open() {
    let (state, root, sandbox) = remote_turn(RemoteTurns::Guest);
    assert_eq!(state, DurableRunState::Succeeded);
    assert_eq!(sandbox, Some(root));
}

/// A cloud computer is its owner's alone: a turn the Cloud sends runs
/// with the owner's access (no guest sandbox), so the in-process Built-in
/// Agent may take it.
#[test]
fn a_cloud_computers_turn_runs_as_its_owner() {
    let (state, _root, sandbox) = remote_turn(RemoteTurns::Owner);
    assert_eq!(state, DurableRunState::Succeeded);
    assert_eq!(sandbox, None);
}

/// A engine whose Agent service records conversations into `db_path`. With
/// `resume_fails`, every native resume fails, so only the record can
/// answer a read.
fn start_recording_engine(db_path: PathBuf, resume_fails: bool) -> AgentEngineHandle {
    start_observed_engine(db_path, resume_fails, Arc::default())
}

/// Each Agent that actually executes a turn, by its sandbox folder (none
/// when it runs with its owner's access).
type Sandboxes = Arc<Mutex<Vec<Option<PathBuf>>>>;

/// [`start_recording_engine`] that also notes each Agent's sandbox in `sandboxes`.
fn start_observed_engine(
    db_path: PathBuf,
    resume_fails: bool,
    sandboxes: Sandboxes,
) -> AgentEngineHandle {
    use crate::agent::application::agent_requests::AgentRequests;
    use crate::agent::application::tests::harness::{HarnessOptions, create_service_harness};
    use crate::agent::domain::agent_error::AgentError;
    use crate::agent::bootstrap::engine::{AgentEngineServices, window_root_authorizer};
    use crate::agent::storage::chat_record_store::ChatRecordStore;
    AgentEngineHandle::start(Box::new(move |roots| {
        let harness = create_service_harness(HarnessOptions {
            answer_turns: true,
            chat_records: Some(std::rc::Rc::new(ChatRecordStore::open(db_path))),
            resume_session_error: resume_fails
                .then(|| AgentError::new("The native conversation is gone.")),
            on_answer_turn: Some(std::rc::Rc::new(move |adapter| {
                sandboxes
                    .lock()
                    .unwrap()
                    .push(adapter.options.sandbox_folder_root.clone());
            })),
            ..HarnessOptions::default()
        });
        Ok(AgentEngineServices {
            requests: AgentRequests {
                agent_service: std::rc::Rc::new(harness.service.clone()),
                local_agent_inventory: None,
                authorize_workspace_root: window_root_authorizer(roots),
                resolve_workspace_resource: None,
                attachment_store: None,
                pick_workspace_paths: None,
            },
            service: harness.service,
            attachment_store: None,
        })
    }))
    .expect("host")
}

/// Phase 3 of chat records (ADR-026): another computer reads a conversation
/// from this computer's own `chats.sqlite`. The read starts no CLI here
/// (every native resume fails on the restarted engine), and the reading
/// computer keeps no copy.
#[test]
fn another_computer_reads_a_conversation_from_this_computers_records_without_its_cli() {
    let temp = tempfile::tempdir().unwrap();
    let shared_root = temp.path().join("granted-repo");
    std::fs::create_dir_all(&shared_root).unwrap();
    let root = crate::platform::paths::canonical_user_path(&shared_root).unwrap();
    let root_str = root.to_string_lossy().into_owned();
    let db_path = temp.path().join("machine-a/agent-runtime/chats.sqlite");

    // On this computer (A), its own window records a conversation.
    let engine = start_recording_engine(db_path.clone(), false);
    engine.open_window(1, Box::new(|_event: AgentEvent| {}));
    engine.authorize_roots(1, [root_str.clone()]);
    let created = runtime()
        .block_on(engine.request(
            1,
            AgentRequest::CreateSession(CreateSession {
                root_path: root_str.clone(),
                runtime_id: Some("codex".into()),
                ..CreateSession::default()
            }),
        ))
        .expect("create");
    let AgentResponse::Snapshot(created) = created else {
        panic!("expected a snapshot");
    };
    let session_id = created.session.id.clone();
    runtime()
        .block_on(engine.request(
            1,
            AgentRequest::StartTurn(StartTurn {
                root_path: root_str.clone(),
                session_id: session_id.clone(),
                prompt: "Summarize the shared notes".into(),
                ..StartTurn::default()
            }),
        ))
        .expect("turn");
    runtime().block_on(engine.shutdown());

    // A restarts; its CLI can no longer resume anything. B connects.
    let engine = start_recording_engine(db_path.clone(), true);
    engine.configure_remote_guest(REMOTE_CHANNEL_WINDOW_ID, [root_str.clone()]);
    let executor =
        build_remote_agent_executor_with_models(engine.clone(), None, RemoteTurns::Guest);
    let cloud = fake_with_agent_executor(root.clone(), executor);
    let servers = ServerConnections::new(cloud);
    let port = runtime()
        .block_on(servers.agent_session(FOLDER))
        .map(po_client::server_access::agent::RemoteAgentSessionPort::new)
        .expect("Channel 1 port over real russh");

    let listed = port.list_sessions(10).expect("list");
    assert!(
        listed
            .iter()
            .any(|s| s.id == session_id && s.title.is_some()),
        "B lists A's recorded conversation: {listed:?}"
    );
    let runs = port.get_runs(&session_id).expect("B reads the record");
    assert_eq!(runs.len(), 1, "one recorded turn: {runs:?}");
    assert!(runs[0].prompt.contains("Summarize the shared notes"));
    assert!(
        !runs[0].assistant_text.is_empty(),
        "the recorded answer comes back"
    );
    runtime().block_on(engine.shutdown());

    // Only A keeps the record.
    let copies: Vec<PathBuf> = walk_files(temp.path())
        .into_iter()
        .filter(|p| p.file_name().is_some_and(|n| n == "chats.sqlite"))
        .collect();
    assert_eq!(copies, vec![db_path]);
}

/// A project folder and a records file for a Host that restarts.
fn restartable_server_dirs() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let root = crate::platform::paths::canonical_user_path(&project).unwrap();
    let db_path = temp.path().join("host-data/chats.sqlite");
    (temp, root, db_path)
}

/// This computer's own Channel 1 port onto `engine`, as the app opens it.
fn local_port(
    engine: &AgentEngineHandle,
    root: &Path,
) -> po_client::server_access::agent::RemoteAgentSessionPort {
    let executor = build_local_agent_executor_with_models(engine.clone(), None);
    let servers = ServerConnections::new(fake_with_agent_executor(root.to_path_buf(), executor));
    runtime()
        .block_on(servers.agent_session(FOLDER))
        .map(po_client::server_access::agent::RemoteAgentSessionPort::new)
        .expect("Channel 1 port")
}

/// Sends `text` to Codex in `session` (a new one when `None`) and follows
/// the run until it ends.
fn send_turn(
    port: &(impl AgentSessionPort + RunSource),
    id: &str,
    session: Option<String>,
    text: &str,
) -> crate::agent::contract::session_port::DurableRun {
    use crate::agent::contract::session_port::apply_run_event;
    let mut run = port
        .submit(SubmitTurn {
            request_id: id.into(),
            session_id: session,
            provider_id: Some("codex".into()),
            parts: vec![InputPart::Text { text: text.into() }],
            ..SubmitTurn::default()
        })
        .expect("the turn is accepted");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !run.state.is_terminal() {
        assert!(
            std::time::Instant::now() < deadline,
            "no terminal event: state={:?}, cursor={}",
            run.state,
            run.sequence
        );
        for event in port.poll_events(&run.id, run.sequence).expect("events") {
            apply_run_event(&mut run, &event);
        }
    }
    run
}

/// List and then open the very same conversation, with both Channel 1
/// connections and the original Agent instance still alive (no restart).
#[test]
fn personal_owner_and_local_channel_can_reopen_each_others_live_chats() {
    use crate::agent::contract::session_port::MachineKind;
    use crate::runtime::channel1::AgentSessionService;
    use po_client::server_access::agent::AgentClient;

    for remote_first in [false, true] {
        let (_temp, root, db) = restartable_server_dirs();
        let answers = Sandboxes::default();
        let engine = start_observed_engine(db, false, answers.clone());
        let local_root = root.clone();
        let local = AgentClient::duplex_service(
            Arc::new(AgentSessionService::new_local(
                build_local_agent_executor_with_models(engine.clone(), None),
            )),
            root.to_string_lossy().into_owned(),
            Arc::new(move |_| Some(local_root.clone())),
            MachineKind::Local,
            Some(root.to_string_lossy().into_owned()),
        );
        let executor = build_remote_agent_executor_with_models(
            engine.clone(),
            None,
            RemoteTurns::PersonalOwner,
        );
        let servers =
            ServerConnections::new(fake_with_agent_executor(root.clone(), executor.clone()));
        let remote = AgentClient::remote_ssh(servers, FOLDER.into(), "PC".into());
        let (id, writer, reader) = if remote_first {
            ("phone", &remote, &local)
        } else {
            ("desktop", &local, &remote)
        };
        let first = send_turn(writer, id, None, id);
        assert_eq!(first.state, DurableRunState::Succeeded);
        let sid = first.session_id;
        assert!(reader.list_sessions(10).unwrap().iter().any(|s| s.id == sid));
        reader
            .open_saved_session(&sid, Some("codex"))
            .expect("open a listed, still-live chat");
        let runs = reader.get_runs(&sid).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].assistant_text, format!("Answer to {id}"));
        // Access is not a transfer of ownership, even for the same person.
        let denied = reader.archive_session(sid.clone(), true, false).unwrap_err();
        assert!(denied.message.contains("owned by another window"), "{denied:?}");
        let reply = send_turn(reader, &format!("{id}-reply"), Some(sid.clone()), "Reply");
        assert_eq!(reply.state, DurableRunState::Succeeded, "{reply:?}");
        assert_eq!(reply.session_id, sid);
        let updated = writer.get_runs(&sid).expect("the original window stays attached");
        assert_eq!(updated.len(), 2);
        assert_eq!(updated[1].assistant_text, "Answer to Reply");
        assert_eq!(*answers.lock().unwrap(), vec![None; 2]);

        // The channel pair cannot substitute for a current root grant.
        executor.release_guest_root(&root);
        let attach_error = |dir: &Path| {
            runtime()
                .block_on(engine.request(
                    REMOTE_CHANNEL_WINDOW_ID,
                    AgentRequest::AttachSession(SessionTarget {
                        root_path: dir.to_string_lossy().into_owned(),
                        session_id: sid.clone(),
                        instance_id: None,
                    }),
                ))
                .unwrap_err()
        };
        let revoked = attach_error(&root);
        assert!(revoked.message.contains("open project"), "{revoked:?}");
        let other = tempfile::tempdir().unwrap();
        engine.authorize_roots(
            REMOTE_CHANNEL_WINDOW_ID,
            [other.path().to_string_lossy().into_owned()],
        );
        let wrong = attach_error(other.path());
        assert!(wrong.message.contains("workspace"), "{wrong:?}");
        assert_eq!(local.get_runs(&sid).unwrap().len(), 2);
        runtime().block_on(engine.shutdown());
    }
}

/// The app opens a conversation after this computer's Host restarted, which
/// reads it from the records without starting its CLI, then sends a
/// follow-up. The follow-up resumes the conversation and continues it,
/// instead of reaching a session with no Agent process and failing at once.
#[test]
fn chat_title_rename_without_opening_survives_restart_and_next_turn() {
    let (_temp, root, db_path) = restartable_server_dirs();
    let engine = start_recording_engine(db_path.clone(), false);
    let port = local_port(&engine, &root);
    let sid = send_turn(&port, "title-1", None, "First question").session_id;
    runtime().block_on(engine.shutdown());

    let engine = start_recording_engine(db_path.clone(), false);
    let port = local_port(&engine, &root);
    assert!(port.rename_session(sid.clone(), "   ".into()).is_err());
    assert!(
        port.rename_session(sid.clone(), "bad\nname".into())
            .is_err()
    );
    assert_eq!(
        port.rename_session(sid.clone(), "  My chat  ".into())
            .unwrap(),
        "My chat"
    );
    assert_eq!(port.get_runs(&sid).unwrap().len(), 1);
    assert_eq!(
        port.status(Some(&sid)).record_title.as_deref(),
        Some("My chat")
    );
    assert_eq!(
        port.rename_session(sid.clone(), "Final name".into())
            .unwrap(),
        "Final name"
    );
    assert_eq!(
        port.status(Some(&sid)).record_title.as_deref(),
        Some("Final name")
    );
    let reply = send_turn(&port, "title-2", Some(sid.clone()), "Second question");
    assert_eq!(reply.state, DurableRunState::Succeeded);
    runtime().block_on(engine.shutdown());

    let engine = start_recording_engine(db_path, false);
    let port = local_port(&engine, &root);
    let row = port
        .list_sessions(10)
        .unwrap()
        .into_iter()
        .find(|s| s.id == sid)
        .unwrap();
    assert_eq!(row.title.as_deref(), Some("Final name"));
    assert_eq!(port.get_runs(&sid).unwrap().len(), 2);
    assert_eq!(port.status(Some(&sid)).record_title, row.title);
    runtime().block_on(engine.shutdown());
}

#[test]
fn a_follow_up_in_a_conversation_read_after_a_restart_continues_it() {
    let (_temp, root, db_path) = restartable_server_dirs();

    // Before the restart: one finished turn, recorded.
    let engine = start_recording_engine(db_path.clone(), false);
    let first = send_turn(&local_port(&engine, &root), "req-1", None, "Turn one");
    assert_eq!(first.state, DurableRunState::Succeeded, "{first:?}");
    let session_id = first.session_id.clone();
    runtime().block_on(engine.shutdown());

    // After it: the app reads the conversation, then follows up in it.
    let engine = start_recording_engine(db_path, false);
    let port = local_port(&engine, &root);
    let read = port.get_runs(&session_id).expect("the conversation reads");
    assert_eq!(read.len(), 1, "{read:?}");
    let follow_up = send_turn(&port, "req-2", Some(session_id.clone()), "Turn two");
    assert_eq!(
        (follow_up.state, follow_up.error_code.clone()),
        (DurableRunState::Succeeded, None),
        "the follow-up runs"
    );
    assert_eq!(follow_up.session_id, session_id, "in the same conversation");
    assert_eq!(follow_up.assistant_text, "Answer to Turn two");
    let runs = port.get_runs(&session_id).expect("read again");
    assert_eq!(runs.len(), 2, "both turns: {runs:?}");
    runtime().block_on(engine.shutdown());
}

/// Bypass the tab's own guard: even a stale/older client cannot mislabel
/// a receipt, switch an Agent, or start a replacement under an old ID.
#[test]
fn a_restart_keeps_the_recorded_binding_and_rejects_unknown_continuations() {
    let (_temp, root, db) = restartable_server_dirs();
    let engine = start_recording_engine(db.clone(), false);
    let sid = send_turn(&local_port(&engine, &root), "first", None, "hello").session_id;
    runtime().block_on(engine.shutdown());
    let answers = Sandboxes::default();
    let engine = start_observed_engine(db, false, answers.clone());
    let service = Arc::new(crate::runtime::channel1::AgentSessionService::new(
        build_remote_agent_executor_with_models(engine.clone(), None, RemoteTurns::Guest),
    ));
    let in_folder = |root: PathBuf| {
        po_client::server_access::agent::AgentClient::duplex_service(
            service.clone(),
            FOLDER.into(),
            Arc::new(move |_| Some(root.clone())),
            crate::agent::contract::session_port::MachineKind::RemoteComputer,
            None,
        )
    };
    let client = || in_folder(root.clone());
    let turn = |id: &str, session: &str, provider: Option<&str>| SubmitTurn {
        request_id: id.into(),
        session_id: Some(session.into()),
        provider_id: provider.map(str::to_owned),
        parts: vec![InputPart::Text {
            text: "continue".into(),
        }],
        ..Default::default()
    };
    let new = SubmitTurn {
        session_id: None,
        ..turn("no-agent", "", None)
    };
    assert_eq!(
        client().submit(new).unwrap_err().code,
        SessionPortErrorCode::InvalidInput
    );
    for (request, target, provider, code) in [
        ("blank", " ", "codex", SessionPortErrorCode::InvalidInput),
        (
            "wrong",
            sid.as_str(),
            "puppyone-agent",
            SessionPortErrorCode::Conflict,
        ),
        (
            "missing",
            "missing-saved-session",
            "codex",
            SessionPortErrorCode::NotFound,
        ),
    ] {
        let error = client()
            .submit(turn(request, target, Some(provider)))
            .unwrap_err();
        assert_eq!(error.code, code);
        let receipt = service
            .handle(
                FOLDER,
                po_client::server_access::agent_session::protocol::AgentSessionRequest::Receipt {
                    request_id: request.into(),
                },
            )
            .unwrap();
        assert!(matches!(
            receipt,
            po_client::server_access::agent_session::protocol::AgentSessionResponse::Receipt {
                run: None
            }
        ));
    }
    assert!(answers.lock().unwrap().is_empty());
    let port = client();
    port.get_runs(&sid).unwrap();
    let other = root.join("other");
    std::fs::create_dir(&other).unwrap();
    let error = in_folder(other)
        .submit(turn("wrong-root", &sid, Some("codex")))
        .unwrap_err();
    assert_eq!(error.code, SessionPortErrorCode::Conflict);
    let error = client()
        .submit(turn("wrong-live", &sid, Some("puppyone-agent")))
        .unwrap_err();
    assert_eq!(error.code, SessionPortErrorCode::Conflict);
    let receipt = port.submit(turn("continue", &sid, None)).unwrap();
    assert_eq!(receipt.provider_id.as_deref(), Some("codex"));
    assert_eq!(receipt.session_id, sid);
    assert_eq!(port.list_sessions(10).unwrap().len(), 1);
    runtime().block_on(engine.shutdown());
}

/// A follow-up that cannot reach the Agent says why: the conversation
/// could not be resumed, in the engine's words, not only `Unavailable`.
#[test]
fn a_follow_up_that_cannot_reach_its_agent_says_why() {
    let (_temp, root, db_path) = restartable_server_dirs();
    let engine = start_recording_engine(db_path.clone(), false);
    let first = send_turn(&local_port(&engine, &root), "req-1", None, "Turn one");
    runtime().block_on(engine.shutdown());

    // The restarted Server's CLI can no longer resume anything.
    let engine = start_recording_engine(db_path, true);
    let port = local_port(&engine, &root);
    port.get_runs(&first.session_id)
        .expect("the conversation reads");
    let follow_up = send_turn(&port, "req-2", Some(first.session_id.clone()), "Turn two");
    assert_eq!(follow_up.state, DurableRunState::Failed);
    assert_eq!(follow_up.error_code.as_deref(), Some("Unavailable"));
    assert_eq!(
        follow_up.error_message.as_deref(),
        Some("The native conversation is gone."),
        "the engine's own words"
    );
    runtime().block_on(engine.shutdown());
}

/// A turn the Agent cannot finish says why: the run carries the Agent's
/// own words, this computer's log keeps them, and the conversation read
/// back after a restart still has them.
#[test]
fn a_turn_the_agent_cannot_finish_says_why_live_in_the_log_and_after_a_restart() {
    let (_temp, root, db_path) = restartable_server_dirs();
    let why = "You've hit your usage limit. Try again at 6:00 PM.";
    let engine = start_recording_engine(db_path.clone(), false);
    let failed = send_turn(
        &local_port(&engine, &root),
        "req-1",
        None,
        &format!("Please fail with: {why}"),
    );
    assert_eq!(failed.state, DurableRunState::Failed, "{failed:?}");
    assert_eq!(failed.error_message.as_deref(), Some(why), "live");
    let logged = crate::platform::diagnostics::recorded("[host] run failed");
    assert!(
        logged
            .iter()
            .any(|line| line["fields"]["run"] == failed.id.as_str()
                && line["fields"]["reason"] == why),
        "in the log: {logged:?}"
    );
    runtime().block_on(engine.shutdown());

    let engine = start_recording_engine(db_path, false);
    let runs = local_port(&engine, &root)
        .get_runs(&failed.session_id)
        .expect("the conversation reads");
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0].state, DurableRunState::Failed);
    assert_eq!(
        runs[0].error_message.as_deref(),
        Some(why),
        "after a restart"
    );
    runtime().block_on(engine.shutdown());
}

fn walk_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk_files(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[test]
fn providers_from_inspection_populates_per_model_reasoning_efforts_and_defaults() {
    let inspection =
        |value: serde_json::Value| -> RuntimeInspection { serde_json::from_value(value).unwrap() };
    let catalog = inspection(json!({
        "selectedRuntimeId": "codex",
        "runtimes": [
            {"descriptor": {"id": "codex", "displayName": "Codex"},
             "readiness": {"provider": "codex", "status": "ready", "code": "READY", "message": ""}},
            {"descriptor": {"id": "claude", "displayName": "Claude Code"},
             "readiness": {"provider": "claude", "status": "ready", "code": "READY", "message": ""}},
        ],
        "models": [
            {
                "id": "gpt-5.4",
                "model": "gpt-5.4",
                "displayName": "GPT-5.4",
                "isDefault": true,
                "variants": ["low", "medium", "high"],
                "defaultVariant": "medium"
            }
        ],
    }));
    let offered = providers_from_inspection(&catalog, |id| match id {
        "claude" => Some(inspection(json!({
            "models": [
                {
                    "id": "opus",
                    "model": "opus",
                    "displayName": "Claude Opus",
                    "variants": ["low", "high"],
                    "defaultVariant": "high"
                }
            ]
        }))),
        _ => None,
    });
    assert_eq!(offered.len(), 2);
    assert_eq!(offered[0].models, vec!["gpt-5.4"]);
    assert_eq!(offered[0].model_infos.len(), 1);
    assert_eq!(
        offered[0].efforts_for_model("gpt-5.4"),
        vec!["low", "medium", "high"]
    );
    assert_eq!(
        offered[0].default_effort_for_model("gpt-5.4").as_deref(),
        Some("medium")
    );
    assert_eq!(offered[1].efforts_for_model("opus"), vec!["low", "high"]);
    assert_eq!(
        offered[1].default_effort_for_model("opus").as_deref(),
        Some("high")
    );
}

#[test]
fn runtime_agent_executor_v2_ops_enforce_folder_root_and_delegate_to_driver() {
    use crate::agent::contract::session_port::{
        BackgroundProcessInfo, BackgroundProcessOutput, BackgroundProcessState,
        ModelConnectionsRead, ProviderAccountStatus, StageReferenceInput,
    };

    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let driver = Arc::new(MockDriver::new(false));
    let executor = RuntimeAgentExecutor::new(driver);

    // Missing folder_root must be refused with PermissionDenied on folder-scoped v2 ops.
    assert_eq!(
        executor
            .fork_session(FOLDER, None, "s-1", None)
            .unwrap_err()
            .code,
        SessionPortErrorCode::PermissionDenied
    );
    assert_eq!(
        executor
            .archive_session(FOLDER, None, "s-1", true, false)
            .unwrap_err()
            .code,
        SessionPortErrorCode::PermissionDenied
    );
    assert_eq!(
        executor
            .delete_session(FOLDER, None, "s-1", false)
            .unwrap_err()
            .code,
        SessionPortErrorCode::PermissionDenied
    );
    assert_eq!(
        executor
            .compact_session(FOLDER, None, "s-1")
            .unwrap_err()
            .code,
        SessionPortErrorCode::PermissionDenied
    );
    assert_eq!(
        executor
            .stage_references(FOLDER, None, "ep-1", vec![StageReferenceInput::default()])
            .unwrap_err()
            .code,
        SessionPortErrorCode::PermissionDenied
    );
    assert_eq!(
        executor
            .resolve_workspace_references(FOLDER, None, vec!["README.md".into()])
            .unwrap_err()
            .code,
        SessionPortErrorCode::PermissionDenied
    );
    assert_eq!(
        executor
            .list_background_processes(FOLDER, None, None)
            .unwrap_err()
            .code,
        SessionPortErrorCode::PermissionDenied
    );

    // Valid folder root passes validation and delegates cleanly to default Ok(None).
    assert!(
        executor
            .fork_session(FOLDER, Some(&root), "s-1", None)
            .unwrap()
            .is_none()
    );
    assert!(
        executor
            .list_model_connections(FOLDER, Some(&root), false)
            .unwrap()
            .is_none()
    );
    assert!(
        executor
            .read_account(FOLDER, Some(&root), Some("codex"), false)
            .unwrap()
            .is_none()
    );
    let _: Option<Vec<BackgroundProcessInfo>> = executor
        .list_background_processes(FOLDER, Some(&root), None)
        .unwrap();
    let _: Option<BackgroundProcessOutput> = executor
        .read_background_process_output(FOLDER, Some(&root), "p-1", 0, 1024)
        .unwrap();
    let _: Option<BackgroundProcessInfo> = executor
        .stop_background_process(FOLDER, Some(&root), "p-1", false)
        .unwrap();
    let _ = (
        BackgroundProcessState::Running,
        ModelConnectionsRead::default(),
        ProviderAccountStatus::default(),
    );
}

#[test]
fn engine_driver_v2_ops_work_end_to_end_over_channel1() {
    use crate::agent::contract::session_port::CHANNEL1_PROTOCOL_VERSION;
    use crate::platform::host_budget::{Budget, Exceeded, Role};
    use std::sync::atomic::AtomicBool;

    let temp = tempfile::tempdir().unwrap();
    let shared_root = temp.path().join("granted-repo");
    let other_root = temp.path().join("other-repo");
    std::fs::create_dir_all(&shared_root).unwrap();
    std::fs::create_dir_all(&other_root).unwrap();
    let root = crate::platform::paths::canonical_user_path(&shared_root).unwrap();
    let other_root = crate::platform::paths::canonical_user_path(&other_root).unwrap();
    let root_str = root.to_string_lossy().into_owned();
    let other_str = other_root.to_string_lossy().into_owned();
    let db_path = temp.path().join("host-data/chats.sqlite");

    // Create and record a session on the engine first.
    let engine = start_recording_engine(db_path.clone(), false);
    engine.open_window(1, Box::new(|_event: AgentEvent| {}));
    engine.authorize_roots(1, [root_str.clone()]);
    let created = runtime()
        .block_on(engine.request(
            1,
            AgentRequest::CreateSession(CreateSession {
                root_path: root_str.clone(),
                runtime_id: Some("codex".into()),
                ..CreateSession::default()
            }),
        ))
        .expect("create");
    let AgentResponse::Snapshot(created) = created else {
        panic!("expected snapshot");
    };
    let session_id = created.session.id.clone();
    runtime()
        .block_on(engine.request(
            1,
            AgentRequest::StartTurn(StartTurn {
                root_path: root_str.clone(),
                session_id: session_id.clone(),
                prompt: "Persist this session for archive/unarchive/delete".into(),
                ..StartTurn::default()
            }),
        ))
        .expect("turn");
    runtime().block_on(engine.shutdown());

    // Restart engine with real ModelConnectionService wired into executor.
    let engine = start_recording_engine(db_path, true);
    engine.configure_remote_guest(REMOTE_CHANNEL_WINDOW_ID, [root_str.clone()]);
    let models = ModelConnectionService::new(temp.path().join("host-models"), None);
    let executor =
        build_remote_agent_executor_with_models(engine.clone(), Some(models), RemoteTurns::Guest);
    let cloud = fake_with_agent_executor(root.clone(), executor);
    let servers = ServerConnections::new(cloud);
    let client = runtime()
        .block_on(servers.agent_session(FOLDER))
        .expect("open Channel 1 client");

    // 1. Capabilities advertise protocol v2.
    let caps = runtime().block_on(client.capabilities()).expect("caps");
    assert_eq!(caps.protocol_version, CHANNEL1_PROTOCOL_VERSION);

    // 2. Archive -> hidden by default -> visible when include_archived=true -> Unarchive -> Delete.
    let archived = runtime()
        .block_on(client.archive_session(session_id.clone(), true, false))
        .expect("archive");
    assert!(archived);
    let active = runtime()
        .block_on(client.list_sessions(20))
        .expect("active");
    assert!(!active.iter().any(|s| s.id == session_id));
    let all = runtime()
        .block_on(client.list_sessions_with_options(20, true))
        .expect("all");
    assert!(all.iter().any(|s| s.id == session_id && s.archived));

    let unarchived = runtime()
        .block_on(client.archive_session(session_id.clone(), false, false))
        .expect("unarchive");
    assert!(!unarchived);
    let restored = runtime()
        .block_on(client.list_sessions(20))
        .expect("restored");
    assert!(restored.iter().any(|s| s.id == session_id && !s.archived));

    let (deleted, _) = runtime()
        .block_on(client.delete_session(session_id.clone(), false))
        .expect("delete");
    assert!(deleted);
    let after_del = runtime()
        .block_on(client.list_sessions_with_options(20, true))
        .expect("after del");
    assert!(!after_del.iter().any(|s| s.id == session_id));

    // 3. Model connections read from real ModelConnectionService.
    let conn_read = runtime()
        .block_on(client.list_model_connections(false))
        .expect("model connections");
    assert!(!conn_read.managed.payments_enabled);

    // 4. Background process listing & stop strictly scoped to folder_root!
    let own_key = format!("test-own-{}", uuid::Uuid::new_v4());
    let other_key = format!("test-other-{}", uuid::Uuid::new_v4());
    let terminated = Arc::new(AtomicBool::new(false));
    let own_lease = Budget::global()
        .reserve(&own_key, "win-1", &root_str, "agent")
        .expect("reserve own");
    let term_flag = terminated.clone();
    own_lease.bind_process(std::process::id(), Role::Utility, move |reason| {
        if reason == Exceeded::Terminated {
            term_flag.store(true, Ordering::SeqCst);
        }
    });
    let _other_lease = Budget::global()
        .reserve(&other_key, "win-1", &other_str, "agent")
        .expect("reserve other");

    let procs = runtime()
        .block_on(client.list_background_processes(None))
        .expect("list bg procs");
    assert!(procs.iter().any(|p| p.id == own_key));
    assert!(
        !procs.iter().any(|p| p.id == other_key),
        "other folder's processes must NEVER leak across folder boundaries"
    );

    let err = runtime()
        .block_on(client.stop_background_process(other_key.clone(), false))
        .expect_err("cannot stop another folder's process");
    assert_eq!(err.code, SessionPortErrorCode::NotFound);

    let stopped = runtime()
        .block_on(client.stop_background_process(own_key.clone(), false))
        .expect("stop own process");
    assert_eq!(stopped.state, BackgroundProcessState::Stopping);
    assert!(terminated.load(Ordering::SeqCst));

    drop(own_lease);
    runtime().block_on(engine.shutdown());
}

/// A Server engine running the `claude` and `codex` test runtimes; each
/// runtime discovery it runs is noted in `discoveries`.
fn start_multi_runtime_engine(
    discoveries: crate::agent::application::tests::harness::Discoveries,
) -> AgentEngineHandle {
    use crate::agent::application::agent_requests::AgentRequests;
    use crate::agent::application::tests::harness::create_observed_multi_runtime_harness;
    use crate::agent::bootstrap::engine::{AgentEngineServices, window_root_authorizer};
    AgentEngineHandle::start(Box::new(move |roots| {
        let harness = create_observed_multi_runtime_harness(discoveries);
        Ok(AgentEngineServices {
            requests: AgentRequests {
                agent_service: std::rc::Rc::new(harness.service.clone()),
                local_agent_inventory: None,
                authorize_workspace_root: window_root_authorizer(roots),
                resolve_workspace_resource: None,
                attachment_store: None,
                pick_workspace_paths: None,
            },
            service: harness.service,
            attachment_store: None,
        })
    }))
    .expect("host")
}

/// Asking about one Agent (a model check, a chat bound to it) inspects that
/// Agent alone, past the caches when asked to, and its answer names only
/// that Agent; asking with no Agent still lists every one. A runtime this
/// computer does not have comes back with no provider rather than another
/// Agent's.
#[test]
fn asking_one_agents_capabilities_inspects_that_agent_alone() {
    use crate::runtime::channel1::AgentSessionService;
    use po_client::server_access::agent_session::protocol::{
        AgentSessionRequest as Request, AgentSessionResponse as Response,
    };
    let discoveries = crate::agent::application::tests::harness::Discoveries::default();
    let engine = start_multi_runtime_engine(discoveries.clone());
    let service = AgentSessionService::new_local(build_local_agent_executor_with_models(
        engine.clone(),
        None,
    ));
    let ask = |runtime_id: Option<&str>, refresh: bool| {
        discoveries.lock().unwrap().clear();
        let request = Request::Capabilities {
            catalog: None,
            runtime_id: runtime_id.map(str::to_owned),
            refresh,
        };
        let Response::Capabilities { capabilities } = service.handle(FOLDER, request).unwrap() else {
            panic!("expected capabilities");
        };
        let ids: Vec<String> = capabilities.providers.iter().map(|p| p.id.clone()).collect();
        let inspected: Vec<(String, bool)> = discoveries.lock().unwrap().clone();
        (ids, capabilities.runtime_readiness, inspected)
    };

    let (ids, readiness, inspected) = ask(Some("codex"), false);
    assert_eq!(ids, ["codex"]);
    assert!(
        inspected.iter().all(|(id, _)| id == "codex"),
        "only codex is inspected: {inspected:?}"
    );
    let readiness = readiness.expect("the asked runtime's readiness");
    assert_eq!(
        (readiness.runtime_id.as_deref(), readiness.code.as_str()),
        (Some("codex"), "READY")
    );

    let (_, _, inspected) = ask(Some("codex"), true);
    assert!(
        inspected.contains(&("codex".to_owned(), true)),
        "refresh reaches the runtime's own discovery: {inspected:?}"
    );

    let (ids, _, inspected) = ask(Some("claude"), false);
    assert_eq!(ids, ["claude"]);
    assert!(inspected.iter().all(|(id, _)| id == "claude"), "{inspected:?}");

    let (ids, _, _) = ask(Some("not-installed"), false);
    assert!(ids.is_empty(), "never another Agent's provider: {ids:?}");

    let (mut ids, readiness, _) = ask(None, false);
    ids.sort();
    assert_eq!(ids, ["claude", "codex"]);
    assert!(readiness.is_none());

    for invalid in ["", "  ", &"x".repeat(129)] {
        let refused = service.handle(
            FOLDER,
            Request::Capabilities {
                catalog: None,
                runtime_id: Some(invalid.to_owned()),
                refresh: false,
            },
        );
        assert!(refused.is_err(), "{invalid:?}");
    }
    runtime().block_on(engine.shutdown());
}

#[test]
fn server_catalog_summary_refresh_and_invalidation_are_shared_across_principals() {
    use crate::runtime::channel1::AgentSessionService;
    use po_client::server_access::agent_session::protocol::{
        AgentSessionRequest as Request, AgentSessionResponse as Response,
    };
    let discoveries = crate::agent::application::tests::harness::Discoveries::default();
    let engine = start_multi_runtime_engine(discoveries.clone());
    let revision = CatalogRevision::default();
    let local =
        AgentSessionService::new_local(local_executor(engine.clone(), None, revision.clone()));
    let peer = AgentSessionService::new(remote_executor(
        engine.clone(),
        None,
        RemoteTurns::PersonalOwner,
        revision.clone(),
    ));
    let list = |service: &AgentSessionService, mode, refresh| {
        let request = Request::Capabilities {
            catalog: Some(mode),
            runtime_id: None,
            refresh,
        };
        let Response::Capabilities { capabilities } = service.handle(FOLDER, request).unwrap()
        else {
            panic!("expected catalog");
        };
        capabilities
    };
    let summary = list(&local, AgentCatalogMode::Summary, false);
    assert!(
        discoveries.lock().unwrap().is_empty(),
        "cold summary ran a CLI"
    );
    assert!(summary.providers.is_empty());
    let entries = summary.agent_list.unwrap();
    assert_eq!(entries.len(), 2);
    assert!(
        entries
            .iter()
            .all(|r| r.availability == AgentAvailability::Detected)
    );
    let full = list(&peer, AgentCatalogMode::Detailed, false);
    assert_eq!(full.providers.len(), 2);
    discoveries.lock().unwrap().clear();
    assert_eq!(list(&peer, AgentCatalogMode::Detailed, false), full);
    assert!(discoveries.lock().unwrap().is_empty());
    let changes = revision.subscribe();
    list(&local, AgentCatalogMode::Summary, true);
    assert!(changes.has_changed().unwrap());
    assert!(
        discoveries.lock().unwrap().is_empty(),
        "rescanning installations ran a CLI"
    );
    list(&peer, AgentCatalogMode::Detailed, false);
    assert!(
        discoveries
            .lock()
            .unwrap()
            .iter()
            .any(|(_, refresh)| *refresh)
    );
    runtime().block_on(engine.shutdown());
}

#[test]
fn catalog_never_advertises_missing_mismatched_or_signed_out_inspections_as_ready() {
    let inspection = |v| serde_json::from_value::<RuntimeInspection>(v).unwrap();
    let summary = inspection(
        json!({"runtimes": (["gone","wrong","signed-out","claude","good"].map(|id| json!({
            "descriptor": {"id": id, "displayName": id},
            "readiness":{"status":"ready", "code":"READY","selectable":true}
        })))}),
    );
    let details = HashMap::from([
        (
            "wrong".into(),
            inspection(json!({"selectedRuntimeId":"another"})),
        ),
        (
            "signed-out".into(),
            inspection(json!({"readiness":{"code":"AUTHENTICATION_REQUIRED",
            "message":"private account", "diagnostic":"secret"}})),
        ),
        (
            "claude".into(),
            inspection(json!({"readiness":{"code":"RUNTIME_SETUP_REQUIRED"}})),
        ),
        (
            "good".into(),
            inspection(json!({"selectedRuntimeId":"good"})),
        ),
    ]);
    let catalog = inventory::catalog_from_inspections(&summary, Some(details));
    assert_eq!(catalog.providers.len(), 1);
    assert_eq!(catalog.providers[0].id, "good");
    let rows = catalog.listings.unwrap();
    assert_eq!(rows[0].availability, AgentAvailability::Unavailable);
    assert_eq!(rows[1].availability, AgentAvailability::Unavailable);
    assert_eq!(rows[2].availability, AgentAvailability::SignInRequired);
    assert_eq!(rows[3].availability, AgentAvailability::SignInRequired);
    assert!(rows[3].can_sign_in);
    assert_eq!(rows[4].availability, AgentAvailability::Ready);
    let wire = serde_json::to_string(&rows).unwrap();
    assert!(!wire.contains("secret") && !wire.contains("private account"));
}
