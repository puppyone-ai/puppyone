//! 3-Machine Parity Test Suite proving that **Local**, **Remote Server** (over a
//! real Ed25519-certificate `russh` tunnel + Channel 2 `DeviceFolder`), and
//! **Cloud** execute through the **EXACT SAME** [`UnifiedSessionController`],
//! [`UnifiedChatConversation`], and [`UnifiedChatItem`] with zero machine
//! conditionals.
#[path = "interaction_flow.rs"]
mod interaction_flow;
#[cfg(feature = "dev-capture")]
#[path = "local_panel.rs"]
mod local_panel;
#[path = "pane_actions.rs"]
mod pane_actions;
use super::{UnifiedChatConversation, UnifiedChatItem, UnifiedSessionController};
use crate::agent::contract::dto::ActivityMedia;
use crate::agent::contract::session_port::{
    AgentSessionPort, AttachmentKind, DurableRunState, DurableToolCall, InlineAttachment,
    InputPart, MachineCapabilities, MachineKind, ProviderCapability, SessionPortError,
};
use crate::features::agent_bench::{AgentBenchItem, CloseDecision, ItemKind};
use crate::features::chat_session::WorkspaceMediaSource;
use po_client::application::computers::cloud::{
    AgentChoice, CloudComputerEndpoint, CloudComputerSessionPort, built_in_agent,
};
use crate::features::session_ports::{MemoryBackend, MemorySessionPort, MemoryTurnPayload};
use crate::ui::form_input::PastedFiles;
use crate::wake::Wake;
use crate::features::session_ports::RemoteAgentSessionPort;
use puppyone_server::runtime::channel1::{
    ServerAgentExecutor, ServerExecutionContext, ServerExecutionOutput,
};
use po_client::server_access::files::{Opened, open as open_device_folder};
use po_client::server_access::connections::{ServerConnections, runtime};
use puppyone_server::runtime::channel1::fake_with_agent_executor;
use po_server_runtime::testing::{
    ACCOUNT, DEVICE, FOLDER,
};
use core::prelude::v1::test;
use gpui::{Image, ImageFormat, TestAppContext};
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct EchoLocalBackend;
impl MemoryBackend for EchoLocalBackend {
    fn execute_turn(&self, payload: MemoryTurnPayload) -> Result<String, SessionPortError> {
        Ok(format!(
            "local-reply:{} (imgs={})",
            payload.prompt,
            payload.inline_attachments.len()
        ))
    }
    fn stop_run(&self, _: &str) -> Result<(), SessionPortError> {
        Ok(())
    }
}

struct ParityServerExecutor;
impl ServerAgentExecutor for ParityServerExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        vec![
            ProviderCapability {
                id: "pi".into(),
                display_name: "Pi".into(),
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
        ]
    }
    fn execute(&self, ctx: ServerExecutionContext) -> Result<ServerExecutionOutput, SessionPortError> {
        Ok(ServerExecutionOutput {
            assistant_text: format!(
                "remote-reply:{} (imgs={})",
                ctx.turn.prompt_text(),
                ctx.turn.image_attachments().len()
            ),
            tools: vec![DurableToolCall {
                call_id: "remote-call-1".into(),
                name: "view_image".into(),
                input: json!({ "path": "assets/remote.png" }),
                state: "completed".into(),
                output_text: "Viewed assets/remote.png".into(),
                media: vec![ActivityMedia {
                    mime_type: "image/png".into(),
                    data_base64: "iVBORw0KGgo=".into(),
                    alt: Some("Remote screenshot".into()),
                }],
                is_error: false,
                text_offset: None,
                origin: None,
            }],
            state: DurableRunState::Succeeded,
            error_code: None,
        })
    }
}

struct ParityCloudServerExecutor;
impl ServerAgentExecutor for ParityCloudServerExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        vec![ProviderCapability {
            id: built_in_agent(),
            display_name: "PuppyOne Agent".into(),
            icon_key: Some("puppyone-agent".into()),
            ..Default::default()
        }]
    }
    fn execute(&self, ctx: ServerExecutionContext) -> Result<ServerExecutionOutput, SessionPortError> {
        let prompt = ctx.turn.prompt_text();
        let imgs = ctx.turn.image_attachments().len();
        Ok(ServerExecutionOutput {
            assistant_text: format!("cloud-reply:{prompt} (imgs={imgs})"),
            tools: vec![DurableToolCall {
                call_id: "cloud-call-1".into(),
                name: "browser_screenshot".into(),
                input: json!({ "path": "shots/cloud.png" }),
                state: "completed".into(),
                output_text: "Captured shots/cloud.png".into(),
                media: vec![ActivityMedia {
                    mime_type: "image/png".into(),
                    data_base64: "iVBORw0KGgo=".into(),
                    alt: Some("Cloud screenshot".into()),
                }],
                is_error: false,
                text_offset: None,
                origin: None,
            }],
            state: DurableRunState::Succeeded,
            error_code: None,
        })
    }
}

