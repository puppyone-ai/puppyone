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
    ssh::{Authorities, Access, HostIdentity, HostSsh, new_key, public_line},
};
use russh::keys::{
    PrivateKey, PublicKey,
    ssh_key::{self, certificate::CertType},
};
use serde_json::json;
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
        root: temp.path().canonicalize().unwrap(),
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
    let root = temp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("assets")).unwrap();
    std::fs::write(root.join("assets/remote-preview.png"), b"\x89PNG\r\n\x1a\nDEMO").unwrap();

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
    assert!(!read["content_base64"].as_str().unwrap_or_default().is_empty());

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
        root: temp.path().canonicalize().unwrap(),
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
    let root = temp.path().canonicalize().unwrap();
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
    assert!(port.list_sessions(10).expect("empty session list").is_empty());
}
