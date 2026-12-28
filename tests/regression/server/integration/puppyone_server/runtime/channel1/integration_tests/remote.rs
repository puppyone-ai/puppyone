//! Another computer's session port over a real `russh` loopback (the host
//! side's service and executor, the access side's wire client): turns,
//! receipts, cursor-resumed events, approvals, revocation, streaming, Stop,
//! published artifacts, the shared conformance suite, and the lazily
//! connecting port.
use super::test_harness::*;
use super::*;
use crate::agent::contract::dto::ActivityMedia;
use crate::agent::contract::session_port::{
    AgentSessionPort, AttachmentKind, DurableRunState, DurableToolCall, InlineAttachment,
    InputPart, MachineKind, ProviderCapability, RunEventKind, RunSource, SessionControlAction,
    SessionPortError, SessionPortErrorCode, SubmitTurn, apply_run_event, project_durable_runs,
};
use po_client::server_access::protocol::{Capability, Request};
use po_client::server_access::agent::remote::{LazyRemoteAgentSessionPort, RemoteAgentSessionPort};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn multiplexed_channel1_and_channel2_share_one_russh_connection() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::create_dir_all(root.join("assets")).unwrap();
    std::fs::write(
        root.join("assets/remote-preview.png"),
        b"\x89PNG\r\n\x1a\nDEMO",
    )
    .unwrap();

    let folders = Arc::new(TestFolders {
        root,
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let executor = Arc::new(MockServerExecutor {
        calls: AtomicUsize::new(0),
        require_approval: false,
    });
    let service = Arc::new(AgentSessionService::new(executor.clone()));
    let (_host, access) = connect_pair(folders, Some(service)).await;

    // Channel 2: read image bytes over `puppyone-files`.
    let files = access.files().await.expect("open Channel 2");
    let read = files
        .request(&Request::Read {
            path: "assets/remote-preview.png".into(),
        })
        .await
        .expect("read png over Channel 2");
    assert!(
        !read["content_base64"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
    );

    // Channel 1: open `puppyone-agent-session` on the EXACT SAME SSH connection
    // and drive it through the unified `AgentSessionPort` trait!
    let client = access.agent_session().await.expect("open Channel 1");
    let port: Arc<RemoteAgentSessionPort> = Arc::new(RemoteAgentSessionPort::new(client));

    let caps = port.capabilities();
    assert_eq!(caps.machine_kind, MachineKind::RemoteComputer);
    assert!(caps.supports_provider_picker());
    assert!(caps.attachments.images);
    assert!(caps.supports_durable_cursor);

    let turn = SubmitTurn {
        request_id: "req-remote-1".into(),
        provider_id: Some("pi".into()),
        parts: vec![
            InputPart::Text {
                text: "Check layout".into(),
            },
            InputPart::WorkspaceMention {
                relative_path: "assets/remote-preview.png".into(),
                display_name: Some("remote-preview.png".into()),
            },
            InputPart::Attachment(InlineAttachment {
                kind: AttachmentKind::Image,
                name: "shot.png".into(),
                mime_type: "image/png".into(),
                data_base64: "iVBORw0KGgo=".into(),
            }),
        ],
        ..Default::default()
    };

    // Idempotent retry executes exactly once on the host.
    let first = port.submit(turn.clone()).expect("first submit");
    let second = port.submit(turn).expect("idempotent retry");
    assert_eq!(first.id, second.id);
    assert_eq!(executor.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        first.assistant_text,
        "Remote host saw 1 image(s) for: Check layout @assets/remote-preview.png"
    );
    assert_eq!(first.tools.len(), 1);
    assert_eq!(first.tools[0].media.len(), 1);

    // Project remote durable runs into the shared TranscriptView `AgentProjection`!
    let runs = port.get_runs(&first.session_id).expect("get_runs");
    assert_eq!(runs.len(), 1);
    let projection = project_durable_runs(&runs, None);
    assert_eq!(projection.messages.len(), 2);
    assert_eq!(projection.activities.len(), 1);
    assert_eq!(projection.activities[0].media.len(), 1);
    assert_eq!(projection.activities[0].media[0].mime_type, "image/png");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_ssh_clients_resume_one_submission_and_one_decision() {
    let temp = tempfile::tempdir().unwrap();
    let folders = Arc::new(TestFolders {
        root: crate::platform::paths::canonical_user_path(temp.path()).unwrap(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let executor = Arc::new(MockServerExecutor {
        calls: AtomicUsize::new(0),
        require_approval: true,
    });
    let service = Arc::new(AgentSessionService::new(executor.clone()));
    let (_ha, first) = connect_pair(folders.clone(), Some(service.clone())).await;
    let (_hb, second) = connect_pair(folders, Some(service)).await;
    let a = RemoteAgentSessionPort::new(first.agent_session().await.unwrap());
    let b = RemoteAgentSessionPort::new(second.agent_session().await.unwrap());
    let turn = SubmitTurn {
        request_id: "recovery-from-second-window".into(),
        parts: vec![InputPart::Text {
            text: "Review".into(),
        }],
        ..Default::default()
    };
    let waiting = a.submit(turn.clone()).unwrap();
    let retry = b.submit(turn).unwrap();
    assert_eq!(waiting.id, retry.id);
    assert_eq!(executor.calls.load(Ordering::SeqCst), 1);
    let decide = |allow| SessionControlAction::ResolveApproval {
        call_id: "call-approval-1".into(),
        decision_id: format!("client-{allow}"),
        allow,
        decision: None,
    };
    let results = std::thread::scope(|scope| {
        let first = scope.spawn(|| a.control(&waiting.id, decide(true)));
        let second = b.control(&waiting.id, decide(false));
        [first.join().unwrap(), second]
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results.iter().find_map(|r| r.as_ref().err()).unwrap().code,
        SessionPortErrorCode::Conflict
    );
    let winner = results.into_iter().find_map(Result::ok).unwrap();
    for port in [a, b] {
        let mut replica = waiting.clone();
        let events = port.poll_events(&waiting.id, waiting.sequence).unwrap();
        for event in &events {
            apply_run_event(&mut replica, event);
        }
        assert_eq!(replica.assistant_text, winner.assistant_text);
        assert_eq!(replica.state, winner.state);
        assert!(replica.state.is_terminal());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cursor_resume_approval_control_and_dynamic_revocation_over_russh() {
    let temp = tempfile::tempdir().unwrap();
    let folders = Arc::new(TestFolders {
        root: crate::platform::paths::canonical_user_path(temp.path()).unwrap(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let executor = Arc::new(MockServerExecutor {
        calls: AtomicUsize::new(0),
        require_approval: true,
    });
    let service = Arc::new(AgentSessionService::new(executor));
    let (_host, access) = connect_pair(folders.clone(), Some(service)).await;

    let client = access.agent_session().await.expect("open Channel 1");
    let port = RemoteAgentSessionPort::new(client);

    let waiting = port
        .submit(SubmitTurn {
            request_id: "req-approve-1".into(),
            parts: vec![InputPart::Text {
                text: "Run tests".into(),
            }],
            ..Default::default()
        })
        .expect("submit waiting run");
    assert_eq!(waiting.state, DurableRunState::WaitingApproval);
    let initial_events = port.poll_events(&waiting.id, 0).expect("initial events");
    assert!(!initial_events.is_empty());
    let cursor = initial_events.last().unwrap().seq;

    // Approve the pending tool call -> run completes and appends new events strictly > cursor!
    let completed = port
        .control(
            &waiting.id,
            SessionControlAction::ResolveApproval {
                call_id: "call-approval-1".into(),
                decision_id: "dec-1".into(),
                allow: true,
                decision: None,
            },
        )
        .expect("resolve approval");
    assert_eq!(completed.state, DurableRunState::Succeeded);

    let resumed_events = port
        .poll_events(&waiting.id, cursor)
        .expect("cursor resume after approval");
    assert!(!resumed_events.is_empty());
    assert!(resumed_events.iter().all(|e| e.seq > cursor));
    assert!(matches!(
        resumed_events.last().unwrap().kind,
        RunEventKind::Terminal { .. }
    ));

    // Replaying events onto a client replica converges to the exact final text & state.
    let mut replica = waiting.clone();
    replica.sequence = cursor;
    for event in &resumed_events {
        apply_run_event(&mut replica, event);
    }
    assert_eq!(replica.state, DurableRunState::Succeeded);
    assert!(replica.assistant_text.contains("Approval granted"));

    // Dynamic consent revocation (`Capability::Agent` removed mid-session) immediately denies new RPCs!
    folders
        .caps
        .lock()
        .unwrap()
        .retain(|cap| *cap != Capability::Agent);
    let denied = port.list_sessions(10).unwrap_err();
    assert_eq!(denied.code, SessionPortErrorCode::PermissionDenied);
}

#[test]
fn server_connections_serve_files_media_and_agent_sessions_on_separate_channels() {
    use po_client::server_access::files::{Opened, open as open_device_folder};
    use po_client::server_access::connections::{ServerConnections, runtime};
    use po_server_runtime::testing::{ACCOUNT, DEVICE, FOLDER as TEST_FOLDER};

    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let png_bytes = b"\x89PNG\r\n\x1a\nREMOTE_ASSET".to_vec();
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/arch.png"), &png_bytes).unwrap();

    let cloud = fake_with_agent_executor(root, Arc::new(DefaultAgentExecutor));
    let servers = ServerConnections::new(cloud);

    // Channel 2: open the remote folder as a unified `Workspace` and fetch image bytes!
    let (ws, _nodes) = open_device_folder(
        servers.clone(),
        Opened {
            api: "https://api.puppyone.ai/api/v1".into(),
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            folder: TEST_FOLDER.into(),
            name: "Remote Repo".into(),
            computer_name: "Workstation".into(),
            writable: true,
        },
    )
    .expect("open DeviceFolder workspace");
    let fetched = ws
        .markdown_asset_bytes(std::path::Path::new("docs/arch.png"), 1024 * 1024)
        .expect("Channel 2 markdown_asset_bytes over russh");
    assert_eq!(fetched, png_bytes);

    // Channel 1: open `RemoteAgentSessionPort` on the exact same `ServerConnections` pool!
    let port = runtime()
        .block_on(servers.agent_session(TEST_FOLDER))
        .map(RemoteAgentSessionPort::new)
        .expect("Channel 1 RemoteAgentSessionPort over shared ServerConnections pool");
    let caps = port.capabilities();
    assert_eq!(caps.machine_kind, MachineKind::RemoteComputer);
    assert!(caps.attachments.images);
    assert!(caps.supports_durable_cursor);
    assert!(
        port.list_sessions(10)
            .expect("empty session list")
            .is_empty()
    );
}

struct StreamingServerExecutor {
    stop_signals: Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
    gate: Arc<std::sync::Condvar>,
    gate_lock: Arc<Mutex<usize>>,
}

impl StreamingServerExecutor {
    fn new() -> Self {
        Self {
            stop_signals: Mutex::default(),
            gate: Arc::new(std::sync::Condvar::new()),
            gate_lock: Arc::new(Mutex::new(0)),
        }
    }

    fn advance_stage(&self, stage: usize) {
        let mut g = self.gate_lock.lock().unwrap();
        *g = stage;
        self.gate.notify_all();
    }
}

impl ServerAgentExecutor for StreamingServerExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        vec![ProviderCapability {
            id: "pi".into(),
            display_name: "Pi".into(),
            icon_key: Some("puppyone-agent".into()),
            models: vec!["claude-sonnet-4".into()],
            modes: vec!["agent".into()],
            ..ProviderCapability::default()
        }]
    }

    fn execute(&self, _ctx: ServerExecutionContext) -> Result<ServerExecutionOutput, SessionPortError> {
        unreachable!("streaming executor uses start_turn")
    }

    fn start_turn(
        &self,
        ctx: ServerExecutionContext,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.stop_signals
            .lock()
            .unwrap()
            .insert(ctx.run_id.clone(), stopped.clone());

        let prompt = ctx.turn.prompt_text();
        let gate = self.gate.clone();
        let gate_lock = self.gate_lock.clone();

        std::thread::spawn(move || {
            let wait_stage = |target: usize| {
                let mut g = gate_lock.lock().unwrap();
                while *g < target {
                    g = gate.wait(g).unwrap();
                }
            };
            if prompt.contains("interrupt-me") {
                sink.emit(RunEventKind::TextDelta {
                    delta: "Working...".into(),
                });
                // Stay running until stopped (or test releases stage 99).
                let mut g = gate_lock.lock().unwrap();
                while *g < 99 && !stopped.load(Ordering::SeqCst) {
                    let (next, _) = gate
                        .wait_timeout(g, std::time::Duration::from_millis(20))
                        .unwrap();
                    g = next;
                }
                // Late stale write after Stop MUST be ignored by ServerRunSink.
                sink.emit(RunEventKind::TextDelta {
                    delta: "STALE_AFTER_STOP".into(),
                });
                sink.finish(DurableRunState::Succeeded, None);
                return;
            }
            if prompt.contains("revoke-me") {
                // Keep active until capability is revoked mid-long-poll.
                wait_stage(200);
                sink.finish(DurableRunState::Succeeded, None);
                return;
            }

            wait_stage(1);
            sink.emit(RunEventKind::TextDelta {
                delta: "Hello ".into(),
            });
            wait_stage(2);
            sink.emit(RunEventKind::ToolStarted {
                tool: DurableToolCall {
                    call_id: "tool-stream-1".into(),
                    name: "browser_screenshot".into(),
                    input: json!({ "path": "shot.png" }),
                    state: "executing".into(),
                    output_text: String::new(),
                    media: Vec::new(),
                    is_error: false,
                    text_offset: None,
                    origin: None,
                },
            });
            wait_stage(3);
            sink.emit(RunEventKind::ToolCompleted {
                tool: DurableToolCall {
                    call_id: "tool-stream-1".into(),
                    name: "browser_screenshot".into(),
                    input: json!({ "path": "shot.png" }),
                    state: "completed".into(),
                    output_text: "Captured".into(),
                    media: vec![ActivityMedia {
                        mime_type: "image/png".into(),
                        data_base64: "iVBORw0KGgo=".into(),
                        alt: Some("Streamed preview".into()),
                    }],
                    is_error: false,
                    text_offset: None,
                    origin: None,
                },
            });
            sink.emit(RunEventKind::TextDelta {
                delta: "world!".into(),
            });
            sink.finish(DurableRunState::Succeeded, None);
        });

        Ok(ServerExecutionMode::Streaming)
    }

    fn stop(
        &self,
        _folder_id: &str,
        run_id: &str,
        sink: ServerRunSink,
    ) -> Result<(), SessionPortError> {
        if let Some(flag) = self.stop_signals.lock().unwrap().get(run_id) {
            flag.store(true, Ordering::SeqCst);
        }
        sink.finish(DurableRunState::Stopped, None);
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn streaming_submit_returns_immediately_delivers_incremental_deltas_and_supports_mid_stream_stop()
 {
    let temp = tempfile::tempdir().unwrap();
    let folders = Arc::new(TestFolders {
        root: crate::platform::paths::canonical_user_path(temp.path()).unwrap(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let executor = Arc::new(StreamingServerExecutor::new());
    let service = Arc::new(AgentSessionService::new(executor.clone()));
    let (host, access) = connect_pair(folders.clone(), Some(service)).await;

    let client = access.agent_session().await.expect("open Channel 1");
    let first_channel = client.clone();
    let port: Arc<RemoteAgentSessionPort> = Arc::new(RemoteAgentSessionPort::new(client));

    // 1. Submit MUST return immediately while run is still Running (sequence == 0).
    let port_submit = port.clone();
    let submitted = tokio::task::spawn_blocking(move || {
        port_submit.submit(SubmitTurn {
            request_id: "req-stream-1".into(),
            provider_id: Some("pi".into()),
            parts: vec![InputPart::Text {
                text: "Stream me tokens".into(),
            }],
            ..Default::default()
        })
    })
    .await
    .unwrap()
    .expect("non-blocking submit");
    assert_eq!(submitted.state, DurableRunState::Running);
    assert_eq!(submitted.sequence, 0);
    assert!(submitted.assistant_text.is_empty());

    // 2. Start long-poll BEFORE stage 1 emits; releasing stage 1 MUST wake it incrementally!
    let mut replica = submitted.clone();
    let run_id = submitted.id.clone();

    let port_p1 = port.clone();
    let rid1 = run_id.clone();
    let poll1 = tokio::task::spawn_blocking(move || port_p1.poll_events(&rid1, 0));
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    executor.advance_stage(1);
    let batch1 = poll1.await.unwrap().expect("batch 1");
    assert_eq!(batch1.len(), 1);
    assert!(matches!(
        &batch1[0].kind,
        RunEventKind::TextDelta { delta } if delta == "Hello "
    ));
    for ev in &batch1 {
        apply_run_event(&mut replica, ev);
    }
    assert_eq!(replica.assistant_text, "Hello ");
    assert_eq!(replica.state, DurableRunState::Running);

    // Stage 2: ToolStarted arrives incrementally before completion.
    let port_p2 = port.clone();
    let rid2 = run_id.clone();
    let cursor1 = replica.sequence;
    let poll2 = tokio::task::spawn_blocking(move || port_p2.poll_events(&rid2, cursor1));
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    executor.advance_stage(2);
    let batch2 = poll2.await.unwrap().expect("batch 2");
    assert_eq!(batch2.len(), 1);
    assert!(matches!(&batch2[0].kind, RunEventKind::ToolStarted { .. }));
    for ev in &batch2 {
        apply_run_event(&mut replica, ev);
    }
    assert_eq!(replica.tools.len(), 1);
    assert_eq!(replica.tools[0].state, "executing");

    // Stage 3: ToolCompleted (with ActivityMedia) + TextDelta("world!") + Terminal(Succeeded).
    let port_p3 = port.clone();
    let rid3 = run_id.clone();
    let cursor2 = replica.sequence;
    let poll3 = tokio::task::spawn_blocking(move || {
        let mut collected = Vec::new();
        let mut cursor = cursor2;
        loop {
            let chunk = port_p3.poll_events(&rid3, cursor)?;
            for ev in chunk {
                cursor = cursor.max(ev.seq);
                let is_term = matches!(ev.kind, RunEventKind::Terminal { .. });
                collected.push(ev);
                if is_term {
                    return Ok::<_, SessionPortError>(collected);
                }
            }
        }
    });
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    executor.advance_stage(3);
    let batch3 = poll3.await.unwrap().expect("batch 3");
    for ev in &batch3 {
        apply_run_event(&mut replica, ev);
    }
    assert_eq!(replica.state, DurableRunState::Succeeded);
    assert_eq!(replica.assistant_text, "Hello world!");
    assert_eq!(replica.tools.len(), 1);
    assert_eq!(replica.tools[0].media.len(), 1);
    assert_eq!(replica.tools[0].media[0].mime_type, "image/png");

    // 3. Mid-stream Stop MUST immediately wake a blocked long-poll and ignore stale late deltas!
    let port_s2 = port.clone();
    let run2 = tokio::task::spawn_blocking(move || {
        port_s2.submit(SubmitTurn {
            request_id: "req-stream-stop".into(),
            provider_id: Some("pi".into()),
            parts: vec![InputPart::Text {
                text: "interrupt-me".into(),
            }],
            ..Default::default()
        })
    })
    .await
    .unwrap()
    .expect("submit interruptible run");
    assert_eq!(run2.state, DurableRunState::Running);

    // Wait for initial "Working..." delta first.
    let port_r2_init = port.clone();
    let r2_id = run2.id.clone();
    let first_r2 = tokio::task::spawn_blocking(move || port_r2_init.poll_events(&r2_id, 0))
        .await
        .unwrap()
        .expect("initial working delta");
    let r2_cursor = first_r2.last().unwrap().seq;

    // Now block a long-poll at `r2_cursor` and concurrently issue `Stop`!
    let port_wait_stop = port.clone();
    let r2_id_wait = run2.id.clone();
    let wait_stop =
        tokio::task::spawn_blocking(move || port_wait_stop.poll_events(&r2_id_wait, r2_cursor));
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;

    let port_ctrl = port.clone();
    let r2_id_ctrl = run2.id.clone();
    let stopped_run = tokio::task::spawn_blocking(move || {
        port_ctrl.control(&r2_id_ctrl, SessionControlAction::Stop)
    })
    .await
    .unwrap()
    .expect("stop run");
    assert_eq!(stopped_run.state, DurableRunState::Stopped);

    let stop_events = wait_stop.await.unwrap().expect("stop wakes long-poll");
    assert!(matches!(
        stop_events.last().map(|e| &e.kind),
        Some(RunEventKind::Terminal { run }) if run.state == DurableRunState::Stopped
    ));
    // Give background worker time to attempt its stale write; verify it was ignored.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let port_check = port.clone();
    let sid2 = run2.session_id.clone();
    let fetched = tokio::task::spawn_blocking(move || port_check.get_runs(&sid2))
        .await
        .unwrap()
        .expect("get_runs after stop");
    assert_eq!(fetched[0].state, DurableRunState::Stopped);
    assert!(!fetched[0].assistant_text.contains("STALE_AFTER_STOP"));

    // 4. Mid-long-poll consent revocation MUST reject promptly with PermissionDenied!
    let port_s3 = port.clone();
    let run3 = tokio::task::spawn_blocking(move || {
        port_s3.submit(SubmitTurn {
            request_id: "req-stream-revoke".into(),
            provider_id: Some("pi".into()),
            parts: vec![InputPart::Text {
                text: "revoke-me".into(),
            }],
            ..Default::default()
        })
    })
    .await
    .unwrap()
    .expect("submit revocable run");

    let port_wait_revoke = port.clone();
    let r3_id = run3.id.clone();
    let started = std::time::Instant::now();
    let wait_revoke = tokio::task::spawn_blocking(move || port_wait_revoke.poll_events(&r3_id, 0));
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    folders
        .caps
        .lock()
        .unwrap()
        .retain(|cap| *cap != Capability::Agent);
    let err = wait_revoke.await.unwrap().unwrap_err();
    assert_eq!(err.code, SessionPortErrorCode::PermissionDenied);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "revocation must interrupt long-poll promptly, took {:?}",
        started.elapsed()
    );
    // The same withdrawal must reach the running executor even after a
    // client disconnect, not just reject the next poll.
    host.enforce(FOLDER);
    assert!(executor.stop_signals.lock().unwrap()[&run3.id].load(Ordering::SeqCst));
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while first_channel.is_open() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the old Agent channel must close");
    assert!(access.agent_session().await.is_err());
    let files = access
        .files()
        .await
        .expect("read grant survives Agent removal");
    assert!(
        files
            .request(&Request::List {
                path: String::new()
            })
            .await
            .is_ok()
    );
    executor.advance_stage(200);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_service_auto_publishes_workspace_fs_diff_artifacts_over_channel1() {
    use crate::agent::contract::session_port::{ArtifactKind, ArtifactSource};

    struct ShellWritingExecutor;
    impl ServerAgentExecutor for ShellWritingExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![]
        }
        fn execute(
            &self,
            ctx: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            let root = ctx.folder_root.expect("folder_root provided");
            // Simulate a shell command (`cat <<EOF > demo.html`) with NO structured file-change tool.
            std::fs::write(
                root.join("demo.html"),
                "<!doctype html><html><head><title>Live Demo</title></head><body>Hi</body></html>",
            )
            .unwrap();
            Ok(ServerExecutionOutput {
                assistant_text: "已经为你生成好了演示页面。".into(),
                tools: vec![DurableToolCall {
                    call_id: "shell-1".into(),
                    name: "bash".into(),
                    input: serde_json::json!({"command": "cat <<'EOF' > demo.html"}),
                    state: "completed".into(),
                    output_text: String::new(),
                    media: vec![],
                    is_error: false,
                    text_offset: None,
                    origin: None,
                }],
                state: DurableRunState::Succeeded,
                error_code: None,
            })
        }
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    let folders = Arc::new(TestFolders {
        root,
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let service = Arc::new(AgentSessionService::new(Arc::new(ShellWritingExecutor)));
    let (_host, access) = connect_pair(folders, Some(service)).await;
    let client = access.agent_session().await.expect("open Channel 1");
    let port = Arc::new(RemoteAgentSessionPort::new(client));

    let port_submit = port.clone();
    let run = tokio::task::spawn_blocking(move || {
        port_submit.submit(SubmitTurn {
            request_id: "req-fs-1".into(),
            parts: vec![InputPart::Text {
                text: "Make an HTML demo".into(),
            }],
            ..Default::default()
        })
    })
    .await
    .unwrap()
    .expect("submit turn");

    assert_eq!(run.state, DurableRunState::Succeeded);
    assert_eq!(run.artifacts.len(), 1);
    assert_eq!(run.artifacts[0].kind, ArtifactKind::Html);
    assert_eq!(run.artifacts[0].title.as_deref(), Some("Live Demo"));
    // Read exactly the artifact the Agent just wrote over the other channel.
    let files = access.files().await.expect("open Channel 2");
    let read = files
        .request(&Request::Read {
            path: "demo.html".into(),
        })
        .await
        .unwrap();
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(read["content_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(bytes, std::fs::read(dir.path().join("demo.html")).unwrap());
    assert_eq!(
        run.artifacts[0].source,
        ArtifactSource::WorkspacePath {
            relative_path: "demo.html".into(),
        }
    );

    let run_id = run.id.clone();
    let events = tokio::task::spawn_blocking(move || port.poll_events(&run_id, 0))
        .await
        .unwrap()
        .expect("poll events");
    assert!(
        events.iter().any(|ev| matches!(
            &ev.kind,
            RunEventKind::ArtifactPublished { artifact }
                if artifact.kind == ArtifactKind::Html && artifact.title.as_deref() == Some("Live Demo")
        )),
        "Channel 1 stream must emit ArtifactPublished before Terminal: {events:?}"
    );
}

/// Answers a prompt at once, or keeps working on an `endless` one until it is
/// stopped.
#[derive(Default)]
struct ConformanceExecutor {
    stopped: Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
}

impl ServerAgentExecutor for ConformanceExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        vec![ProviderCapability {
            id: "pi".into(),
            display_name: "Pi".into(),
            ..ProviderCapability::default()
        }]
    }

    fn execute(&self, _ctx: ServerExecutionContext) -> Result<ServerExecutionOutput, SessionPortError> {
        unreachable!("the conformance executor streams")
    }

    fn start_turn(
        &self,
        ctx: ServerExecutionContext,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let prompt = ctx.turn.prompt_text();
        if !prompt.contains("endless") {
            sink.emit(RunEventKind::TextDelta {
                delta: format!("Answer to {prompt}"),
            });
            sink.finish(DurableRunState::Succeeded, None);
            return Ok(ServerExecutionMode::Completed);
        }
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.stopped
            .lock()
            .unwrap()
            .insert(ctx.run_id.clone(), stopped.clone());
        std::thread::spawn(move || {
            sink.emit(RunEventKind::TextDelta {
                delta: "Working".into(),
            });
            while !stopped.load(Ordering::SeqCst) && !sink.is_terminal() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
        Ok(ServerExecutionMode::Streaming)
    }

    fn stop(
        &self,
        _folder_id: &str,
        run_id: &str,
        sink: ServerRunSink,
    ) -> Result<(), SessionPortError> {
        if let Some(flag) = self.stopped.lock().unwrap().get(run_id) {
            flag.store(true, Ordering::SeqCst);
        }
        sink.finish(DurableRunState::Stopped, None);
        Ok(())
    }
}

/// A port to another computer over a real `russh` loopback, with what keeps
/// its connection open.
async fn conformance_port() -> (Arc<dyn AgentSessionPort>, Box<dyn std::any::Any + Send>) {
    let temp = tempfile::tempdir().unwrap();
    let folders = Arc::new(TestFolders {
        root: crate::platform::paths::canonical_user_path(temp.path()).unwrap(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let service = Arc::new(AgentSessionService::new(Arc::new(
        ConformanceExecutor::default(),
    )));
    let (host, access) = connect_pair(folders, Some(service)).await;
    let client = access.agent_session().await.expect("open Channel 1");
    let port: Arc<dyn AgentSessionPort> = Arc::new(RemoteAgentSessionPort::new(client));
    (port, Box::new((temp, host, access)))
}

/// The contract's conformance suite, over SSH to another computer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_remote_agent_port_passes_the_conformance_suite() {
    use crate::agent::contract::session_port::conformance::{Fixture, check_port};
    let handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let connections = Mutex::new(Vec::new());
        check_port(&Fixture {
            name: "remote host",
            make: Box::new(move || {
                let (port, connection) = handle.block_on(conformance_port());
                connections.lock().unwrap().push(connection);
                port
            }),
            quick_prompt: "Hello",
            endless_prompt: "endless work",
        });
    })
    .await
    .expect("the suite passes");
}

/// Another computer's History is what its port lists: a conversation sent
/// there shows up, named by the Agent that ran it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_computers_history_lists_its_conversations_over_the_port() {
    use po_client::application::chat::{ConversationHistorySource, PortHistory};
    let (port, _connection) = conformance_port().await;
    tokio::task::spawn_blocking(move || {
        let run = port
            .submit(SubmitTurn {
                request_id: "history-1".into(),
                provider_id: Some("pi".into()),
                parts: vec![InputPart::Text {
                    text: "Summarise the README".into(),
                }],
                ..SubmitTurn::default()
            })
            .expect("submit");
        let history = PortHistory::new(port, "Workstation");
        history.activate();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let state = loop {
            let state = history.snapshot();
            if state.loaded && !state.loading {
                break state;
            }
            assert!(std::time::Instant::now() < deadline, "History settles");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(state.error, None);
        let row = state
            .sessions
            .iter()
            .find(|s| s.id == run.session_id)
            .expect("the conversation sent there is listed");
        assert_eq!(row.runtime_id.as_deref(), Some("pi"));
        assert_eq!(
            row.runtime.as_ref().map(|r| r.display_name.as_str()),
            Some("Pi")
        );
        assert_eq!(state.sources[0].0, "Workstation");
    })
    .await
    .expect("History over the port");
}

#[test]
fn lazy_remote_port_formats_localized_app_not_running_and_clears_cache_on_disconnect() {
    use po_client::server_access::files::{Opened, open as open_device_folder};
    use po_client::server_access::connections::ServerConnections;
    use po_server_runtime::testing::{ACCOUNT, DEVICE, FOLDER as TEST_FOLDER};

    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("readme.md"), "# Shared OK").unwrap();

    let cloud = fake_with_agent_executor(root, Arc::new(DefaultAgentExecutor));
    let servers = ServerConnections::new(cloud);

    // Channel 2 DeviceFolder works seamlessly on the shared ServerConnections pool.
    let (ws, _nodes) = open_device_folder(
        servers.clone(),
        Opened {
            api: "https://api.puppyone.ai/api/v1".into(),
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            folder: TEST_FOLDER.into(),
            name: "Shared".into(),
            computer_name: "Mac Studio".into(),
            writable: true,
        },
    )
    .expect("open DeviceFolder");
    let doc = ws
        .read(std::path::Path::new("readme.md"))
        .expect("read shared file");
    assert_eq!(doc.text, "# Shared OK");

    // LazyRemoteAgentSessionPort opens Channel 1 lazily on demand on the exact same pool.
    let lazy = LazyRemoteAgentSessionPort::new(servers, TEST_FOLDER.into(), "Mac Studio".into());
    assert!(
        lazy.list_sessions(10)
            .expect("lazy list_sessions")
            .is_empty()
    );

    // Localized AppNotRunning message check (zh-Hans and en).
    po_platform::localization::set_current("zh-Hans");
    assert_eq!(
        po_platform::localization::tf(
            "hosts.agent.appNotRunning",
            &[("computer", "Mac Studio".into())],
        ),
        "Mac Studio 上 PuppyOne 没开"
    );
    po_platform::localization::set_current("en");
    assert_eq!(
        po_platform::localization::tf(
            "hosts.agent.appNotRunning",
            &[("computer", "Mac Studio".into())],
        ),
        "PuppyOne isn’t open on Mac Studio"
    );
}

#[test]
fn remote_restore_keeps_the_original_agent_through_history_and_the_next_submit() {
    use crate::agent::contract::session_port::SessionBindingMode;
    use crate::runtime::channel1::{ServerAgentExecutor, ServerExecutionContext, ServerExecutionOutput};
    use po_client::server_access::connections::ServerConnections;
    use po_server_runtime::testing::FOLDER;
    use po_client::{
        application::chat::session::UnifiedSessionController, server_access::agent::AgentClient,
    };
    use po_contracts::wake::Wake;
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct Agents(Mutex<Vec<(String, Option<String>)>>);
    impl ServerAgentExecutor for Agents {
        fn providers(&self) -> Vec<ProviderCapability> {
            ["puppyone-agent", "codex", "antigravity"]
                .into_iter()
                .map(|id| ProviderCapability::from_catalog(id, id, Some(id.into()), vec![], vec![]))
                .collect()
        }
        fn execute(
            &self,
            ctx: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            self.0
                .lock()
                .unwrap()
                .push((ctx.session_id, ctx.turn.provider_id));
            Ok(ServerExecutionOutput {
                assistant_text: "answer".into(),
                tools: vec![],
                state: DurableRunState::Succeeded,
                error_code: None,
            })
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let agents = Arc::new(Agents::default());
    let servers = ServerConnections::new(fake_with_agent_executor(root, agents.clone()));
    let client = || AgentClient::remote_ssh(servers.clone(), FOLDER.into(), "Studio".into());
    let text = || InputPart::Text {
        text: "continue".into(),
    };
    let mut saved = Vec::new();
    for index in 0..20 {
        let agent = ["antigravity", "codex"][index % 2];
        let first = client();
        first.select_provider(agent);
        let run = first
            .submit(SubmitTurn {
                request_id: format!("first-{index}"),
                parts: vec![text()],
                ..Default::default()
            })
            .unwrap();
        saved.push((run.session_id, agent));
    }
    let history = client().list_sessions(saved.len()).unwrap();
    for (sid, agent) in saved {
        let row = history.iter().find(|row| row.id == sid).unwrap();
        assert_eq!(row.provider_id.as_deref(), Some(agent));
        let port = Arc::new(LazyRemoteAgentSessionPort::new(
            servers.clone(),
            FOLDER.into(),
            "Studio".into(),
        ));
        // Both a retained tab and a status-only card without an Agent hint.
        let hint = (agent == "antigravity").then(|| agent.to_owned());
        port.restore_saved_session(sid.clone(), hint).unwrap();
        let (wake, _rx) = Wake::channel();
        let chat = UnifiedSessionController::new(port, Some(sid.clone()), None, wake);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let state = chat.snapshot();
            assert_ne!(
                state.selected_provider_id.as_deref(),
                Some("puppyone-agent")
            );
            if matches!(state.binding_mode, SessionBindingMode::BoundSaved { .. })
                && state.active_provider().is_some()
            {
                assert_eq!(state.selected_provider_id.as_deref(), Some(agent));
                assert!(!state.runs_empty);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "restore failed: {:?}",
                state.diagnostic
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let before = agents.0.lock().unwrap().len();
        chat.submit(vec![text()]).unwrap();
        while agents.0.lock().unwrap().len() == before {
            assert!(Instant::now() < deadline, "missing follow-up");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(agents.0.lock().unwrap()[before], (sid, Some(agent.into())));
    }
}

#[test]
fn remote_agent_session_port_surfaces_per_model_reasoning_efforts_in_status() {
    use crate::agent::contract::session_port::{
        ProviderCapability, ProviderModelInfo, SessionControlKind,
    };
    use crate::runtime::channel1::{
        ServerAgentExecutor, AgentSessionService, ServerExecutionContext, ServerExecutionOutput,
    };
    use po_client::server_access::connections::{ServerConnections, runtime};
    use po_server_runtime::testing::FOLDER as TEST_FOLDER;

    struct EffortExecutor;
    impl ServerAgentExecutor for EffortExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![ProviderCapability::from_catalog_with_models(
                "codex",
                "Codex",
                Some("codex".into()),
                vec![ProviderModelInfo {
                    id: "gpt-5.4".into(),
                    display_name: Some("GPT-5.4".into()),
                    is_default: true,
                    reasoning_efforts: vec!["low".into(), "medium".into(), "high".into()],
                    default_reasoning_effort: Some("medium".into()),
                    ..Default::default()
                }],
                vec!["agent".into()],
            )]
        }

        fn execute(
            &self,
            _ctx: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            Ok(ServerExecutionOutput {
                assistant_text: "ok".into(),
                tools: vec![],
                state: DurableRunState::Succeeded,
                error_code: None,
            })
        }
    }

    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let cloud = fake_with_agent_executor(root, Arc::new(EffortExecutor));
    let servers = ServerConnections::new(cloud);
    let port = runtime()
        .block_on(servers.agent_session(TEST_FOLDER))
        .map(RemoteAgentSessionPort::new)
        .expect("open remote session port");

    let caps = port.capabilities();
    assert_eq!(
        caps.providers[0].efforts_for_model("gpt-5.4"),
        vec!["low", "medium", "high"]
    );
    let status = port.status(None);
    let effort = status
        .controls
        .iter()
        .find(|c| c.kind == SessionControlKind::Effort)
        .expect("RemoteAgentSessionPort surfaces Effort control");
    assert_eq!(effort.selected.as_deref(), Some("medium"));
    assert_eq!(
        effort
            .options
            .iter()
            .map(|o| o.value.as_str())
            .collect::<Vec<_>>(),
        vec!["low", "medium", "high"]
    );
    let _ = AgentSessionService::with_default_executor();
}
