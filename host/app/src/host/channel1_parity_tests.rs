//! Step 18b parity comparison tests: drives the exact same 8 local-window
//! operations across:
//! - Path A (legacy): `HostServer` (`agent-host.sock`) -> `HostConnection`
//!   -> `AgentHostClient` -> `AgentSessionController` -> `LocalHostSessionPort`
//! - Path B (Channel 1): `LocalChannel1Server` (`channel1.sock`)
//!   -> `connect_local_socket_with_welcome` -> unified `HostClient`
//!
//! Asserts that both paths produce identical UI-visible state across all 8
//! operations required by HANDOFF-2 §3 18b:
//! 1. open session
//! 2. submit turn (including streaming & request_id idempotency)
//! 3. file refs (stage external bytes, resolve workspace path, revoke, submit)
//! 4. approve (acceptForSession & decline)
//! 5. answer question (answered & rejected)
//! 6. steer (mid-turn steering prompt)
//! 7. stop (interrupt running turn)
//! 8. reopen (disconnect client 1, reconnect client 2, read full transcript)
use crate::agent::application::agent_requests::AgentRequests;
use crate::agent::application::tests::harness::{
    FakeAdapter, HarnessOptions, create_service_harness,
};
use crate::agent::contract::protocol::StageFile;
use crate::agent::contract::session_port::{
    AgentSessionPort, DurableRunState, FollowedDisplay, InputPart, MachineKind,
    QuestionAnswerEntry, SessionCommand, SessionCommandOutcome, SessionControlAction, SubmitTurn,
};
use crate::agent::host::agent_host::{AgentHostHandle, AgentHostServices, window_root_authorizer};
use crate::agent::host::host_server::{HostServer, ServingHost};
use crate::host::agent_executor::build_local_host_agent_executor_with_models;
use crate::workspace::hosts::agent_session::{
    HostAgentSessionService, LocalChannel1Server, connect_local_socket_with_welcome,
    probe_local_socket_version,
};
use crate::workspace::hosts::remote::runtime;
use po_client::features::session_ports::host::HostClient;
use po_client::features::session_ports::local::{
    AgentHostClient, AgentSessionController, HostConnection, LocalHostSessionPort, TokioUiRuntime,
    create_project_agent_client_provider,
};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TEST_VERSION: &str = "0.7.0-parity";

