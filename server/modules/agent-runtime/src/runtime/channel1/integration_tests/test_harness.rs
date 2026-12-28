//! Tests: a Server and an access side on one `russh` loopback, sharing a
//! folder, for the transport's tests here and the app's remote session
//! port.
use super::*;
use crate::agent::contract::dto::ActivityMedia;
use crate::agent::contract::session_port::{
    DurableRunState, DurableToolCall, ProviderCapability, SessionPortError,
};
use po_server_runtime::{
    files::{Folders, Grant},
    ssh::{Authorities, ServerIdentity, ServerSsh},
};
use po_client::server_access::{
    protocol::Capability,
    ssh::{Access, new_key, public_line},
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

pub const FOLDER: &str = "6f2c9f43-3c1b-4a8e-9c4e-1a2b3c4d5e6f";
pub const DEVICE: &str = "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";
pub const ACCOUNT: &str = "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f";

pub struct TestFolders {
    pub root: PathBuf,
    pub caps: Mutex<Vec<Capability>>,
    pub active: Mutex<bool>,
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

pub struct TestCa(pub PublicKey);

impl Authorities for TestCa {
    fn keys(&self, _: bool) -> Vec<PublicKey> {
        vec![self.0.clone()]
    }
}

pub struct MockServerExecutor {
    pub calls: AtomicUsize,
    pub require_approval: bool,
}

impl ServerAgentExecutor for MockServerExecutor {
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
        self.calls.fetch_add(1, Ordering::SeqCst);
        let img_count = ctx.turn.image_attachments().len();
        let prompt = ctx.turn.prompt_text();

        if self.require_approval {
            return Ok(ServerExecutionOutput {
                assistant_text: String::new(),
                tools: vec![DurableToolCall {
                    call_id: "call-approval-1".into(),
                    name: "bash".into(),
                    input: json!({ "command": "cargo test" }),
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
                text_offset: None,
                origin: None,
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
    ) -> Result<Option<ServerExecutionOutput>, SessionPortError> {
        Ok(Some(ServerExecutionOutput {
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
}

pub fn issue_cert(ca: &PrivateKey, user: &PrivateKey) -> String {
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

pub async fn connect_pair(
    folders: Arc<TestFolders>,
    service: Option<Arc<AgentSessionService>>,
) -> (ServerSsh, Access) {
    let ca = new_key();
    let host_key = new_key();
    let mut server = ServerSsh::new(
        Arc::new(ServerIdentity {
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            key: host_key.clone(),
        }),
        Arc::new(TestCa(ca.public_key().clone())),
        folders,
        None,
    );
    server.agent_sessions =
        service.map(|s| s as Arc<dyn po_client::server_access::agent_session::Channel1Handler>);

    let user = new_key();
    let cert = issue_cert(&ca, &user);
    let host_line = public_line(&host_key);
    let (a, b) = tokio::io::duplex(512 * 1024);
    let serve_server = server.clone();
    tokio::spawn(async move {
        serve_server.serve(a, FOLDER.into()).await;
    });
    let access = Access::connect(b, FOLDER, user, &cert, &host_line)
        .await
        .expect("Ed25519 cert login succeeds");
    (server, access)
}
