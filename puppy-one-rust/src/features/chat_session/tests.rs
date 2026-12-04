//! 3-Machine Parity Test Suite proving that **Local**, **Remote Host** (over a
//! real Ed25519-certificate `russh` tunnel + Channel 2 `DeviceFolder`), and
//! **Cloud** execute through the **EXACT SAME** [`UnifiedSessionController`],
//! [`UnifiedChatConversation`], and [`UnifiedChatItem`] with zero machine
//! conditionals.
use super::{UnifiedChatConversation, UnifiedChatItem, UnifiedSessionController};
use crate::agent::contract::dto::ActivityMedia;
use crate::agent::contract::session_port::{
    AgentSessionPort, AttachmentKind, DurableRunState, DurableToolCall, InlineAttachment,
    InputPart, MachineCapabilities, MachineKind, ProviderCapability, SessionPortError,
};
use crate::features::agent_bench::{AgentBenchItem, CloseDecision, ItemKind};
use crate::features::cloud::CloudAgentSessionPort;
use crate::features::desktop_agent::{
    LocalAgentSessionPort, LocalSessionBackend, LocalTurnPayload, WorkspaceMediaSource,
};
use crate::ui::form_input::PastedFiles;
use crate::wake::Wake;
use crate::workspace::cloud::agent::{
    Client as CloudClient, Error as CloudError, Event as CloudEvent, Transport,
};
use crate::workspace::hosts::agent_session::{
    HostAgentExecutor, HostExecutionContext, HostExecutionOutput, RemoteAgentSessionPort,
};
use crate::workspace::hosts::device::{Opened, open as open_device_folder};
use crate::workspace::hosts::remote::{Hosts, runtime};
use crate::workspace::hosts::testing::{
    ACCOUNT, DEVICE, FOLDER, fake_with_agent_executor,
};
use core::prelude::v1::test;
use gpui::{Image, ImageFormat, TestAppContext};
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct EchoLocalBackend;
impl LocalSessionBackend for EchoLocalBackend {
    fn execute_turn(&self, payload: LocalTurnPayload) -> Result<String, SessionPortError> {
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

struct ParityHostExecutor;
impl HostAgentExecutor for ParityHostExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        vec![
            ProviderCapability {
                id: "pi".into(),
                display_name: "Pi".into(),
                icon_key: Some("puppyone-agent".into()),
                models: vec!["claude-sonnet-4".into()],
                modes: vec!["agent".into()],
            },
            ProviderCapability {
                id: "codex".into(),
                display_name: "Codex".into(),
                icon_key: Some("codex".into()),
                models: vec!["o3".into()],
                modes: vec!["agent".into()],
            },
        ]
    }
    fn execute(&self, ctx: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {
        Ok(HostExecutionOutput {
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
            }],
            state: DurableRunState::Succeeded,
            error_code: None,
        })
    }
}

struct ParityCloudTransport;
impl Transport for ParityCloudTransport {
    fn request(
        &self,
        req: crate::cloud::auth::model::ApiRequest,
    ) -> Result<serde_json::Value, CloudError> {
        if req.path.ends_with("/agents/runs") && req.method == "POST" {
            let body = req.body.unwrap_or_else(|| json!({}));
            let prompt = body["prompt"].as_str().unwrap_or("").to_owned();
            let imgs = body["attachments"]
                .as_array()
                .map(Vec::len)
                .unwrap_or(0);
            return Ok(json!({
                "id": "cloud-run-1",
                "project_id": "proj-parity",
                "workbench_id": "wb-parity",
                "agent_id": "agent-parity",
                "session_id": "cloud-sess-1",
                "request_id": body["request_id"].as_str().unwrap_or("req"),
                "state": "succeeded",
                "prompt": prompt,
                "sequence": 1,
                "snapshot": {
                    "text": format!("cloud-reply:{prompt} (imgs={imgs})")
                },
                "tools": [{
                    "call_id": "cloud-call-1",
                    "name": "browser_screenshot",
                    "input": { "path": "shots/cloud.png" },
                    "state": "completed",
                    "result": {
                        "content": [
                            { "type": "text", "text": "Captured shots/cloud.png" },
                            { "type": "image", "mimeType": "image/png", "data": "iVBORw0KGgo=" }
                        ],
                        "isError": false
                    }
                }]
            }));
        }
        Ok(json!({ "data": [] }))
    }
    fn events(
        &self,
        _: &str,
        _: u64,
        _: &crate::cloud::auth::Cancellation,
    ) -> Result<Vec<CloudEvent>, CloudError> {
        Ok(Vec::new())
    }
}