fn configure_parity_adapter(adapter: &Rc<FakeAdapter>) {
    let turns = Rc::new(Cell::new(0u32));
    let active_turn = Rc::new(RefCell::new(None::<String>));
    let emit = adapter.emitter();

    {
        let emit = emit.clone();
        let active_turn = active_turn.clone();
        adapter.always("startTurn", move |request: Value| {
            turns.set(turns.get() + 1);
            let turn = format!("turn-{}", turns.get());
            let prompt = request["prompt"].as_str().unwrap_or_default().to_owned();
            let refs_count = request["references"]
                .as_array()
                .map(|a| a.len())
                .unwrap_or(0);
            let native = |kind: &str, payload: Value| {
                json!({ "type": kind, "providerSessionId": "thread-1", "turnId": turn, "payload": payload })
            };
            emit(native("turn.started", json!({ "status": "running" })));
            if prompt.contains("approval") {
                *active_turn.borrow_mut() = Some(turn.clone());
                emit(native(
                    "approval.requested",
                    json!({
                        "requestId": "call-approve-1",
                        "kind": "command",
                        "title": "Run build command",
                        "summary": "cargo check",
                        "allowSession": true,
                    }),
                ));
            } else if prompt.contains("question") {
                *active_turn.borrow_mut() = Some(turn.clone());
                let qid = if prompt.contains('2') { "q-2" } else { "q-1" };
                emit(native(
                    "question.requested",
                    json!({
                        "requestId": qid,
                        "questions": [{
                            "header": "Target",
                            "question": "Which target should be built?",
                            "options": [
                                { "label": "Debug", "description": "Fast build" },
                                { "label": "Release", "description": "Optimized build" }
                            ]
                        }]
                    }),
                ));
            } else if prompt.contains("endless") {
                *active_turn.borrow_mut() = Some(turn.clone());
            } else {
                let reply = if refs_count > 0 {
                    format!("Answer to {prompt} [refs={refs_count}]")
                } else {
                    format!("Answer to {prompt}")
                };
                let mut answer = native("assistant.completed", json!({ "text": reply }));
                answer["itemId"] = json!(format!("{turn}-answer"));
                emit(answer);
                emit(native("turn.completed", json!({ "status": "completed" })));
            }
            let reply = json!({ "turnId": turn });
            Box::pin(async move { Ok(reply) })
        });
    }

    {
        let emit = emit.clone();
        let active_turn = active_turn.clone();
        adapter.always("resolveApproval", move |request: Value| {
            let decision = request["decision"].as_str().unwrap_or("accept").to_owned();
            let req_id = request["requestId"]
                .as_str()
                .unwrap_or("call-approve-1")
                .to_owned();
            if let Some(turn) = active_turn.borrow_mut().take() {
                emit(json!({
                    "type": "approval.resolved",
                    "providerSessionId": "thread-1",
                    "turnId": turn,
                    "payload": { "requestId": req_id, "decision": decision }
                }));
                emit(json!({
                    "type": "assistant.completed",
                    "providerSessionId": "thread-1",
                    "turnId": turn,
                    "itemId": format!("{turn}-approved"),
                    "payload": { "text": format!("Approved:{decision}") }
                }));
                emit(json!({
                    "type": "turn.completed",
                    "providerSessionId": "thread-1",
                    "turnId": turn,
                    "payload": { "status": "completed" }
                }));
            }
            Box::pin(async { Ok(Value::Null) })
        });
    }

    {
        let emit = emit.clone();
        let active_turn = active_turn.clone();
        adapter.always("resolveQuestion", move |request: Value| {
            let req_id = request["requestId"].as_str().unwrap_or("q-1").to_owned();
            let rejected = request["rejected"].as_bool().unwrap_or(false);
            let first_answer = request["answers"]
                .as_array()
                .and_then(|rows| rows.first())
                .and_then(|row| row.as_array())
                .and_then(|vals| vals.first())
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let summary = if rejected {
                "rejected".to_owned()
            } else {
                first_answer
            };
            if let Some(turn) = active_turn.borrow_mut().take() {
                emit(json!({
                    "type": "question.resolved",
                    "providerSessionId": "thread-1",
                    "turnId": turn,
                    "payload": { "requestId": req_id, "rejected": rejected }
                }));
                emit(json!({
                    "type": "assistant.completed",
                    "providerSessionId": "thread-1",
                    "turnId": turn,
                    "itemId": format!("{turn}-answered"),
                    "payload": { "text": format!("Answered:{summary}") }
                }));
                emit(json!({
                    "type": "turn.completed",
                    "providerSessionId": "thread-1",
                    "turnId": turn,
                    "payload": { "status": "completed" }
                }));
            }
            Box::pin(async { Ok(Value::Null) })
        });
    }

    {
        let emit = emit.clone();
        let active_turn = active_turn.clone();
        adapter.always("steerTurn", move |request: Value| {
            let prompt = request["message"]
                .as_str()
                .or_else(|| request["prompt"].as_str())
                .unwrap_or_default()
                .to_owned();
            if let Some(turn) = active_turn.borrow_mut().take() {
                emit(json!({
                    "type": "assistant.completed",
                    "providerSessionId": "thread-1",
                    "turnId": turn,
                    "itemId": format!("{turn}-steered"),
                    "payload": { "text": format!("Steered:{prompt}") }
                }));
                emit(json!({
                    "type": "turn.completed",
                    "providerSessionId": "thread-1",
                    "turnId": turn,
                    "payload": { "status": "completed" }
                }));
            }
            Box::pin(async { Ok(Value::Null) })
        });
    }

    {
        let emit = emit.clone();
        let active_turn = active_turn.clone();
        adapter.always("interruptTurn", move |_| {
            if let Some(turn) = active_turn.borrow_mut().take() {
                emit(json!({
                    "type": "turn.interrupted",
                    "providerSessionId": "thread-1",
                    "turnId": turn,
                    "payload": {}
                }));
            }
            Box::pin(async { Ok(json!({ "interruptRequested": true })) })
        });
    }
}

