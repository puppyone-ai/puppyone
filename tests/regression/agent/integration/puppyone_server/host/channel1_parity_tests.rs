//! Step 18c Channel 1 local-socket end-to-end regression suite across all 8
//! local-window operations (open session, submit + idempotency, file refs,
//! approve `acceptForSession`, answer + reject question, steer, stop, reopen).
//!
//! Note: Side-by-side parity against the retired legacy `HostServer` +
//! `HostConnection` + `AgentSessionController` stack was proved in commit
//! `5895924bf` (Step 18b) before deleting the legacy stack in Step 18c.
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
use crate::host::agent_executor::build_local_host_agent_executor_with_models;
use crate::host::channel1::HostAgentSessionService;
use crate::workspace::hosts::agent_session::{
    LocalChannel1Server, connect_local_socket_with_welcome, probe_local_socket_version,
};
use crate::workspace::hosts::remote::runtime;
use po_client::features::session_ports::host::AgentClient;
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

fn start_parity_host(data_dir: &Path) -> (AgentHostHandle, LocalChannel1Server) {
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

    (handle, channel1_server)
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
    /// The finished first turn started inside the submit window and lasted
    /// no longer than it.
    submit_turn_clocked: bool,
    /// A running turn shows its start and no duration yet.
    live_turn_clocked: bool,
    /// Every reopened turn (read back from the engine's history) has its
    /// own start, and every finished one its duration.
    reopened_turns_clocked: bool,
}