fn build_remote_server_pair(
    root: PathBuf,
) -> (
    Arc<RemoteAgentSessionPort>,
    WorkspaceMediaSource,
    Arc<ServerConnections>,
) {
    let cloud = fake_with_agent_executor(root, Arc::new(ParityServerExecutor));
    let servers = ServerConnections::new(cloud);
    let (ws, _nodes) = open_device_folder(
        servers.clone(),
        Opened {
            api: "https://api.puppyone.ai/api/v1".into(),
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            folder: FOLDER.into(),
            name: "Remote Repo".into(),
            computer_name: "Workstation".into(),
            writable: true,
        },
    )
    .expect("open DeviceFolder workspace over russh");
    let media = WorkspaceMediaSource::from_workspace(ws);
    let port = Arc::new(
        runtime()
            .block_on(servers.agent_session(FOLDER))
            .map(RemoteAgentSessionPort::new)
            .expect("Channel 1 RemoteAgentSessionPort over shared russh ServerConnections"),
    );
    (port, media, servers)
}

struct ParityMachine {
    label: &'static str,
    kind: MachineKind,
    port: Arc<dyn AgentSessionPort>,
    media: Option<WorkspaceMediaSource>,
    _keep_hosts: Option<Arc<ServerConnections>>,
}

fn build_all_three_ports(remote_root: PathBuf) -> Vec<ParityMachine> {
    let local_caps = MachineCapabilities::local(
        vec![
            ProviderCapability {
                id: "puppyone-agent".into(),
                display_name: "PuppyOne Agent".into(),
                icon_key: Some("puppyone-agent".into()),
                ..Default::default()
            },
            ProviderCapability {
                id: "codex".into(),
                display_name: "Codex".into(),
                icon_key: Some("codex".into()),
                ..Default::default()
            },
        ],
        true,
        false,
    );
    let local: Arc<dyn AgentSessionPort> =
        Arc::new(MemorySessionPort::new(local_caps, Arc::new(EchoLocalBackend)));

    let (remote_port, remote_media, servers) = build_remote_server_pair(remote_root.clone());
    let remote: Arc<dyn AgentSessionPort> = remote_port;

    let cloud_hosts = ServerConnections::new(fake_with_agent_executor(
        remote_root,
        Arc::new(ParityCloudServerExecutor),
    ));
    let cloud: Arc<dyn AgentSessionPort> = Arc::new(CloudComputerSessionPort::new(
        cloud_hosts.clone(),
        Arc::new(|| {
            Ok(CloudComputerEndpoint {
                device_id: DEVICE.into(),
                folder_id: FOLDER.into(),
                name: "Cloud Computer".into(),
            })
        }),
        AgentChoice {
            agent: built_in_agent(),
            model: None,
            effort: None,
        },
    ));

    vec![
        ParityMachine {
            label: "local",
            kind: MachineKind::Local,
            port: local,
            media: None,
            _keep_hosts: None,
        },
        ParityMachine {
            label: "remote-host",
            kind: MachineKind::RemoteComputer,
            port: remote,
            media: Some(remote_media),
            _keep_hosts: Some(servers),
        },
        ParityMachine {
            label: "cloud",
            kind: MachineKind::Cloud,
            port: cloud,
            media: None,
            _keep_hosts: Some(cloud_hosts),
        },
    ]
}

/// One turn as the chat shows it: its prompt, its answer and how it stands
/// (`running`, `completed`, `interrupted`, `failed`).
#[derive(Debug)]
struct ShownTurn {
    prompt: String,
    answer: String,
    status: String,
}