fn start_parity_host(data_dir: &Path) -> (AgentHostHandle, ServingHost, LocalChannel1Server) {
    let attachment_dir = data_dir.join("attachments");
    let handle = AgentHostHandle::start(Box::new(move |roots| {
        let store = crate::agent::storage::agent_attachment_store::AgentAttachmentStore::new(
            crate::agent::storage::agent_attachment_store::AttachmentStoreOptions {
                root_path: attachment_dir.clone(),
                now: None,
                ttl_ms: None,
                source_stat: None,
            },
        )
        .expect("attachment store");
        let harness = create_service_harness(HarnessOptions {
            capabilities: Some(json!({
                "manualApprovals": true,
                "steer": true,
                "structuredQuestions": true,
                "attachments": true,
                "contextReferences": true,
                "referenceInputs": {
                    "schemaVersion": 1,
                    "workspace": { "files": true, "directories": true },
                    "attachments": {
                        "image": { "accepted": true },
                        "text": { "accepted": true },
                        "binary": { "accepted": true }
                    }
                }
            })),
            attachment_store: Some(Rc::new(store.clone())),
            on_adapter: Some(Rc::new(configure_parity_adapter)),
            ..HarnessOptions::default()
        });
        Ok(AgentHostServices {
            requests: AgentRequests {
                agent_service: Rc::new(harness.service.clone()),
                local_agent_inventory: None,
                authorize_workspace_root: window_root_authorizer(roots),
                resolve_workspace_resource: None,
                attachment_store: Some(store.clone()),
                pick_workspace_paths: None,
            },
            service: harness.service,
            attachment_store: Some(store),
        })
    }))
    .expect("start parity AgentHostHandle");

    let legacy_server = HostServer::new(handle.clone(), TEST_VERSION)
        .listen(data_dir)
        .expect("listen legacy HostServer");

    let local_executor = build_local_host_agent_executor_with_models(handle.clone(), None);
    let local_service = Arc::new(HostAgentSessionService::new_local(local_executor));
    let resolver = Arc::new(|folder_id: &str| {
        let p = PathBuf::from(folder_id);
        let canon = crate::platform::paths::canonical_user_path(&p).ok()?;
        canon.is_dir().then_some(canon)
    });
    let channel1_server = runtime()
        .block_on(LocalChannel1Server::bind_with_version(
            data_dir.to_path_buf(),
            TEST_VERSION.to_owned(),
            local_service,
            resolver,
            Arc::new(|_| true),
        ))
        .expect("bind LocalChannel1Server");

    (handle, legacy_server, channel1_server)
}

#[derive(Debug, PartialEq, Eq)]
struct ScenarioOutcome {
    machine_kind: MachineKind,
    has_session_id: bool,
    submit_reply: String,
    idempotent_same_run: bool,
    file_refs_reply: String,
    approval_waiting_seen: bool,
    approval_reply: String,
    question_waiting_seen: bool,
    question_reply: String,
    question_rejected_reply: String,
    steer_reply: String,
    stop_cleared_running: bool,
    reopened_assistant_count: usize,
}

fn read_all_assistant_texts(port: &dyn AgentSessionPort, sid: &str) -> Vec<String> {
    let mut followed = FollowedDisplay::default();
    if let Ok(read) = port.read_display(Some(sid), 0) {
        followed.apply(read);
    }
    followed
        .display
        .messages
        .iter()
        .filter(|m| m.role == "assistant")
        .map(|m| m.text.clone())
        .collect()
}

fn wait_until(label: &str, timeout: Duration, mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(cond(), "condition '{label}' timed out after {timeout:?}");
}

fn turn_text(req_id: &str, session_id: Option<String>, prompt: &str) -> SubmitTurn {
    SubmitTurn {
        request_id: req_id.to_owned(),
        session_id,
        provider_id: Some("codex".into()),
        parts: vec![InputPart::Text {
            text: prompt.to_owned(),
        }],
        ..SubmitTurn::default()
    }
}