/// Each turn of the session's display: (start, duration, status).
fn turn_clocks(port: &dyn AgentSessionPort, sid: &str) -> Vec<(Option<f64>, Option<f64>, String)> {
    let mut followed = FollowedDisplay::default();
    if let Ok(read) = port.read_display(Some(sid), 0) {
        followed.apply(read);
    }
    followed
        .display
        .turns
        .iter()
        .map(|t| (t.started_at_ms, t.duration_ms, t.status.clone()))
        .collect()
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

/// Runs all 8 operations over Path B (Channel 1 local socket + unified `AgentClient`).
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

    let port = AgentClient::local_socket(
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
    let before_submit = po_contracts::clock::now_ms() as f64;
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
    let after_submit = po_contracts::clock::now_ms() as f64;
    let submit_turn_clocked = matches!(
        turn_clocks(&port, &sid).first(),
        Some((Some(start), Some(duration), _))
            if *start >= before_submit - 1_000.
                && *start <= after_submit
                && *duration >= 0.
                && *duration <= after_submit - before_submit + 1_000.
    );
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
    let live_turn_clocked = matches!(
        turn_clocks(&port, &sid).last(),
        Some((Some(_), None, status)) if status == "running"
    );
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

    let port2 = AgentClient::local_socket(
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
    let mut history = FollowedDisplay::default();
    history.apply(port2.read_display(Some(&sid), 0).expect("reopen display"));
    // Stopping before output preserves one interrupted status slot, not a seventh reply.
    let mut reopened_texts = Vec::new();
    let mut interrupted = Vec::new();
    for message in history
        .display
        .messages
        .iter()
        .filter(|m| m.role == "assistant")
    {
        if message.text.is_empty() {
            assert_eq!(message.terminal_state.as_deref(), Some("interrupted"));
            assert!(!message.streaming);
            interrupted.push(message.turn_id.as_deref());
        } else {
            reopened_texts.push(message.text.clone());
        }
    }
    assert_eq!(interrupted, [Some(r_stop.id.as_str())]);
    assert!(reopened_texts.iter().any(|t| t == "Answer to hello parity"));
    assert!(reopened_texts.iter().any(|t| t == "Approved:acceptForSession"));
    assert!(reopened_texts.iter().any(|t| t == "Answered:Release"));
    assert!(reopened_texts.iter().any(|t| t == "Answered:rejected"));
    assert!(reopened_texts.iter().any(|t| t == "Steered:focus on tests"));
    let reopened_assistant_count = reopened_texts.len();
    let reopened = turn_clocks(&port2, &sid);
    // Each turn's own start: in order, and not one shared stamp.
    let starts: Vec<f64> = reopened.iter().filter_map(|(start, _, _)| *start).collect();
    let reopened_turns_clocked = reopened.len() > 1
        && starts.len() == reopened.len()
        && starts.windows(2).all(|w| w[0] <= w[1])
        && starts.first() < starts.last()
        && reopened
            .iter()
            .all(|(_, duration, status)| status == "running" || duration.is_some());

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
        submit_turn_clocked,
        live_turn_clocked,
        reopened_turns_clocked,
    }
}


#[test]
fn channel1_local_socket_covers_all_8_session_operations() {
    let dir_c1 = tempfile::tempdir().unwrap();
    let data_c1 = dir_c1.path().join("data");
    let ws_c1 = dir_c1.path().join("workspace");
    std::fs::create_dir_all(&data_c1).unwrap();
    std::fs::create_dir_all(&ws_c1).unwrap();
    std::fs::write(ws_c1.join("README.md"), "# Parity Workspace\n").unwrap();
    let ws_c1 = crate::platform::paths::canonical_user_path(&ws_c1).unwrap();
    let (h_c1, c1_srv) = start_parity_host(&data_c1);
    let outcome = run_channel1_scenarios(&data_c1, &ws_c1);
    runtime().block_on(c1_srv.stop());
    runtime().block_on(h_c1.shutdown());

    assert_eq!(
        outcome,
        ScenarioOutcome {
            machine_kind: MachineKind::Local,
            has_session_id: true,
            submit_reply: "Answer to hello parity".into(),
            idempotent_same_run: true,
            file_refs_reply: "Answer to check files [refs=2]".into(),
            approval_waiting_seen: true,
            approval_reply: "Approved:acceptForSession".into(),
            question_waiting_seen: true,
            question_reply: "Answered:Release".into(),
            question_rejected_reply: "Answered:rejected".into(),
            steer_reply: "Steered:focus on tests".into(),
            stop_cleared_running: true,
            reopened_assistant_count: 6,
            submit_turn_clocked: true,
            live_turn_clocked: true,
            reopened_turns_clocked: true,
        }
    );
}

/// A turn walks its workspace once before and once after it runs, both by
/// the Core (Channel 1 leaves artifacts to the engine), and the receipt
/// never waits for a walk, however slow. (This fake engine finishes a
/// "hello" turn inside its start call, so the receipt is timed on a turn
/// that keeps running, as a real Agent's does.)
#[test]
fn a_turn_walks_its_workspace_once_each_way_and_the_receipt_does_not_wait() {
    use crate::workspace::hosts::agent_session::artifact_discovery::scan_observer;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let workspace = dir.path().join("workspace");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(workspace.join("README.md"), "# Walks\n").unwrap();
    let workspace = crate::platform::paths::canonical_user_path(&workspace).unwrap();
    let walk = Duration::from_millis(1_500);
    scan_observer::slow_down(&workspace, walk);

    let (host, server) = start_parity_host(&data);
    let port = AgentClient::local_socket(
        data.clone(),
        workspace.to_string_lossy().into_owned(),
        Some(TEST_VERSION.to_owned()),
    );
    port.select_provider("codex");

    // A turn that keeps running: its receipt comes back while the Core
    // walks the workspace on its own thread.
    let sent = Instant::now();
    let running = port
        .submit(turn_text("walk-1", None, "endless walks"))
        .expect("submit");
    let receipt = sent.elapsed();
    let sid = running.session_id.clone();
    wait_until("the turn runs", Duration::from_secs(5), || port.status(Some(&sid)).running);
    port.control(&running.id, SessionControlAction::Stop)
        .expect("stop");
    wait_until("the turn stops", Duration::from_secs(10), || !port.status(Some(&sid)).running);
    // A receipt and even a stop can beat the background snapshot thread.
    wait_until("the first walk starts", Duration::from_secs(5), || {
        scan_observer::walks(&workspace) >= 1
    });
    let walks_for_stopped_turn = scan_observer::walks(&workspace);

    // A finished turn: one walk before, one after, nothing by Channel 1.
    port.submit(turn_text("walk-2", Some(sid.clone()), "hello walks"))
        .expect("submit");
    wait_until("the walked turn ends", Duration::from_secs(15), || {
        !port.status(Some(&sid)).running
            && read_all_assistant_texts(&port, &sid)
                .iter()
                .any(|t| t == "Answer to hello walks")
    });
    wait_until(
        "both finished-turn walks start",
        Duration::from_secs(5),
        || scan_observer::walks(&workspace) >= walks_for_stopped_turn + 2,
    );
    let walks_for_finished_turn = scan_observer::walks(&workspace) - walks_for_stopped_turn;
    drop(port);
    runtime().block_on(server.stop());
    runtime().block_on(host.shutdown());

    assert!(receipt < walk / 2, "the receipt waited {receipt:?} for a walk");
    assert_eq!(walks_for_stopped_turn, 1, "a stopped turn: the walk before it only");
    assert_eq!(walks_for_finished_turn, 2, "a finished turn: one walk before, one after");
}