fn shown_turns(ctrl: &UnifiedSessionController) -> Vec<ShownTurn> {
    let display = ctrl.projection();
    display
        .turns
        .iter()
        .map(|turn| {
            let text = |role: &str| {
                display
                    .messages
                    .iter()
                    .filter(|m| m.role == role && m.turn_id.as_deref() == Some(turn.id.as_str()))
                    .map(|m| m.text.clone())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            };
            ShownTurn {
                prompt: text("user"),
                answer: text("assistant"),
                status: turn.status.clone(),
            }
        })
        .collect()
}

fn wait_for_settled(ctrl: &UnifiedSessionController) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let snap = ctrl.snapshot();
        if let Some(err) = &snap.error {
            panic!("UnifiedSessionController errored: {err:?}");
        }
        if !snap.submitting
            && !snap.running()
            && shown_turns(ctrl)
                .last()
                .is_some_and(|turn| turn.status != "running")
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    panic!(
        "UnifiedSessionController did not settle in time: {:?} {:?}",
        ctrl.snapshot(),
        shown_turns(ctrl)
    );
}

#[test]
fn unified_controller_parity_across_local_remote_russh_and_cloud() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let cases = build_all_three_ports(root);

    for case in cases {
        let label = case.label;
        let expected_kind = case.kind;
        let (wake, _rx) = Wake::channel();
        let ctrl = UnifiedSessionController::new(case.port, None, Some("user-me".into()), wake);
        let caps = ctrl.capabilities();
        assert_eq!(caps.machine_kind, expected_kind, "{label}: machine_kind");
        assert!(caps.attachments.images, "{label}: supports image input");
        assert!(
            !caps.collaboration.team_visibility,
            "{label}: team visibility retired (Step 17d)"
        );
        assert!(
            !caps.collaboration.takeover,
            "{label}: takeover retired (Step 17d)"
        );

        let req_id = ctrl
            .submit(vec![
                InputPart::Text {
                    text: "Check layout".into(),
                },
                InputPart::Attachment(InlineAttachment {
                    kind: AttachmentKind::Image,
                    name: "screen.png".into(),
                    mime_type: "image/png".into(),
                    data_base64: "iVBORw0KGgo=".into(),
                }),
            ])
            .expect("multimodal submit accepted");
        assert!(!req_id.is_empty());
        wait_for_settled(&ctrl);

        let turns = shown_turns(&ctrl);
        assert_eq!(turns.len(), 1, "{label}: one turn shown");
        assert_eq!(turns[0].status, "completed", "{label}");
        assert!(
            turns[0].answer.contains("Check layout") && turns[0].answer.contains("imgs=1"),
            "{label}: reply echoed prompt & image count: {:?}",
            turns[0].answer
        );
        let projection = ctrl.projection();
        assert!(
            projection.messages.len() >= 2,
            "{label}: user + assistant messages projected"
        );
        if expected_kind != MachineKind::Local {
            assert!(
                projection
                    .activities
                    .iter()
                    .any(|a| !a.media.is_empty()),
                "{label}: tool ActivityMedia preserved in projection"
            );
        }
        // Capability-gated takeover is a safe no-op on Local and Remote Server.
        if !caps.collaboration.takeover {
            ctrl.takeover();
            assert!(!ctrl.snapshot().taking_over);
        }
    }
}