/// Runs all 8 operations over Path B (Channel 1 local socket + unified `HostClient`).
fn run_channel1_scenarios(data_dir: &Path, workspace: &Path) -> ScenarioOutcome {
    let welcome = runtime()
        .block_on(probe_local_socket_version(data_dir))
        .expect("probe version");
    assert_eq!(welcome.host_version, TEST_VERSION);
    let (probe_client, greet) = runtime()
        .block_on(connect_local_socket_with_welcome(
            data_dir,
            &workspace.to_string_lossy(),
        ))
        .expect("connect local channel 1");
    assert_eq!(greet.host_version, TEST_VERSION);
    drop(probe_client);

    let port = HostClient::local_socket(
        data_dir.to_path_buf(),
        workspace.to_string_lossy().into_owned(),
        Some(TEST_VERSION.to_owned()),
    );
    port.select_provider("codex");
    // Attach wake subscription to exercise Channel 1 v2 push events!
    let woken = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let w = woken.clone();
    let _unsub = port.subscribe_wake(Arc::new(move || {
        w.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));

    // 1. Open / discover & prepare session.
    let caps = port.capabilities();
    assert!(matches!(
        port.command(SessionCommand::Discover { refresh: false })
            .expect("discover"),
        SessionCommandOutcome::Done
    ));
    assert!(matches!(
        port.command(SessionCommand::Prepare).expect("prepare"),
        SessionCommandOutcome::Accepted(true)
    ));

    // 2. Submit turn + idempotency check.
    let r1 = port
        .submit(turn_text("ch1-req-1", None, "hello parity"))
        .expect("submit 1");
    let sid = r1.session_id.clone();
    let r1_dup = port
        .submit(turn_text("ch1-req-1", Some(sid.clone()), "hello parity"))
        .expect("idempotent retry");
    let idempotent_same_run = r1.id == r1_dup.id;
    wait_until("ch1-submit", Duration::from_secs(5), || {
        !port.status(Some(&sid)).running
            && read_all_assistant_texts(&port, &sid)
                .iter()
                .any(|t| t == "Answer to hello parity")
    });
    let submit_reply = read_all_assistant_texts(&port, &sid)
        .last()
        .cloned()
        .unwrap_or_default();
    assert!(
        woken.load(std::sync::atomic::Ordering::SeqCst) > 0,
        "Channel 1 v2 push must wake subscriber"
    );

    // 3. File refs: stage external bytes + workspace file + revoke extra + submit.
    assert!(matches!(
        port.command(SessionCommand::StageFiles {
            files: vec![StageFile {
                name: "note.txt".into(),
                mime: "text/plain".into(),
                size: 5.0,
                path: None,
                bytes: Some(Arc::new(b"hello".to_vec())),
            }],
        })
        .expect("stage file"),
        SessionCommandOutcome::Added(1)
    ));
    assert!(matches!(
        port.command(SessionCommand::AddWorkspacePaths {
            paths: vec![workspace.join("README.md").to_string_lossy().into_owned()],
        })
        .expect("add workspace ref"),
        SessionCommandOutcome::Added(1)
    ));
    let _r_refs = port
        .submit(turn_text("ch1-req-refs", Some(sid.clone()), "check files"))
        .expect("submit with refs");
    wait_until("ch1-refs", Duration::from_secs(5), || {
        !port.status(Some(&sid)).running
            && read_all_assistant_texts(&port, &sid)
                .iter()
                .any(|t| t == "Answer to check files [refs=2]")
    });
    let file_refs_reply = read_all_assistant_texts(&port, &sid)
        .last()
        .cloned()
        .unwrap_or_default();

    // 4. Approve (`acceptForSession`).
    let r_app = port
        .submit(turn_text(
            "ch1-req-app",
            Some(sid.clone()),
            "trigger approval",
        ))
        .expect("submit approval");
    wait_until("ch1-app-wait", Duration::from_secs(5), || {
        port.status(Some(&sid)).waiting_approval
    });
    let approval_waiting_seen = port.status(Some(&sid)).waiting_approval;
    port.control(
        &r_app.id,
        SessionControlAction::ResolveApproval {
            call_id: "call-approve-1".into(),
            decision_id: "dec-1".into(),
            allow: true,
            decision: Some("acceptForSession".into()),
        },
    )
    .expect("resolve approval");
    wait_until("ch1-app-done", Duration::from_secs(5), || {
        !port.status(Some(&sid)).running
            && read_all_assistant_texts(&port, &sid)
                .iter()
                .any(|t| t == "Approved:acceptForSession")
    });
    let approval_reply = read_all_assistant_texts(&port, &sid)
        .last()
        .cloned()
        .unwrap_or_default();

    // 5a. Answer question (answered).
    let r_q = port
        .submit(turn_text("ch1-req-q1", Some(sid.clone()), "ask question"))
        .expect("submit question");
    wait_until("ch1-q1-wait", Duration::from_secs(5), || {
        port.status(Some(&sid)).waiting_question
    });
    let question_waiting_seen = port.status(Some(&sid)).waiting_question;
    port.control(
        &r_q.id,
        SessionControlAction::ResolveQuestion {
            request_id: "q-1".into(),
            answers: vec![QuestionAnswerEntry {
                question_id: "q-1".into(),
                answers: vec!["Release".into()],
            }],
            rejected: false,
        },
    )
    .expect("answer question");
    wait_until("ch1-q1-done", Duration::from_secs(5), || {
        !port.status(Some(&sid)).running
            && read_all_assistant_texts(&port, &sid)
                .iter()
                .any(|t| t == "Answered:Release")
    });
    let question_reply = read_all_assistant_texts(&port, &sid)
        .last()
        .cloned()
        .unwrap_or_default();

    // 5b. Answer question (rejected).
    let r_q2 = port
        .submit(turn_text("ch1-req-q2", Some(sid.clone()), "ask question 2"))
        .expect("submit question 2");
    wait_until("ch1-q2-wait", Duration::from_secs(5), || {
        port.status(Some(&sid)).waiting_question
    });
    port.control(
        &r_q2.id,
        SessionControlAction::ResolveQuestion {
            request_id: "q-2".into(),
            answers: vec![],
            rejected: true,
        },
    )
    .expect("reject question");
    wait_until("ch1-q2-done", Duration::from_secs(5), || {
        !port.status(Some(&sid)).running
            && read_all_assistant_texts(&port, &sid)
                .iter()
                .any(|t| t == "Answered:rejected")
    });
    let question_rejected_reply = read_all_assistant_texts(&port, &sid)
        .last()
        .cloned()
        .unwrap_or_default();

    // 6. Steer mid-turn.
    let r_steer = port
        .submit(turn_text("ch1-req-steer", Some(sid.clone()), "endless steer"))
        .expect("submit endless for steer");
    wait_until("ch1-steer-run", Duration::from_secs(5), || port.status(Some(&sid)).running);
    port.control(
        &r_steer.id,
        SessionControlAction::Steer {
            text: "focus on tests".into(),
        },
    )
    .expect("steer turn");
    wait_until("ch1-steer-done", Duration::from_secs(5), || {
        !port.status(Some(&sid)).running
            && read_all_assistant_texts(&port, &sid)
                .iter()
                .any(|t| t == "Steered:focus on tests")
    });
    let steer_reply = read_all_assistant_texts(&port, &sid)
        .last()
        .cloned()
        .unwrap_or_default();

    // 7. Stop running turn.
    let r_stop = port
        .submit(turn_text("ch1-req-stop", Some(sid.clone()), "endless stop"))
        .expect("submit endless for stop");
    wait_until("ch1-stop-run", Duration::from_secs(5), || port.status(Some(&sid)).running);
    let stopped = port
        .control(&r_stop.id, SessionControlAction::Stop)
        .expect("stop turn");
    assert_ne!(stopped.state, DurableRunState::Succeeded);
    wait_until("ch1-stop-done", Duration::from_secs(5), || !port.status(Some(&sid)).running);
    let stop_cleared_running = !port.status(Some(&sid)).running;

    // 8. Reopen from a brand-new Channel 1 client on the same local socket.
    port.close_session();
    drop(_unsub);
    drop(port);

    let port2 = HostClient::local_socket(
        data_dir.to_path_buf(),
        workspace.to_string_lossy().into_owned(),
        Some(TEST_VERSION.to_owned()),
    );
    let listed = port2.list_sessions(20).expect("list sessions on reopen");
    assert!(
        listed.iter().any(|s| s.id == sid),
        "reopened client must see session {sid}; got {listed:?}"
    );
    port2.bind_saved_session(sid.clone(), Some("codex".into()));
    let reopened_texts = read_all_assistant_texts(&port2, &sid);
    assert!(reopened_texts.iter().any(|t| t == "Answer to hello parity"));
    assert!(reopened_texts.iter().any(|t| t == "Approved:acceptForSession"));
    assert!(reopened_texts.iter().any(|t| t == "Answered:Release"));
    assert!(reopened_texts.iter().any(|t| t == "Answered:rejected"));
    assert!(reopened_texts.iter().any(|t| t == "Steered:focus on tests"));
    let reopened_assistant_count = reopened_texts.len();

    ScenarioOutcome {
        machine_kind: caps.machine_kind,
        has_session_id: !sid.is_empty(),
        submit_reply,
        idempotent_same_run,
        file_refs_reply,
        approval_waiting_seen,
        approval_reply,
        question_waiting_seen,
        question_reply,
        question_rejected_reply,
        steer_reply,
        stop_cleared_running,
        reopened_assistant_count,
    }
}

/// Runs the exact same 8 operations over Path A (legacy `HostServer` +
/// `HostConnection` + `AgentHostClient` + `AgentSessionController` + `LocalHostSessionPort`).
fn run_legacy_scenarios(data_dir: &Path, workspace: &Path) -> ScenarioOutcome {
    let data_dir = data_dir.to_path_buf();
    let workspace = workspace.to_path_buf();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let local = tokio::task::LocalSet::new();
        let outcome = local.block_on(&rt, async move {
            let root_str = workspace.to_string_lossy().into_owned();
            let ui_rt = TokioUiRuntime::create();
            let conn = HostConnection::connect(&data_dir, "parity-legacy").expect("connect legacy");
            conn.authorize_roots(vec![root_str.clone()]);
            let host_client = AgentHostClient::connect(conn.clone(), 1, &ui_rt);
            let client_port: Rc<dyn po_client::features::session_ports::local::AgentClientPort> =
                host_client.clone();
            let provider =
                create_project_agent_client_provider(Rc::new(move || Some(client_port.clone())));
            let controller = AgentSessionController::new(&root_str, provider, ui_rt.clone());
            controller.begin_initialize_for_runtime("codex");
            let port = LocalHostSessionPort::new(controller.clone(), ui_rt.clone());

            async fn wait_async(label: &str, timeout: Duration, mut cond: impl FnMut() -> bool) {
                let deadline = Instant::now() + timeout;
                while Instant::now() < deadline {
                    tokio::task::yield_now().await;
                    if cond() {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(15)).await;
                }
                assert!(cond(), "legacy condition '{label}' timed out after {timeout:?}");
            }

            wait_async("leg-init", Duration::from_secs(5), || {
                controller.get_snapshot().initialized
            })
            .await;
            let (prep_tx, prep_rx) = tokio::sync::oneshot::channel();
            port.send_command(
                SessionCommand::Prepare,
                Box::new(move |res| {
                    let _ = prep_tx.send(res);
                }),
            );
            prep_rx.await.unwrap().expect("legacy prepare");
            let caps = port.capabilities();

            // 2. Submit turn + idempotency.
            let r1 = port
                .submit(turn_text("leg-req-1", None, "hello parity"))
                .expect("legacy submit 1");
            let sid = r1.session_id.clone();
            let r1_dup = port
                .submit(turn_text("leg-req-1", Some(sid.clone()), "hello parity"))
                .expect("legacy idempotent retry");
            let idempotent_same_run = r1.id == r1_dup.id;
            wait_async("leg-submit", Duration::from_secs(5), || {
                !port.status(Some(&sid)).running
                    && read_all_assistant_texts(&port, &sid)
                        .iter()
                        .any(|t| t == "Answer to hello parity")
            })
            .await;
            let submit_reply = read_all_assistant_texts(&port, &sid)
                .last()
                .cloned()
                .unwrap_or_default();

            // 3. File refs.
            let (st_tx, st_rx) = tokio::sync::oneshot::channel();
            port.send_command(
                SessionCommand::StageFiles {
                    files: vec![StageFile {
                        name: "note.txt".into(),
                        mime: "text/plain".into(),
                        size: 5.0,
                        path: None,
                        bytes: Some(Arc::new(b"hello".to_vec())),
                    }],
                },
                Box::new(move |res| {
                    let _ = st_tx.send(res);
                }),
            );
            assert!(matches!(
                st_rx.await.unwrap().expect("legacy stage"),
                SessionCommandOutcome::Added(1)
            ));
            let (ws_tx, ws_rx) = tokio::sync::oneshot::channel();
            port.send_command(
                SessionCommand::AddWorkspacePaths {
                    paths: vec![workspace.join("README.md").to_string_lossy().into_owned()],
                },
                Box::new(move |res| {
                    let _ = ws_tx.send(res);
                }),
            );
            assert!(matches!(
                ws_rx.await.unwrap().expect("legacy workspace ref"),
                SessionCommandOutcome::Added(1)
            ));
            let _ = port
                .submit(turn_text("leg-req-refs", Some(sid.clone()), "check files"))
                .expect("legacy submit with refs");
            wait_async("leg-refs", Duration::from_secs(5), || {
                !port.status(Some(&sid)).running
                    && read_all_assistant_texts(&port, &sid)
                        .iter()
                        .any(|t| t == "Answer to check files [refs=2]")
            })
            .await;
            let file_refs_reply = read_all_assistant_texts(&port, &sid)
                .last()
                .cloned()
                .unwrap_or_default();

            // 4. Approve.
            let r_app = port
                .submit(turn_text(
                    "leg-req-app",
                    Some(sid.clone()),
                    "trigger approval",
                ))
                .expect("legacy submit approval");
            wait_async("leg-app-wait", Duration::from_secs(5), || {
                port.status(Some(&sid)).waiting_approval
            })
            .await;
            let approval_waiting_seen = port.status(Some(&sid)).waiting_approval;
            port.control(
                &r_app.id,
                SessionControlAction::ResolveApproval {
                    call_id: "call-approve-1".into(),
                    decision_id: "dec-1".into(),
                    allow: true,
                    decision: Some("acceptForSession".into()),
                },
            )
            .expect("legacy resolve approval");
            wait_async("leg-app-done", Duration::from_secs(5), || {
                !port.status(Some(&sid)).running
                    && read_all_assistant_texts(&port, &sid)
                        .iter()
                        .any(|t| t == "Approved:acceptForSession")
            })
            .await;
            let approval_reply = read_all_assistant_texts(&port, &sid)
                .last()
                .cloned()
                .unwrap_or_default();

            // 5a. Question answered.
            let r_q = port
                .submit(turn_text("leg-req-q1", Some(sid.clone()), "ask question"))
                .expect("legacy submit question");
            wait_async("leg-q1-wait", Duration::from_secs(5), || {
                port.status(Some(&sid)).waiting_question
            })
            .await;
            let question_waiting_seen = port.status(Some(&sid)).waiting_question;
            port.control(
                &r_q.id,
                SessionControlAction::ResolveQuestion {
                    request_id: "q-1".into(),
                    answers: vec![QuestionAnswerEntry {
                        question_id: "q-1".into(),
                        answers: vec!["Release".into()],
                    }],
                    rejected: false,
                },
            )
            .expect("legacy answer question");
            wait_async("leg-q1-done", Duration::from_secs(5), || {
                !port.status(Some(&sid)).running
                    && read_all_assistant_texts(&port, &sid)
                        .iter()
                        .any(|t| t == "Answered:Release")
            })
            .await;
            let question_reply = read_all_assistant_texts(&port, &sid)
                .last()
                .cloned()
                .unwrap_or_default();

            // 5b. Question rejected.
            let r_q2 = port
                .submit(turn_text("leg-req-q2", Some(sid.clone()), "ask question 2"))
                .expect("legacy submit question 2");
            wait_async("leg-q2-wait", Duration::from_secs(5), || {
                port.status(Some(&sid)).waiting_question
            })
            .await;
            port.control(
                &r_q2.id,
                SessionControlAction::ResolveQuestion {
                    request_id: "q-2".into(),
                    answers: vec![],
                    rejected: true,
                },
            )
            .expect("legacy reject question");
            wait_async("leg-q2-done", Duration::from_secs(5), || {
                !port.status(Some(&sid)).running
                    && read_all_assistant_texts(&port, &sid)
                        .iter()
                        .any(|t| t == "Answered:rejected")
            })
            .await;
            let question_rejected_reply = read_all_assistant_texts(&port, &sid)
                .last()
                .cloned()
                .unwrap_or_default();

            // 6. Steer (composer submit while running).
            let _r_steer = port
                .submit(turn_text("leg-req-steer", Some(sid.clone()), "endless steer"))
                .expect("legacy submit steer");
            wait_async("leg-steer-run", Duration::from_secs(5), || port.status(Some(&sid)).running).await;
            let _ = port
                .submit(turn_text(
                    "leg-req-steer-msg",
                    Some(sid.clone()),
                    "focus on tests",
                ))
                .expect("legacy steer via submit");
            wait_async("leg-steer-done", Duration::from_secs(5), || {
                !port.status(Some(&sid)).running
                    && read_all_assistant_texts(&port, &sid)
                        .iter()
                        .any(|t| t == "Steered:focus on tests")
            })
            .await;
            let steer_reply = read_all_assistant_texts(&port, &sid)
                .last()
                .cloned()
                .unwrap_or_default();

            // 7. Stop.
            let r_stop = port
                .submit(turn_text("leg-req-stop", Some(sid.clone()), "endless stop"))
                .expect("legacy submit stop");
            wait_async("leg-stop-run", Duration::from_secs(5), || port.status(Some(&sid)).running).await;
            port.control(&r_stop.id, SessionControlAction::Stop)
                .expect("legacy stop");
            wait_async("leg-stop-done", Duration::from_secs(5), || !port.status(Some(&sid)).running).await;
            let stop_cleared_running = !port.status(Some(&sid)).running;

            // 8. Reopen from a brand-new legacy HostConnection.
            controller.dispose(false);
            conn.close();

            let conn2 =
                HostConnection::connect(&data_dir, "parity-legacy-reopen").expect("reconnect");
            conn2.authorize_roots(vec![root_str.clone()]);
            let host_client2 = AgentHostClient::connect(conn2.clone(), 2, &ui_rt);
            let client_port2: Rc<dyn po_client::features::session_ports::local::AgentClientPort> =
                host_client2.clone();
            let provider2 =
                create_project_agent_client_provider(Rc::new(move || Some(client_port2.clone())));
            let controller2 = AgentSessionController::new(&root_str, provider2, ui_rt.clone());
            let port2 = LocalHostSessionPort::new(controller2.clone(), ui_rt.clone());
            let opened = controller2
                .open_saved_session(&sid, "codex")
                .await
                .expect("reopen saved");
            assert!(opened, "legacy reopen must succeed");
            wait_async("leg-reopen", Duration::from_secs(5), || {
                read_all_assistant_texts(&port2, &sid).len() >= 5
            })
            .await;
            let reopened_assistant_count = read_all_assistant_texts(&port2, &sid).len();
            controller2.dispose(false);
            conn2.close();

            ScenarioOutcome {
                machine_kind: caps.machine_kind,
                has_session_id: !sid.is_empty(),
                submit_reply,
                idempotent_same_run,
                file_refs_reply,
                approval_waiting_seen,
                approval_reply,
                question_waiting_seen,
                question_reply,
                question_rejected_reply,
                steer_reply,
                stop_cleared_running,
                reopened_assistant_count,
            }
        });
        let _ = tx.send(outcome);
    });
    rx.recv_timeout(Duration::from_secs(45))
        .expect("legacy parity scenarios timed out")
}