fn build_remote_host_pair(
    root: PathBuf,
) -> (Arc<RemoteAgentSessionPort>, WorkspaceMediaSource, Arc<Hosts>) {
    let cloud = fake_with_agent_executor(root, Arc::new(ParityHostExecutor));
    let hosts = Hosts::new(cloud);
    let (ws, _nodes) = open_device_folder(
        hosts.clone(),
        Opened {
            api: "https://api.puppyone.ai/api/v1".into(),
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            folder: FOLDER.into(),
            name: "Remote Repo".into(),
            host: "Workstation".into(),
            writable: true,
        },
    )
    .expect("open DeviceFolder workspace over russh");
    let media = WorkspaceMediaSource::from_workspace(ws);
    let port = Arc::new(
        runtime()
            .block_on(hosts.agent_session_port(FOLDER))
            .expect("Channel 1 RemoteAgentSessionPort over shared russh Hosts"),
    );
    (port, media, hosts)
}

struct ParityMachine {
    label: &'static str,
    kind: MachineKind,
    port: Arc<dyn AgentSessionPort>,
    media: Option<WorkspaceMediaSource>,
    _keep_hosts: Option<Arc<Hosts>>,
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
        Arc::new(LocalAgentSessionPort::new(local_caps, Arc::new(EchoLocalBackend)));

    let (remote_port, remote_media, hosts) = build_remote_host_pair(remote_root);
    let remote: Arc<dyn AgentSessionPort> = remote_port;

    let cloud: Arc<dyn AgentSessionPort> = Arc::new(CloudAgentSessionPort::new(
        CloudClient::new(
            Arc::new(ParityCloudTransport),
            "proj-parity".into(),
            "wb-parity".into(),
        ),
        None,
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
            kind: MachineKind::RemoteHost,
            port: remote,
            media: Some(remote_media),
            _keep_hosts: Some(hosts),
        },
        ParityMachine {
            label: "cloud",
            kind: MachineKind::Cloud,
            port: cloud,
            media: None,
            _keep_hosts: None,
        },
    ]
}

fn wait_for_settled(ctrl: &UnifiedSessionController) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let snap = ctrl.snapshot();
        if let Some(err) = &snap.error {
            panic!("UnifiedSessionController errored: {err:?}");
        }
        if !snap.submitting && snap.runs.last().is_some_and(|r| r.state.is_terminal()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    panic!(
        "UnifiedSessionController did not settle in time: {:?}",
        ctrl.snapshot()
    );
}

#[test]
fn unified_controller_parity_across_local_remote_russh_and_cloud() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let cases = build_all_three_ports(root);

    for case in cases {
        let label = case.label;
        let expected_kind = case.kind;
        let (wake, _rx) = Wake::channel();
        let ctrl = UnifiedSessionController::new(case.port, None, Some("user-me".into()), wake);
        let caps = ctrl.capabilities();
        assert_eq!(caps.machine_kind, expected_kind, "{label}: machine_kind");
        assert!(caps.attachments.images, "{label}: supports image input");
        assert_eq!(
            caps.collaboration.team_visibility,
            expected_kind == MachineKind::Cloud,
            "{label}: team visibility driven strictly by capabilities"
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

        let snap = ctrl.snapshot();
        assert_eq!(snap.runs.len(), 1, "{label}: 1 durable run");
        assert_eq!(snap.runs[0].state, DurableRunState::Succeeded, "{label}");
        assert!(
            snap.runs[0].assistant_text.contains("Check layout")
                && snap.runs[0].assistant_text.contains("imgs=1"),
            "{label}: reply echoed prompt & image count: {:?}",
            snap.runs[0].assistant_text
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
        // Capability-gated takeover is a safe no-op on Local and Remote Host.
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
    crate::localization::set_current("en");
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("assets")).unwrap();
    let png_bytes = b"\x89PNG\r\n\x1a\nREMOTE_MEDIA_OK";
    std::fs::write(root.join("assets/remote.png"), png_bytes).unwrap();

    let cases = build_all_three_ports(root.clone());
    let seen_kinds = Arc::new(Mutex::new(Vec::<MachineKind>::new()));

    for case in cases {
        let label = case.label;
        let expected_kind = case.kind;
        let (wake, rx) = Wake::channel();
        let ctrl = UnifiedSessionController::new(case.port, None, Some("user-me".into()), wake);
        let media_source = case.media.clone();
        let (conv, vcx) = cx.add_window_view(|window, cx| {
            UnifiedChatConversation::new(ctrl.clone(), rx, media_source, window, cx)
        });
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });

        // Verify Channel 2 WorkspaceMediaSource over real russh reads the remote PNG!
        if expected_kind == MachineKind::RemoteHost {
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
    }

    assert_eq!(
        *seen_kinds.lock().unwrap(),
        vec![MachineKind::Local, MachineKind::RemoteHost, MachineKind::Cloud]
    );
}