#[gpui::test]
fn unified_conversation_and_workbench_item_drive_all_three_machines_and_channel2_media(
    cx: &mut TestAppContext,
) {
    // Real port workers (including the loopback SSH reader) wake GPUI.
    cx.executor().allow_parking();
    crate::localization::set_current("en");
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::create_dir_all(root.join("assets")).unwrap();
    let png_bytes = b"\x89PNG\r\n\x1a\nREMOTE_MEDIA_OK";
    std::fs::write(root.join("assets/remote.png"), png_bytes).unwrap();

    let cases = build_all_three_ports(root.clone());
    let seen_kinds = Arc::new(Mutex::new(Vec::<MachineKind>::new()));

    for case in cases {
        let label = case.label;
        let expected_kind = case.kind;
        let (wake, rx) = Wake::channel();
        let notifications = rx.clone();
        let ctrl = UnifiedSessionController::new(case.port, None, Some("user-me".into()), wake);
        let media_source = case.media.clone();
        let (conv, vcx) = cx.add_window_view(|window, cx| {
            UnifiedChatConversation::new(ctrl.clone(), rx, media_source, window, cx)
        });
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });

        // Verify Channel 2 WorkspaceMediaSource over real russh reads the remote PNG!
        if expected_kind == MachineKind::RemoteComputer {
            let loaded = conv.read_with(vcx, |v, _| {
                v.media_source()
                    .expect("remote media source attached")
                    .load_bytes("assets/remote.png")
            });
            assert_eq!(loaded.as_deref(), Some(png_bytes.as_slice()));
        }

        // Paste a PNG + enter prompt + submit through the unified GPUI view.
        let pasted = PastedFiles {
            images: vec![Image::from_bytes(ImageFormat::Png, vec![1, 2, 3, 4])],
            paths: vec![],
        };
        conv.update_in(vcx, |v, window, cx| {
            v.stage_pasted_files(&pasted, window, cx);
            assert_eq!(v.staged_image_count(), 1, "{label}: 1 image staged");
            v.controller().set_draft("Inspect parity".into());
            v.submit(window, cx);
        });
        wait_for_settled(&ctrl);
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });

        // Verify UnifiedChatItem mounts identically into AgentBench!
        let item = UnifiedChatItem::new(conv.clone(), root.clone());
        assert_eq!(item.kind(), ItemKind::Chat);
        vcx.read(|cx| {
            assert_eq!(item.close_decision(cx), CloseDecision::Close);
            let snap = item.snapshot(cx);
            assert!(!snap.title.is_empty(), "{label}: tab snapshot has title");
        });
        seen_kinds.lock().unwrap().push(expected_kind);
        drop(item);
        drop(conv);
        vcx.update(|window, _| window.remove_window());
        vcx.run_until_parked();
        assert_eq!(notifications.receiver_count(), 1, "{label}: stale listener");
        ctrl.close();
    }

    assert_eq!(
        *seen_kinds.lock().unwrap(),
        vec![
            MachineKind::Local,
            MachineKind::RemoteComputer,
            MachineKind::Cloud
        ]
    );
}