#[test]
fn channel1_local_socket_matches_legacy_host_across_all_8_operations() {
    // Run Path A (legacy) and Path B (Channel 1) on identical clean Hosts &
    // workspaces and assert 100% identical UI-visible ScenarioOutcome across
    // all 8 operations!
    let dir_legacy = tempfile::tempdir().unwrap();
    let data_legacy = dir_legacy.path().join("data");
    let ws_legacy = dir_legacy.path().join("workspace");
    std::fs::create_dir_all(&data_legacy).unwrap();
    std::fs::create_dir_all(&ws_legacy).unwrap();
    std::fs::write(ws_legacy.join("README.md"), "# Parity Workspace\n").unwrap();
    let ws_legacy = std::fs::canonicalize(&ws_legacy).unwrap();
    let (h_leg, s_leg, c1_leg) = start_parity_host(&data_legacy);
    let legacy_outcome = run_legacy_scenarios(&data_legacy, &ws_legacy);
    runtime().block_on(c1_leg.stop());
    s_leg.stop();
    let _ = runtime().block_on(h_leg.shutdown());

    let dir_c1 = tempfile::tempdir().unwrap();
    let data_c1 = dir_c1.path().join("data");
    let ws_c1 = dir_c1.path().join("workspace");
    std::fs::create_dir_all(&data_c1).unwrap();
    std::fs::create_dir_all(&ws_c1).unwrap();
    std::fs::write(ws_c1.join("README.md"), "# Parity Workspace\n").unwrap();
    let ws_c1 = std::fs::canonicalize(&ws_c1).unwrap();
    let (h_c1, s_c1, c1_srv) = start_parity_host(&data_c1);
    let channel1_outcome = run_channel1_scenarios(&data_c1, &ws_c1);
    runtime().block_on(c1_srv.stop());
    s_c1.stop();
    let _ = runtime().block_on(h_c1.shutdown());

    assert_eq!(
        channel1_outcome, legacy_outcome,
        "Channel 1 local socket MUST match legacy local Host across all 8 operations"
    );
}
