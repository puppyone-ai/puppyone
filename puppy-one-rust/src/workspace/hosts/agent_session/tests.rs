//! End-to-end real `russh` Ed25519-certificate loopback tests for Channel 1
//! (`puppyone-agent-session`) multiplexed alongside Channel 2 (`puppyone-files`).
use super::*;
use crate::agent::contract::dto::ActivityMedia;
use crate::agent::contract::session_port::{
    AgentSessionPort, AttachmentKind, DurableRunState, DurableToolCall, InlineAttachment,
    InputPart, MachineKind, ProviderCapability, RunEventKind, SessionControlAction,
    SessionPortError, SessionPortErrorCode, SubmitTurn, apply_run_event, project_durable_runs,
};
use crate::workspace::hosts::{
    files::{Folders, Grant},
    protocol::{Capability, Request},
    ssh::{Access, Authorities, HostIdentity, HostSsh, new_key, public_line},
};
use russh::keys::{
    PrivateKey, PublicKey,
    ssh_key::{self, certificate::CertType},
};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

const FOLDER: &str = "6f2c9f43-3c1b-4a8e-9c4e-1a2b3c4d5e6f";
const DEVICE: &str = "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";
const ACCOUNT: &str = "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f";

struct TestFolders {
    root: PathBuf,
    caps: Mutex<Vec<Capability>>,
    active: Mutex<bool>,
}

impl Folders for TestFolders {
    fn resolve(&self, folder: &str) -> Option<Grant> {
        (folder == FOLDER).then(|| Grant {
            root: self.root.clone(),
            active: *self.active.lock().unwrap(),
            capabilities: self.caps.lock().unwrap().clone(),
        })
    }
}

struct TestCa(PublicKey);
impl Authorities for TestCa {
    fn keys(&self, _: bool) -> Vec<PublicKey> {
        vec![self.0.clone()]
    }
}

struct MockHostExecutor {
    calls: AtomicUsize,
    require_approval: bool,
}

impl HostAgentExecutor for MockHostExecutor {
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

    fn execute(&self, ctx: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let img_count = ctx.turn.image_attachments().len();
        let prompt = ctx.turn.prompt_text();

        if self.require_approval {
            return Ok(HostExecutionOutput {
                assistant_text: String::new(),
                tools: vec![DurableToolCall {
                    call_id: "call-approval-1".into(),
                    name: "bash".into(),
                    input: json!({ "command": "cargo test" }),
                    state: "waiting".into(),
                    output_text: String::new(),
                    media: Vec::new(),
                    is_error: false,
                }],
                state: DurableRunState::WaitingApproval,
                error_code: None,
            });
        }

        Ok(HostExecutionOutput {
            assistant_text: format!("Remote host saw {img_count} image(s) for: {prompt}"),
            tools: vec![DurableToolCall {
                call_id: "call-shot-1".into(),
                name: "browser_screenshot".into(),
                input: json!({ "path": "assets/remote-preview.png" }),
                state: "completed".into(),
                output_text: "Captured assets/remote-preview.png".into(),
                media: vec![ActivityMedia {
                    mime_type: "image/png".into(),
                    data_base64: "iVBORw0KGgo=".into(),
                    alt: Some("Remote preview".into()),
                }],
                is_error: false,
            }],
            state: DurableRunState::Succeeded,
            error_code: None,
        })
    }

    fn resolve_approval(
        &self,
        _folder_id: &str,
        _run_id: &str,
        call_id: &str,
        allow: bool,
    ) -> Result<Option<HostExecutionOutput>, SessionPortError> {
        Ok(Some(HostExecutionOutput {
            assistant_text: if allow {
                "Approval granted; tests passed.".into()
            } else {
                "Command declined by user.".into()
            },
            tools: vec![DurableToolCall {
                call_id: call_id.to_owned(),
                name: "bash".into(),
                input: json!({ "command": "cargo test" }),
                state: if allow { "completed" } else { "rejected" }.into(),
                output_text: if allow { "ok".into() } else { String::new() },
                media: Vec::new(),
                is_error: false,
            }],
            state: if allow {
                DurableRunState::Succeeded
            } else {
                DurableRunState::Stopped
            },
            error_code: None,
        }))
    }
}