#[test]
fn unified_controller_streams_progressive_deltas_and_mid_stream_stop_across_local_and_russh() {
    use crate::agent::contract::session_port::RunEventKind;
    use crate::features::desktop_agent::{LocalExecutionMode, LocalRunSink};
    use crate::workspace::hosts::agent_session::{HostExecutionMode, HostRunSink};
    use std::sync::{
        Condvar,
        atomic::{AtomicBool, Ordering},
    };

    struct ProgressiveLocalBackend {
        gate: Arc<(Mutex<usize>, Condvar)>,
        stopped: Arc<AtomicBool>,
    }

    impl LocalSessionBackend for ProgressiveLocalBackend {
        fn execute_turn(&self, _: LocalTurnPayload) -> Result<String, SessionPortError> {
            unreachable!("uses start_turn")
        }

        fn start_turn(
            &self,
            _run_id: &str,
            payload: LocalTurnPayload,
            sink: LocalRunSink,
        ) -> Result<LocalExecutionMode, SessionPortError> {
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
            Ok(LocalExecutionMode::Streaming)
        }

        fn stop_run(&self, _: &str) -> Result<(), SessionPortError> {
            self.stopped.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    struct ProgressiveHostExecutor {
        gate: Arc<(Mutex<usize>, Condvar)>,
        stopped: Arc<AtomicBool>,
    }

    impl HostAgentExecutor for ProgressiveHostExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![ProviderCapability {
                id: "pi".into(),
                display_name: "Pi".into(),
                ..Default::default()
            }]
        }

        fn execute(&self, _: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {
            unreachable!("uses start_turn")
        }

        fn start_turn(
            &self,
            ctx: HostExecutionContext,
            sink: HostRunSink,
        ) -> Result<HostExecutionMode, SessionPortError> {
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
            Ok(HostExecutionMode::Streaming)
        }

        fn stop(&self, _: &str, _: &str) -> Result<(), SessionPortError> {
            self.stopped.store(true, Ordering::SeqCst);
            Ok(())
        }
    }

    let local_gate = Arc::new((Mutex::new(0usize), Condvar::new()));
    let local_port: Arc<dyn AgentSessionPort> = Arc::new(LocalAgentSessionPort::new(
        MachineCapabilities::local(vec![], true, false),
        Arc::new(ProgressiveLocalBackend {
            gate: local_gate.clone(),
            stopped: Arc::new(AtomicBool::new(false)),
        }),
    ));

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let remote_gate = Arc::new((Mutex::new(0usize), Condvar::new()));
    let cloud = fake_with_agent_executor(
        root,
        Arc::new(ProgressiveHostExecutor {
            gate: remote_gate.clone(),
            stopped: Arc::new(AtomicBool::new(false)),
        }),
    );
    let hosts = Hosts::new(cloud);
    let remote_port: Arc<dyn AgentSessionPort> = Arc::new(
        runtime()
            .block_on(hosts.agent_session_port(FOLDER))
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
            let snap = ctrl.snapshot();
            if let Some(run) = snap.runs.last()
                && run.assistant_text == "Chunk1 "
                && run.state == DurableRunState::Running
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "{label}: timed out waiting for mid-stream Chunk1: {:?}",
                snap.runs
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
        let final_run = ctrl.snapshot().runs.pop().unwrap();
        assert_eq!(final_run.assistant_text, "Chunk1 Chunk2", "{label}");
        assert_eq!(final_run.state, DurableRunState::Succeeded, "{label}");

        // Second turn interrupted mid-stream via `ctrl.stop()`.
        ctrl.submit(vec![InputPart::Text {
            text: "cancel-now".into(),
        }])
        .expect("submit interruptible");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = ctrl.snapshot();
            if snap
                .runs
                .last()
                .is_some_and(|r| r.prompt.contains("cancel-now") && r.assistant_text == "Running...")
            {
                break;
            }
            assert!(Instant::now() < deadline, "{label}: waiting for Running...");
            std::thread::sleep(Duration::from_millis(10));
        }
        ctrl.stop();
        wait_for_settled(&ctrl);
        let stopped = ctrl.snapshot().runs.pop().unwrap();
        assert_eq!(stopped.state, DurableRunState::Stopped, "{label}");
    }
    drop(hosts);
}