#[test]
fn unified_controller_streams_progressive_deltas_and_mid_stream_stop_across_local_and_russh() {
    use crate::agent::contract::session_port::RunEventKind;
    use crate::features::session_ports::{MemoryExecutionMode, MemoryRunSink};
    use puppyone_server::runtime::channel1::{ServerExecutionMode, ServerRunSink};
    use std::sync::{
        Condvar,
        atomic::{AtomicBool, Ordering},
    };

    struct ProgressiveLocalBackend {
        gate: Arc<(Mutex<usize>, Condvar)>,
        stopped: Arc<AtomicBool>,
    }

    impl MemoryBackend for ProgressiveLocalBackend {
        fn execute_turn(&self, _: MemoryTurnPayload) -> Result<String, SessionPortError> {
            unreachable!("uses start_turn")
        }

        fn start_turn(
            &self,
            _run_id: &str,
            payload: MemoryTurnPayload,
            sink: MemoryRunSink,
        ) -> Result<MemoryExecutionMode, SessionPortError> {
            let gate = self.gate.clone();
            let stopped = self.stopped.clone();
            std::thread::spawn(move || {
                if payload.prompt.contains("cancel-now") {
                    sink.emit(RunEventKind::TextDelta {
                        delta: "Running...".into(),
                    });
                    while !stopped.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    return;
                }
                sink.emit(RunEventKind::TextDelta {
                    delta: "Chunk1 ".into(),
                });
                let (lock, cvar) = &*gate;
                let mut g = lock.lock().unwrap();
                while *g < 1 {
                    g = cvar.wait(g).unwrap();
                }
                sink.emit(RunEventKind::TextDelta {
                    delta: "Chunk2".into(),
                });
                sink.finish(DurableRunState::Succeeded, None);
            });
            Ok(MemoryExecutionMode::Streaming)
        }

        fn stop_run(&self, _: &str) -> Result<(), SessionPortError> {
            self.stopped.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    struct ProgressiveServerExecutor {
        gate: Arc<(Mutex<usize>, Condvar)>,
        stopped: Arc<AtomicBool>,
    }

    impl ServerAgentExecutor for ProgressiveServerExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![ProviderCapability {
                id: "pi".into(),
                display_name: "Pi".into(),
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
            let gate = self.gate.clone();
            let stopped = self.stopped.clone();
            let prompt = ctx.turn.prompt_text();
            std::thread::spawn(move || {
                if prompt.contains("cancel-now") {
                    sink.emit(RunEventKind::TextDelta {
                        delta: "Running...".into(),
                    });
                    while !stopped.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    return;
                }
                sink.emit(RunEventKind::TextDelta {
                    delta: "Chunk1 ".into(),
                });
                let (lock, cvar) = &*gate;
                let mut g = lock.lock().unwrap();
                while *g < 1 {
                    g = cvar.wait(g).unwrap();
                }
                sink.emit(RunEventKind::TextDelta {
                    delta: "Chunk2".into(),
                });
                sink.finish(DurableRunState::Succeeded, None);
            });
            Ok(ServerExecutionMode::Streaming)
        }

        fn stop(&self, _: &str, _: &str, sink: ServerRunSink) -> Result<(), SessionPortError> {
            self.stopped.store(true, Ordering::SeqCst);
            sink.finish(DurableRunState::Stopped, None);
        Ok(())
        }
    }

    let local_gate = Arc::new((Mutex::new(0usize), Condvar::new()));
    let local_port: Arc<dyn AgentSessionPort> = Arc::new(MemorySessionPort::new(
        MachineCapabilities::local(vec![], true, false),
        Arc::new(ProgressiveLocalBackend {
            gate: local_gate.clone(),
            stopped: Arc::new(AtomicBool::new(false)),
        }),
    ));

    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let remote_gate = Arc::new((Mutex::new(0usize), Condvar::new()));
    let cloud = fake_with_agent_executor(
        root,
        Arc::new(ProgressiveServerExecutor {
            gate: remote_gate.clone(),
            stopped: Arc::new(AtomicBool::new(false)),
        }),
    );
    let servers = ServerConnections::new(cloud);
    let remote_port: Arc<dyn AgentSessionPort> = Arc::new(
        runtime()
            .block_on(servers.agent_session(FOLDER))
            .map(RemoteAgentSessionPort::new)
            .expect("Channel 1 port over real russh"),
    );

    for (label, port, gate) in [
        ("local", local_port, local_gate),
        ("remote-russh", remote_port, remote_gate),
    ] {
        let (wake, _rx) = Wake::channel();
        let ctrl = UnifiedSessionController::new(port, None, Some("user-me".into()), wake);
        ctrl.submit(vec![InputPart::Text {
            text: "Stream please".into(),
        }])
        .expect("submit");

        // MUST observe "Chunk1 " WHILE the run is still Running (proving true streaming)!
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let turns = shown_turns(&ctrl);
            if let Some(turn) = turns.last()
                && turn.answer == "Chunk1 "
                && turn.status == "running"
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "{label}: timed out waiting for mid-stream Chunk1: {turns:?} {:?}",
                ctrl.snapshot()
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        // Release Chunk2 -> converges cleanly to "Chunk1 Chunk2" + Succeeded.
        {
            let (lock, cvar) = &*gate;
            *lock.lock().unwrap() = 1;
            cvar.notify_all();
        }
        wait_for_settled(&ctrl);
        let last = shown_turns(&ctrl).pop().unwrap();
        assert_eq!(last.answer, "Chunk1 Chunk2", "{label}");
        assert_eq!(last.status, "completed", "{label}");

        // Second turn interrupted mid-stream via `ctrl.stop()`.
        ctrl.submit(vec![InputPart::Text {
            text: "cancel-now".into(),
        }])
        .expect("submit interruptible");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if shown_turns(&ctrl)
                .last()
                .is_some_and(|t| t.prompt.contains("cancel-now") && t.answer == "Running...")
            {
                break;
            }
            assert!(Instant::now() < deadline, "{label}: waiting for Running...");
            std::thread::sleep(Duration::from_millis(10));
        }
        ctrl.stop();
        wait_for_settled(&ctrl);
        let stopped = shown_turns(&ctrl).pop().unwrap();
        assert_eq!(stopped.status, "interrupted", "{label}");
    }
    drop(servers);
}

#[gpui::test]
fn unified_conversation_handles_approvals_team_visibility_takeover_and_dynamic_media_upgrade(
    cx: &mut TestAppContext,
) {
    use crate::agent::contract::session_port::{
        DisplayRead, DurableRun, RunEvent, RunSessions, RunSource, SessionControlAction,
        SessionStatus, SessionSummary, SessionVisibility, SubmitTurn,
    };
    use crate::features::agent_bench::{AgentBench, AgentBenchEvent, RetainedItem};
    use gpui::AppContext as _;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct CollaborativeCloudPort {
        caps: MachineCapabilities,
        runs: Mutex<Vec<DurableRun>>,
        approved_calls: Mutex<Vec<(String, bool)>>,
        taken_over: AtomicBool,
        submitted_visibility: Mutex<Option<SessionVisibility>>,
        sessions: RunSessions,
    }

    impl AgentSessionPort for CollaborativeCloudPort {
        fn capabilities(&self) -> MachineCapabilities {
            self.caps.clone()
        }
        fn list_sessions(&self, _: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
            Ok(Vec::new())
        }
        fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
            *self.submitted_visibility.lock().unwrap() = turn.visibility;
            let prompt = turn.prompt_text();
            let run = DurableRun {
                id: "run-collab-1".into(),
                session_id: turn.session_id.unwrap_or_else(|| "sess-collab-1".into()),
                request_id: turn.request_id,
                provider_id: Some("cloud-pi".into()),
                prompt,
                state: DurableRunState::WaitingApproval,
                sequence: 1,
                assistant_text: "Ready to run command".into(),
                tools: vec![DurableToolCall {
                    call_id: "call-1".into(),
                    name: "bash".into(),
                    input: json!({ "command": "echo hi" }),
                    state: "waiting".into(),
                    output_text: String::new(),
                    media: Vec::new(),
                    is_error: false,
                    text_offset: None,
                    origin: None,
                }],
                sender_id: Some("user-me".into()),
                sender_name: Some("Me".into()),
                visibility: turn.visibility.unwrap_or(SessionVisibility::Private),
                ..Default::default()
            };
            self.runs.lock().unwrap().push(run.clone());
            self.sessions.track(&run);
            Ok(run)
        }
        fn control(
            &self,
            run_id: &str,
            action: SessionControlAction,
        ) -> Result<DurableRun, SessionPortError> {
            match action {
                SessionControlAction::ResolveApproval { call_id, allow, .. } => {
                    self.approved_calls.lock().unwrap().push((call_id, allow));
                    let mut runs = self.runs.lock().unwrap();
                    let run = runs.iter_mut().find(|r| r.id == run_id).unwrap();
                    run.state = DurableRunState::Succeeded;
                    run.sequence += 1;
                    run.tools[0].state = "completed".into();
                    run.assistant_text.push_str(" — done");
                    self.sessions.track(run);
                    Ok(run.clone())
                }
                SessionControlAction::Takeover => {
                    self.taken_over.store(true, Ordering::SeqCst);
                    // The session is mine from now on.
                    let mut runs = self.runs.lock().unwrap();
                    for run in runs.iter_mut() {
                        run.sender_id = Some("user-me".into());
                        run.sender_name = Some("Me".into());
                        run.sequence += 1;
                        self.sessions.track(run);
                    }
                    Ok(runs.last().cloned().unwrap_or_default())
                }
                SessionControlAction::SetVisibility { visibility } => Ok(DurableRun {
                    session_id: run_id.to_owned(),
                    visibility,
                    ..Default::default()
                }),
                _ => Err(SessionPortError::unsupported("unsupported")),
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

    impl RunSource for CollaborativeCloudPort {
        fn get_runs(&self, _: &str) -> Result<Vec<DurableRun>, SessionPortError> {
            Ok(self.runs.lock().unwrap().clone())
        }
        fn poll_events(&self, _: &str, _: u64) -> Result<Vec<RunEvent>, SessionPortError> {
            Ok(Vec::new())
        }
    }

    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");

    // 1. Approval + Team visibility + AgentBench mount + dynamic Channel 2 media upgrade.
    let port = Arc::new(CollaborativeCloudPort {
        caps: MachineCapabilities::cloud_computer(Vec::new()),
        runs: Mutex::new(Vec::new()),
        approved_calls: Mutex::new(Vec::new()),
        taken_over: AtomicBool::new(false),
        submitted_visibility: Mutex::new(None),
        sessions: RunSessions::new(Some("user-me".into())),
    });
    let (wake, rx) = Wake::channel();
    let ctrl = UnifiedSessionController::new(port.clone(), None, Some("user-me".into()), wake);
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("shot.png"), b"\x89PNG\r\n\x1a\nLOCAL_OK").unwrap();

    let (conv, vcx) = cx.add_window_view(|window, cx| {
        UnifiedChatConversation::new(ctrl.clone(), rx, None, window, cx)
    });
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    // Toggle shared visibility on empty draft and submit.
    conv.update_in(vcx, |v, window, cx| {
        v.controller().set_shared(true);
        v.controller().set_draft("Run build".into());
        v.submit(window, cx);
    });
    // Wait for the display too: approving targets the turn it shows, and on
    // a slow machine the display can lag behind the submit's answer.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ctrl.snapshot().waiting_approval() || shown_turns(&ctrl).is_empty() {
        assert!(Instant::now() < deadline, "timed out waiting for approval");
        vcx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        *port.submitted_visibility.lock().unwrap(),
        Some(SessionVisibility::Project)
    );
    vcx.run_until_parked();
    vcx.update(|window, cx| window.draw(cx).clear(cx));

    let item = UnifiedChatItem::new(conv.clone(), root.clone());
    vcx.read(|cx| {
        let snap = item.snapshot(cx);
        assert!(snap.waiting, "waiting approval must reflect in tab snapshot");
        assert!(matches!(
            item.retained(cx),
            RetainedItem::Chat {
                thread: Some(ref sid),
                ..
            } if sid == "sess-collab-1"
        ));
    });

    // Go through the actual dock and conversation event handler, not just the controller.
    assert!(port.approved_calls.lock().unwrap().is_empty());
    pane_actions::click(vcx, "agent-approval:accept");
    wait_for_settled(&ctrl);
    assert_eq!(
        port.approved_calls.lock().unwrap().as_slice(),
        &[("call-1".to_owned(), true)]
    );
    assert!(shown_turns(&ctrl)[0].answer.ends_with("done"));
    pane_actions::draw(vcx);
    assert!(vcx.debug_bounds("agent-approval:accept").is_none());

    // Dynamic Channel 2 media upgrade after cold mount.
    let ws = crate::workspace::Workspace::open_with(&root, false).expect("open local workspace");
    conv.update(vcx, |v, cx| {
        v.set_media_source(Some(WorkspaceMediaSource::from_workspace(ws)), cx);
    });
    let loaded = conv.read_with(vcx, |v, _| {
        v.media_source().unwrap().load_bytes("shot.png")
    });
    assert_eq!(loaded.as_deref(), Some(b"\x89PNG\r\n\x1a\nLOCAL_OK".as_slice()));

    // Verify OpenFile / OpenUrl events bridge into AgentBench.
    let bench = vcx.update(|window, cx| cx.new(|cx| AgentBench::new(window, cx)));
    let events = Arc::new(Mutex::new(Vec::<String>::new()));
    let events_sink = events.clone();
    let _sub = vcx.update(|_, cx| {
        cx.subscribe(&bench, move |_, event, _| match event {
            AgentBenchEvent::OpenAgentFile { path, .. } => {
                events_sink.lock().unwrap().push(format!("file:{path}"));
            }
            AgentBenchEvent::OpenAgentUrl(url) => {
                events_sink.lock().unwrap().push(format!("url:{url}"));
            }
            _ => {}
        })
    });
    vcx.update(|_, cx| {
        bench.update(cx, |b, cx| {
            b.show(root.clone(), cx);
            let group = b.active_group_id().expect("active group after show");
            b.place(group, None, std::rc::Rc::new(item.clone()), cx);
        });
    });
    conv.update(vcx, |_, cx| {
        cx.emit(super::conversation::UnifiedChatEvent::OpenFile(
            "README.md".into(),
        ));
        cx.emit(super::conversation::UnifiedChatEvent::OpenUrl(
            "https://puppyone.ai".into(),
        ));
    });
    vcx.run_until_parked();
    assert_eq!(
        events.lock().unwrap().as_slice(),
        &["file:README.md", "url:https://puppyone.ai"]
    );

    // 2. Teammate-owned session starts read-only and unlocks via Takeover.
    let teammate_port = Arc::new(CollaborativeCloudPort {
        caps: MachineCapabilities::cloud_computer(Vec::new()),
        runs: Mutex::new(vec![DurableRun {
            id: "run-teammate".into(),
            session_id: "sess-team-2".into(),
            request_id: "req-alice".into(),
            provider_id: Some("cloud-pi".into()),
            prompt: "Alice task".into(),
            state: DurableRunState::Succeeded,
            sequence: 2,
            assistant_text: "Alice output".into(),
            sender_id: Some("user-alice".into()),
            sender_name: Some("Alice".into()),
            visibility: SessionVisibility::Project,
            ..Default::default()
        }]),
        approved_calls: Mutex::new(Vec::new()),
        taken_over: AtomicBool::new(false),
        submitted_visibility: Mutex::new(None),
        sessions: RunSessions::new(Some("user-me".into())),
    });
    let (wake2, rx2) = Wake::channel();
    let ctrl2 = UnifiedSessionController::new(
        teammate_port.clone(),
        Some("sess-team-2".into()),
        Some("user-me".into()),
        wake2,
    );
    wait_for_settled(&ctrl2);
    assert!(ctrl2.snapshot().is_teammate_readonly());
    let (_conv2, vcx2) = cx.add_window_view(|window, cx| {
        UnifiedChatConversation::new(ctrl2.clone(), rx2, None, window, cx)
    });
    vcx2.update(|window, cx| window.draw(cx).clear(cx));
    assert!(vcx2.debug_bounds("hosted-readonly-dock").is_some());

    ctrl2.takeover();
    let deadline = Instant::now() + Duration::from_secs(5);
    while ctrl2.snapshot().is_teammate_readonly() {
        assert!(Instant::now() < deadline, "takeover did not settle");
        vcx2.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(teammate_port.taken_over.load(Ordering::SeqCst));
    vcx2.run_until_parked();
    vcx2.update(|window, cx| window.draw(cx).clear(cx));
    assert!(vcx2.debug_bounds("hosted-readonly-dock").is_none());
}

/// A turn that fails shows its card with the reason the machine gave, the
/// code behind the diagnostics toggle.
#[gpui::test]
fn a_failed_turn_shows_why_in_the_chat(cx: &mut TestAppContext) {
    // MemorySessionPort publishes on an OS worker, not the virtual clock.
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    struct Refusing;
    impl MemoryBackend for Refusing {
        fn execute_turn(&self, _: MemoryTurnPayload) -> Result<String, SessionPortError> {
            Err(SessionPortError::unavailable(
                "Codex is disconnected. Refresh to resume the saved session.",
            ))
        }
        fn stop_run(&self, _: &str) -> Result<(), SessionPortError> {
            Ok(())
        }
    }
    crate::localization::set_current("en");
    let caps = MachineCapabilities {
        machine_kind: MachineKind::Local,
        ..MachineCapabilities::default()
    };
    let port: Arc<dyn AgentSessionPort> =
        Arc::new(MemorySessionPort::new(caps, Arc::new(Refusing)));
    let (wake, rx) = Wake::channel();
    let notifications = rx.clone();
    let ctrl = UnifiedSessionController::new(port, None, Some("user-me".into()), wake);
    let (conv, vcx) = cx.add_window_view(|window, cx| {
        UnifiedChatConversation::new(ctrl.clone(), rx, None, window, cx)
    });
    conv.update_in(vcx, |v, window, cx| v.focus_composer(window, cx));
    pane_actions::draw(vcx);
    vcx.simulate_input("继续做");
    pane_actions::click(vcx, "agent-composer-action");
    let deadline = Instant::now() + Duration::from_secs(5);
    // Status can already say Failed while the last display read is pending.
    // Wait for presentation and shut the receiver down on its owning thread.
    while vcx.debug_bounds("turn-failure-diagnostics").is_none()
        || ctrl.projection().turns.is_empty()
        || ctrl.snapshot().submitting
    {
        assert!(
            Instant::now() < deadline,
            "failed turn never reached the UI"
        );
        pane_actions::draw(vcx);
        std::thread::yield_now();
    }
    let shown = ctrl.snapshot();
    assert_eq!(shown.exceptional_state.as_deref(), Some("failed"));
    assert_eq!(shown.exceptional_code.as_deref(), Some("Unavailable"));
    assert_eq!(
        shown.exceptional_message.as_deref(),
        Some("Codex is disconnected. Refresh to resume the saved session.")
    );
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    assert!(
        vcx.debug_bounds("turn-failure-diagnostics").is_some(),
        "the failure card is on screen"
    );
    drop(conv);
    vcx.update(|window, _| window.remove_window());
    vcx.run_until_parked();
    assert_eq!(notifications.receiver_count(), 1, "stale failure listener");
    ctrl.close();
}