fn issue_cert(ca: &PrivateKey, user: &PrivateKey) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut builder = ssh_key::certificate::Builder::new(
        [9u8; 16],
        user.public_key().key_data().clone(),
        now - 60,
        now + 300,
    )
    .unwrap();
    builder.cert_type(CertType::User).unwrap();
    builder.key_id(format!("user:{ACCOUNT}")).unwrap();
    builder.valid_principal(DEVICE).unwrap();
    builder.extension("permit-pty", "").unwrap();
    builder.sign(ca).unwrap().to_openssh().unwrap()
}

async fn connect_pair(
    folders: Arc<TestFolders>,
    service: Option<Arc<HostAgentSessionService>>,
) -> (HostSsh, Access) {
    let ca = new_key();
    let host_key = new_key();
    let mut host = HostSsh::new(
        Arc::new(HostIdentity {
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            key: host_key.clone(),
        }),
        Arc::new(TestCa(ca.public_key().clone())),
        folders,
        None,
    );
    host.agent_sessions = service;

    let user = new_key();
    let cert = issue_cert(&ca, &user);
    let host_line = public_line(&host_key);
    let (a, b) = tokio::io::duplex(512 * 1024);
    let serve_host = host.clone();
    tokio::spawn(async move {
        serve_host.serve(a, FOLDER.into()).await;
    });
    let access = Access::connect(b, FOLDER, user, &cert, &host_line)
        .await
        .expect("Ed25519 cert login succeeds");
    (host, access)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn capability_agent_enforcement_blocks_channel1_when_missing() {
    let temp = tempfile::tempdir().unwrap();
    let folders = Arc::new(TestFolders {
        root: crate::platform::paths::canonical_user_path(temp.path()).unwrap(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write]),
        active: Mutex::new(true),
    });
    let executor = Arc::new(MockHostExecutor {
        calls: AtomicUsize::new(0),
        require_approval: false,
    });
    let service = Arc::new(HostAgentSessionService::new(executor));
    let (_host, access) = connect_pair(folders, Some(service)).await;

    // Channel 2 (`puppyone-files`) works with `Capability::Read`.
    assert!(access.files().await.is_ok());
    // Channel 1 (`puppyone-agent-session`) MUST be refused without `Capability::Agent`.
    let err = access.agent_session().await.err().expect("refused");
    assert_eq!(err.code, "folder_unavailable");
}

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
    let executor = Arc::new(MockHostExecutor {
        calls: AtomicUsize::new(0),
        require_approval: false,
    });
    let service = Arc::new(HostAgentSessionService::new(executor.clone()));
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
    let port: Arc<dyn AgentSessionPort> = Arc::new(RemoteAgentSessionPort::new(client));

    let caps = port.capabilities();
    assert_eq!(caps.machine_kind, MachineKind::RemoteHost);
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cursor_resume_approval_control_and_dynamic_revocation_over_russh() {
    let temp = tempfile::tempdir().unwrap();
    let folders = Arc::new(TestFolders {
        root: crate::platform::paths::canonical_user_path(temp.path()).unwrap(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let executor = Arc::new(MockHostExecutor {
        calls: AtomicUsize::new(0),
        require_approval: true,
    });
    let service = Arc::new(HostAgentSessionService::new(executor));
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
fn hosts_pool_serves_device_folder_channel2_media_and_agent_session_port_channel1() {
    use crate::workspace::hosts::device::{Opened, open as open_device_folder};
    use crate::workspace::hosts::remote::{Hosts, runtime};
    use crate::workspace::hosts::testing::{ACCOUNT, DEVICE, FOLDER as TEST_FOLDER, fake};

    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let png_bytes = b"\x89PNG\r\n\x1a\nREMOTE_ASSET".to_vec();
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/arch.png"), &png_bytes).unwrap();

    let cloud = fake(root);
    let hosts = Hosts::new(cloud);

    // Channel 2: open the remote folder as a unified `Workspace` and fetch image bytes!
    let (ws, _nodes) = open_device_folder(
        hosts.clone(),
        Opened {
            api: "https://api.puppyone.ai/api/v1".into(),
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            folder: TEST_FOLDER.into(),
            name: "Remote Repo".into(),
            host: "Workstation".into(),
            writable: true,
        },
    )
    .expect("open DeviceFolder workspace");
    let fetched = ws
        .markdown_asset_bytes(std::path::Path::new("docs/arch.png"), 1024 * 1024)
        .expect("Channel 2 markdown_asset_bytes over russh");
    assert_eq!(fetched, png_bytes);

    // Channel 1: open `RemoteAgentSessionPort` on the exact same `Hosts` pool!
    let port = runtime()
        .block_on(hosts.agent_session_port(TEST_FOLDER))
        .expect("Channel 1 RemoteAgentSessionPort over shared Hosts pool");
    let caps = port.capabilities();
    assert_eq!(caps.machine_kind, MachineKind::RemoteHost);
    assert!(caps.attachments.images);
    assert!(caps.supports_durable_cursor);
    assert!(
        port.list_sessions(10)
            .expect("empty session list")
            .is_empty()
    );
}

struct StreamingHostExecutor {
    stop_signals: Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>,
    gate: Arc<std::sync::Condvar>,
    gate_lock: Arc<Mutex<usize>>,
}

impl StreamingHostExecutor {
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

impl HostAgentExecutor for StreamingHostExecutor {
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

    fn execute(&self, _ctx: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {
        unreachable!("streaming executor uses start_turn")
    }

    fn start_turn(
        &self,
        ctx: HostExecutionContext,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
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
                // Late stale write after Stop MUST be ignored by HostRunSink.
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
                },
            });
            sink.emit(RunEventKind::TextDelta {
                delta: "world!".into(),
            });
            sink.finish(DurableRunState::Succeeded, None);
        });

        Ok(HostExecutionMode::Streaming)
    }

    fn stop(&self, _folder_id: &str, run_id: &str) -> Result<(), SessionPortError> {
        if let Some(flag) = self.stop_signals.lock().unwrap().get(run_id) {
            flag.store(true, Ordering::SeqCst);
        }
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
    let executor = Arc::new(StreamingHostExecutor::new());
    let service = Arc::new(HostAgentSessionService::new(executor.clone()));
    let (_host, access) = connect_pair(folders.clone(), Some(service)).await;

    let client = access.agent_session().await.expect("open Channel 1");
    let port: Arc<dyn AgentSessionPort> = Arc::new(RemoteAgentSessionPort::new(client));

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
    executor.advance_stage(200);
}

#[test]
fn workspace_fs_diff_discovers_shell_written_html_and_images_filters_code_and_deduplicates() {
    use super::artifact_discovery::{WorkspaceArtifactSnapshot, diff_turn_artifacts};
    use crate::agent::contract::session_port::{
        ArtifactKind, ArtifactSource, extract_explicit_markdown_artifact_paths,
    };

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    std::fs::write(root.join("src/existing.rs"), "fn main() {}").unwrap();

    let before = WorkspaceArtifactSnapshot::capture(root);

    // Simulate Codex/Claude writing files via shell (`cat > demo.html`, `python plot.py`),
    // plus editing source code and noisy build/node_modules HTML that must be ignored.
    std::fs::create_dir_all(root.join("charts")).unwrap();
    std::fs::write(
        root.join("double-encryption.html"),
        "<!doctype html><html><head><title>二次加密互动演示</title></head><body>Demo</body></html>",
    )
    .unwrap();
    std::fs::write(root.join("charts/plot.png"), b"\x89PNG\r\n\x1a\nfake").unwrap();
    std::fs::write(root.join("src/main.rs"), "fn main() { println!(\"ok\"); }").unwrap();
    std::fs::write(
        root.join("node_modules/pkg/index.html"),
        "<html><title>Noise</title></html>",
    )
    .unwrap();

    let after = WorkspaceArtifactSnapshot::capture(root);
    let discovered =
        diff_turn_artifacts(&before, &after, "run-1", &std::collections::HashSet::new());
    assert_eq!(
        discovered.len(),
        2,
        "only HTML + PNG should surface, got {discovered:?}"
    );

    let html = discovered
        .iter()
        .find(|a| a.kind == ArtifactKind::Html)
        .expect("html artifact discovered");
    assert_eq!(
        html.source,
        ArtifactSource::WorkspacePath {
            relative_path: "double-encryption.html".into(),
        }
    );
    assert_eq!(html.title.as_deref(), Some("二次加密互动演示"));
    assert_eq!(html.created_by_tool.as_deref(), Some("workspace_fs_diff"));
    assert!(html.content_revision.is_some());

    let png = discovered
        .iter()
        .find(|a| a.kind == ArtifactKind::Image)
        .expect("png artifact discovered");
    assert_eq!(
        png.source,
        ArtifactSource::WorkspacePath {
            relative_path: "charts/plot.png".into(),
        }
    );

    // When the assistant explicitly linked double-encryption.html standalone in Markdown,
    // FS-diff deduplicates it so Chat never renders a second duplicate card!
    let excluded = extract_explicit_markdown_artifact_paths(
        "已生成演示：\n\n[打开 HTML 互动演示](./double-encryption.html)\n",
        Some(root),
    );
    let deduped = diff_turn_artifacts(&before, &after, "run-1", &excluded);
    assert_eq!(deduped.len(), 1);
    assert_eq!(deduped[0].kind, ArtifactKind::Image);

    // Turn 2 overwrites double-encryption.html with a different length -> revision changes!
    std::fs::write(
        root.join("double-encryption.html"),
        "<!doctype html><html><head><title>二次加密 v2</title></head><body>Updated longer content!</body></html>",
    )
    .unwrap();
    let after_turn2 = WorkspaceArtifactSnapshot::capture(root);
    let turn2 = diff_turn_artifacts(
        &after,
        &after_turn2,
        "run-2",
        &std::collections::HashSet::new(),
    );
    assert_eq!(turn2.len(), 1);
    assert_eq!(turn2[0].title.as_deref(), Some("二次加密 v2"));
    assert_ne!(turn2[0].content_revision, html.content_revision);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_service_auto_publishes_workspace_fs_diff_artifacts_over_channel1() {
    use crate::agent::contract::session_port::{ArtifactKind, ArtifactSource};

    struct ShellWritingExecutor;
    impl HostAgentExecutor for ShellWritingExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![]
        }
        fn execute(
            &self,
            ctx: HostExecutionContext,
        ) -> Result<HostExecutionOutput, SessionPortError> {
            let root = ctx.folder_root.expect("folder_root provided");
            // Simulate a shell command (`cat <<EOF > demo.html`) with NO structured file-change tool.
            std::fs::write(
                root.join("demo.html"),
                "<!doctype html><html><head><title>Live Demo</title></head><body>Hi</body></html>",
            )
            .unwrap();
            Ok(HostExecutionOutput {
                assistant_text: "已经为你生成好了演示页面。".into(),
                tools: vec![DurableToolCall {
                    call_id: "shell-1".into(),
                    name: "bash".into(),
                    input: serde_json::json!({"command": "cat <<'EOF' > demo.html"}),
                    state: "completed".into(),
                    output_text: String::new(),
                    media: vec![],
                    is_error: false,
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
    let service = Arc::new(HostAgentSessionService::new(Arc::new(ShellWritingExecutor)));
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

impl HostAgentExecutor for ConformanceExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        vec![ProviderCapability {
            id: "pi".into(),
            display_name: "Pi".into(),
            ..ProviderCapability::default()
        }]
    }

    fn execute(&self, _ctx: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {
        unreachable!("the conformance executor streams")
    }

    fn start_turn(
        &self,
        ctx: HostExecutionContext,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let prompt = ctx.turn.prompt_text();
        if !prompt.contains("endless") {
            sink.emit(RunEventKind::TextDelta {
                delta: format!("Answer to {prompt}"),
            });
            sink.finish(DurableRunState::Succeeded, None);
            return Ok(HostExecutionMode::Completed);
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
        Ok(HostExecutionMode::Streaming)
    }

    fn stop(&self, _folder_id: &str, run_id: &str) -> Result<(), SessionPortError> {
        if let Some(flag) = self.stopped.lock().unwrap().get(run_id) {
            flag.store(true, Ordering::SeqCst);
        }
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
    let service = Arc::new(HostAgentSessionService::new(Arc::new(
        ConformanceExecutor::default(),
    )));
    let (host, access) = connect_pair(folders, Some(service)).await;
    let client = access.agent_session().await.expect("open Channel 1");
    let port: Arc<dyn AgentSessionPort> = Arc::new(RemoteAgentSessionPort::new(client));
    (port, Box::new((temp, host, access)))
}

/// The contract's conformance suite, over SSH to another computer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_remote_host_port_passes_the_conformance_suite() {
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

async fn connect_bridge_pair(folders: Arc<TestFolders>, bridge_dir: PathBuf) -> (HostSsh, Access) {
    let ca = new_key();
    let host_key = new_key();
    let mut host = HostSsh::new(
        Arc::new(HostIdentity {
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            key: host_key.clone(),
        }),
        Arc::new(TestCa(ca.public_key().clone())),
        folders,
        None,
    );
    host.agent_bridge_dir = Some(bridge_dir);
    host.agent_sessions = None;

    let user = new_key();
    let cert = issue_cert(&ca, &user);
    let host_line = public_line(&host_key);
    let (a, b) = tokio::io::duplex(512 * 1024);
    let serve_host = host.clone();
    tokio::spawn(async move {
        serve_host.serve(a, FOLDER.into()).await;
    });
    let access = Access::connect(b, FOLDER, user, &cert, &host_line)
        .await
        .expect("Ed25519 cert login succeeds");
    (host, access)
}

async fn wait_for_bridge_files(dir: &std::path::Path) {
    let (socket, token) = bridge::paths(dir);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while !socket.exists() || !token.exists() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "bridge socket/token not created in time"
        );
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridge_forwards_channel1_roundtrip_and_preserves_socket_permissions() {
    use crate::agent::contract::dto::{Question, QuestionPrompt};
    use crate::agent::contract::session_port::{DurableRun, QuestionAnswerEntry, SessionSummary};
    use tokio::sync::watch;

    /// (session, question, answers) per resolved question.
    type Answered = Vec<(String, String, Vec<Vec<String>>)>;
    struct RichWindowExecutor {
        answered: Mutex<Answered>,
    }

    impl HostAgentExecutor for RichWindowExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![ProviderCapability::from_catalog(
                "claude-code",
                "Claude Code",
                None,
                vec![],
                vec![],
            )]
        }

        fn execute(
            &self,
            ctx: HostExecutionContext,
        ) -> Result<HostExecutionOutput, SessionPortError> {
            Ok(HostExecutionOutput {
                assistant_text: format!("Window ran: {}", ctx.turn.prompt_text()),
                tools: vec![],
                state: DurableRunState::Succeeded,
                error_code: None,
            })
        }

        fn list_sessions(
            &self,
            _folder_id: &str,
            _folder_root: Option<&std::path::Path>,
            _limit: usize,
        ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
            Ok(Some(vec![SessionSummary {
                id: "11111111-1111-4111-8111-111111111111".into(),
                title: Some("Local session on A".into()),
                provider_id: Some("claude-code".into()),
                updated_at: "2026-12-08T00:00:00Z".into(),
                ..Default::default()
            }]))
        }

        fn get_runs(
            &self,
            _folder_id: &str,
            _folder_root: Option<&std::path::Path>,
            session_id: &str,
        ) -> Result<Option<Vec<DurableRun>>, SessionPortError> {
            if session_id == "11111111-1111-4111-8111-111111111111" {
                return Ok(Some(vec![DurableRun {
                    id: "turn-a-1".into(),
                    session_id: session_id.to_owned(),
                    prompt: "Deploy?".into(),
                    state: DurableRunState::Running,
                    questions: vec![Question {
                        request_id: "q-1".into(),
                        turn_id: "turn-a-1".into(),
                        questions: vec![QuestionPrompt {
                            header: "Target".into(),
                            question: "Which env?".into(),
                            multiple: false,
                            custom: true,
                            options: vec![],
                        }],
                        ..Default::default()
                    }],
                    ..Default::default()
                }]));
            }
            Ok(None)
        }

        fn prepare_session(
            &self,
            _folder_id: &str,
            _folder_root: Option<&std::path::Path>,
            _turn: &SubmitTurn,
        ) -> Result<Option<String>, SessionPortError> {
            Ok(Some("22222222-2222-4222-8222-222222222222".into()))
        }

        fn start_resolve_question(
            &self,
            _folder_id: &str,
            _folder_root: Option<&std::path::Path>,
            run_id: &str,
            request_id: &str,
            answers: Vec<Vec<String>>,
            _sink: HostRunSink,
        ) -> Result<HostExecutionMode, SessionPortError> {
            self.answered
                .lock()
                .unwrap()
                .push((run_id.to_owned(), request_id.to_owned(), answers));
            Ok(HostExecutionMode::Streaming)
        }
    }

    let folder_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(folder_dir.path()).unwrap();
    let state_dir = tempfile::tempdir().unwrap();
    let bridge_dir = state_dir.path().join("host-service");

    let executor = Arc::new(RichWindowExecutor {
        answered: Mutex::default(),
    });
    let service = Arc::new(HostAgentSessionService::new(executor.clone()));
    let expected_root = root.clone();
    let allow: BridgeAllow = Arc::new(move |fid, p| fid == FOLDER && p == expected_root);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server_dir = bridge_dir.clone();
    let server_task = tokio::spawn(async move {
        serve_window_bridge(server_dir, service, allow, shutdown_rx)
            .await
            .unwrap();
    });
    wait_for_bridge_files(&bridge_dir).await;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let (sock, tok) = bridge::paths(&bridge_dir);
        assert_eq!(
            std::fs::metadata(&bridge_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(&tok).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    let folders = Arc::new(TestFolders {
        root: root.clone(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let (_host, access) = connect_bridge_pair(folders, bridge_dir.clone()).await;
    let client = access
        .agent_session()
        .await
        .expect("open bridged Channel 1");

    let caps = client.capabilities().await.expect("capabilities");
    assert!(caps.supports_questions);
    assert_eq!(caps.providers.len(), 1);
    assert_eq!(caps.providers[0].id, "claude-code");

    let listed = client.list_sessions(20).await.expect("list sessions");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "11111111-1111-4111-8111-111111111111");
    assert_eq!(listed[0].title.as_deref(), Some("Local session on A"));

    let runs = client
        .get_runs("11111111-1111-4111-8111-111111111111".into())
        .await
        .expect("get runs");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].questions.len(), 1);
    let proj = project_durable_runs(&runs, None);
    assert_eq!(proj.questions.len(), 1);
    assert_eq!(
        proj.presentation.as_ref().map(|p| p.phase.as_str()),
        Some("waiting")
    );

    let resolved = client
        .control(
            "turn-a-1".into(),
            SessionControlAction::ResolveQuestion {
                request_id: "q-1".into(),
                answers: vec![QuestionAnswerEntry {
                    question_id: "0".into(),
                    answers: vec!["staging".into()],
                }],
                rejected: false,
            },
        )
        .await
        .expect("resolve question");
    assert!(resolved.questions.is_empty());
    assert_eq!(
        executor.answered.lock().unwrap().as_slice(),
        &[(
            "turn-a-1".to_owned(),
            "q-1".to_owned(),
            vec![vec!["staging".to_owned()]]
        )]
    );

    let new_run = client
        .submit(SubmitTurn {
            request_id: "req-bridge-1".into(),
            parts: vec![InputPart::Text {
                text: "Hello through bridge".into(),
            }],
            ..Default::default()
        })
        .await
        .expect("submit through bridge");
    assert_eq!(new_run.session_id, "22222222-2222-4222-8222-222222222222");
    assert_eq!(new_run.state, DurableRunState::Succeeded);
    assert_eq!(new_run.assistant_text, "Window ran: Hello through bridge");

    // Shutting down Window bridge removes socket + token and switches future
    // Channel 1 opens to `app_not_running`.
    let _ = shutdown_tx.send(true);
    server_task.await.unwrap();
    let (sock, tok) = bridge::paths(&bridge_dir);
    assert!(!sock.exists());
    assert!(!tok.exists());

    let after_quit = access
        .agent_session()
        .await
        .expect("subsystem still opens to return structured app_not_running");
    let err = after_quit
        .list_sessions(10)
        .await
        .expect_err("window stopped -> app_not_running");
    assert_eq!(err.code, SessionPortErrorCode::AppNotRunning);
    assert_eq!(err.message, "app_not_running");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridge_returns_app_not_running_when_window_absent_while_files_still_work() {
    let folder_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(folder_dir.path()).unwrap();
    std::fs::write(root.join("README.md"), "hello from machine A").unwrap();
    let empty_state_dir = tempfile::tempdir().unwrap();

    let folders = Arc::new(TestFolders {
        root: root.clone(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let (_host, access) = connect_bridge_pair(folders, empty_state_dir.path().to_path_buf()).await;

    // Channel 1 reports `app_not_running` because Window is not listening.
    let client = access.agent_session().await.expect("open Channel 1");
    let err = client
        .list_sessions(10)
        .await
        .expect_err("should fail with app_not_running");
    assert_eq!(err.code, SessionPortErrorCode::AppNotRunning);
    assert_eq!(err.message, "app_not_running");

    // Channel 2 (`puppyone-files`) keeps working on the exact same SSH connection!
    let files = access.files().await.expect("open Channel 2");
    let read = files
        .request(&Request::Read {
            path: "README.md".into(),
        })
        .await
        .expect("Channel 2 reads README.md while Window is closed");
    let decoded = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        read["content_base64"].as_str().unwrap_or_default(),
    )
    .expect("base64 content");
    assert_eq!(decoded, b"hello from machine A");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridge_disconnects_immediately_when_agent_capability_revoked() {
    use tokio::sync::watch;

    struct HangingStreamExecutor;
    impl HostAgentExecutor for HangingStreamExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![]
        }
        fn execute(
            &self,
            _ctx: HostExecutionContext,
        ) -> Result<HostExecutionOutput, SessionPortError> {
            unreachable!()
        }
        fn start_turn(
            &self,
            _ctx: HostExecutionContext,
            _sink: HostRunSink,
        ) -> Result<HostExecutionMode, SessionPortError> {
            Ok(HostExecutionMode::Streaming)
        }
    }

    let folder_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(folder_dir.path()).unwrap();
    std::fs::write(root.join("notes.txt"), "still readable").unwrap();
    let state_dir = tempfile::tempdir().unwrap();
    let bridge_dir = state_dir.path().join("host-service");

    let service = Arc::new(HostAgentSessionService::new(Arc::new(
        HangingStreamExecutor,
    )));
    let allow: BridgeAllow = Arc::new(|_, _| true);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server_dir = bridge_dir.clone();
    tokio::spawn(async move {
        let _ = serve_window_bridge(server_dir, service, allow, shutdown_rx).await;
    });
    wait_for_bridge_files(&bridge_dir).await;

    let folders = Arc::new(TestFolders {
        root: root.clone(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let (host, access) = connect_bridge_pair(folders.clone(), bridge_dir).await;
    let client = access
        .agent_session()
        .await
        .expect("open bridged Channel 1");
    let run = client
        .submit(SubmitTurn {
            request_id: "req-revoke-1".into(),
            parts: vec![InputPart::Text {
                text: "Start long task".into(),
            }],
            ..Default::default()
        })
        .await
        .expect("start streaming run");

    let poll_client = client.clone();
    let run_id = run.id.clone();
    let started = std::time::Instant::now();
    let poll_task = tokio::spawn(async move { poll_client.poll_events(run_id, 0).await });

    // Give PollEvents a moment to enter long-poll wait, then revoke Agent only.
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    *folders.caps.lock().unwrap() = vec![Capability::Read];
    host.enforce(FOLDER);

    let outcome = tokio::time::timeout(std::time::Duration::from_secs(2), poll_task)
        .await
        .expect("revocation must terminate bridged Channel 1 well before 15s long-poll")
        .unwrap();
    assert!(outcome.is_err(), "bridged poll must fail on revocation");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "disconnect took too long: {:?}",
        started.elapsed()
    );

    // Channel 2 files still works because Read capability remains active!
    let files = access.files().await.expect("Channel 2 still open");
    let read = files
        .request(&Request::Read {
            path: "notes.txt".into(),
        })
        .await
        .expect("read still allowed");
    let decoded = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        read["content_base64"].as_str().unwrap_or_default(),
    )
    .expect("base64 content");
    assert_eq!(decoded, b"still readable");
    let _ = shutdown_tx.send(true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridge_refuses_wrong_token_and_window_side_denied_folder() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::sync::watch;

    let folder_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(folder_dir.path()).unwrap();
    let state_dir = tempfile::tempdir().unwrap();
    let bridge_dir = state_dir.path().join("host-service");

    let service = Arc::new(HostAgentSessionService::new(Arc::new(MockHostExecutor {
        calls: AtomicUsize::new(0),
        require_approval: false,
    })));
    // Window-side policy denies every folder (defense-in-depth P6).
    let allow: BridgeAllow = Arc::new(|_, _| false);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server_dir = bridge_dir.clone();
    tokio::spawn(async move {
        let _ = serve_window_bridge(server_dir, service, allow, shutdown_rx).await;
    });
    wait_for_bridge_files(&bridge_dir).await;

    // 1. Direct local client presenting a forged token is dropped without welcome.
    let (sock, _) = bridge::paths(&bridge_dir);
    let mut raw = crate::platform::local_ipc::connect(&sock).await.unwrap();
    raw.write_all(
        format!(
            "{{\"type\":\"agent_bridge_hello\",\"token\":\"forged\",\"folderId\":\"{FOLDER}\",\"folderRoot\":\"{}\",\"capabilities\":[\"folder.agent\"]}}\n",
            root.display()
        )
        .as_bytes(),
    )
    .await
    .unwrap();
    raw.flush().await.unwrap();
    let mut line = String::new();
    let n = BufReader::new(&mut raw).read_line(&mut line).await.unwrap();
    assert_eq!(n, 0, "forged token must receive immediate EOF");

    // 2. Host presenting valid token for a folder denied by Window policy gets PermissionDenied.
    let folders = Arc::new(TestFolders {
        root,
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let (_host, access) = connect_bridge_pair(folders, bridge_dir).await;
    let client = access.agent_session().await.expect("open Channel 1");
    let err = client
        .list_sessions(10)
        .await
        .expect_err("window policy denial must surface PermissionDenied");
    assert_eq!(err.code, SessionPortErrorCode::PermissionDenied);
    let _ = shutdown_tx.send(true);
}

#[test]
fn lazy_remote_port_formats_localized_app_not_running_and_clears_cache_on_disconnect() {
    use crate::workspace::hosts::agent_session::LazyRemoteAgentSessionPort;
    use crate::workspace::hosts::device::{Opened, open as open_device_folder};
    use crate::workspace::hosts::remote::Hosts;
    use crate::workspace::hosts::testing::{ACCOUNT, DEVICE, FOLDER as TEST_FOLDER, fake};

    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("readme.md"), "# Shared OK").unwrap();

    let cloud = fake(root);
    let hosts = Hosts::new(cloud);

    // Channel 2 DeviceFolder works seamlessly on the shared Hosts pool.
    let (ws, _nodes) = open_device_folder(
        hosts.clone(),
        Opened {
            api: "https://api.puppyone.ai/api/v1".into(),
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            folder: TEST_FOLDER.into(),
            name: "Shared".into(),
            host: "Mac Studio".into(),
            writable: true,
        },
    )
    .expect("open DeviceFolder");
    let doc = ws
        .read(std::path::Path::new("readme.md"))
        .expect("read shared file");
    assert_eq!(doc.text, "# Shared OK");

    // LazyRemoteAgentSessionPort opens Channel 1 lazily on demand on the exact same pool.
    let lazy = LazyRemoteAgentSessionPort::new(hosts, TEST_FOLDER.into(), "Mac Studio".into());
    assert!(
        lazy.list_sessions(10)
            .expect("lazy list_sessions")
            .is_empty()
    );

    // Localized AppNotRunning message check (zh-Hans and en).
    crate::localization::set_current("zh-Hans");
    assert_eq!(
        crate::localization::tf(
            "hosts.agent.appNotRunning",
            &[("computer", "Mac Studio".into())],
        ),
        "Mac Studio 上 PuppyOne 没开"
    );
    crate::localization::set_current("en");
    assert_eq!(
        crate::localization::tf(
            "hosts.agent.appNotRunning",
            &[("computer", "Mac Studio".into())],
        ),
        "PuppyOne isn’t open on Mac Studio"
    );
}
