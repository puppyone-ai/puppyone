//! The Cloud's access side in memory, for the window's tests: a catalog
//! of one computer with one folder, certificates from its own authority,
//! and tunnels that end at a real Server SSH endpoint for a local directory.
use po_transport::lines::ServerError;
use super::protocol::Capability;
use super::relay::{AccessGateway, Socket, TunnelTarget, bytes, runtime};
use super::ssh::{new_key, public_line};
use super::{
    files::{Folders, Grant},
    ssh::{Authorities, ServerIdentity, ServerSsh},
};
use futures_util::SinkExt;
use russh::keys::{
    PrivateKey, PublicKey,
    ssh_key::{self, certificate::CertType},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio_tungstenite::tungstenite::Message;

pub const APPS_CALLER: &str = "119430ab-d557-4c38-bd14-f4df761fa0a1";
pub const FOLDER: &str = "6f2c9f43-3c1b-4a8e-9c4e-1a2b3c4d5e6f";
pub const DEVICE: &str = "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";
pub const ACCOUNT: &str = "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f";

/// Model the desktop's control service, including its native Agent endpoint.
pub fn personal_server(
    dir: std::path::PathBuf,
    app_data: Vec<std::path::PathBuf>,
    version: &str,
    gateways: Option<super::service::Gateways>,
    keys: super::service::Keys,
    sandbox: Option<super::process_channel::Mechanism>,
) -> Arc<super::service::ServerService> {
    let authority = super::access::AgentAuthority::PersonalOwner;
    let access = super::access::FolderAccess::for_server(true, sandbox.is_some(), authority, true);
    let mut server = super::service::ServerService::with_access(
        dir,
        app_data,
        version,
        gateways,
        keys,
        sandbox,
        access,
        authority,
        super::process::ServerModules {
            execute: Some(Arc::new(Plain)),
            files: Some(po_server_files::module()),
            ..Default::default()
        },
    );
    Arc::get_mut(&mut server)
        .expect("new test Server is unshared")
        .disable_fixture_home();
    server
}

pub struct Shared(std::path::PathBuf);
impl Folders for Shared {
    fn resolve(&self, folder: &str) -> Option<Grant> {
        (folder == FOLDER).then(|| Grant {
            root: self.0.clone(),
            active: true,
            capabilities: vec![
                Capability::Read,
                Capability::Write,
                Capability::Shell,
                Capability::Git,
                Capability::Agent,
            ],
        })
    }
}
/// Runs in the folder as this user, without a sandbox: the bridge alone.
pub struct Plain;
impl super::process_channel::Execution for Plain {
    fn prepare(
        &self,
        _: &std::path::Path,
        run: &super::process_channel::Run,
    ) -> Result<super::process_channel::Prepared, &'static str> {
        if crate::platform::conventions::Conventions::current().host_shell_kind
            == crate::platform::conventions::HostShellKind::CmdExe
        {
            let args = match run {
                super::process_channel::Run::Command(command)
                | super::process_channel::Run::Scoped(command) => {
                    vec!["/C".into(), command.clone()]
                }
                super::process_channel::Run::Shell => Vec::new(),
                super::process_channel::Run::Agent(_) | super::process_channel::Run::SignIn(_) => {
                    return Err("launcher_unavailable");
                }
            };
            let program = std::env::var_os("COMSPEC")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows\System32\cmd.exe"));
            let env = ["SystemRoot", "COMSPEC", "PATH", "TEMP", "TMP"]
                .into_iter()
                .filter_map(|key| std::env::var(key).ok().map(|v| (key.to_owned(), v)))
                .collect();
            return Ok(super::process_channel::Prepared { program, args, env });
        }
        let args = match run {
            super::process_channel::Run::Command(command)
            | super::process_channel::Run::Scoped(command) => {
                vec!["-c".into(), command.clone()]
            }
            super::process_channel::Run::Shell => Vec::new(),
            super::process_channel::Run::Agent(_) | super::process_channel::Run::SignIn(_) => {
                return Err("launcher_unavailable");
            }
        };
        Ok(super::process_channel::Prepared {
            program: "/bin/sh".into(),
            args,
            env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        })
    }
}
pub struct Ca(PublicKey);
impl Authorities for Ca {
    fn keys(&self, _: bool) -> Vec<PublicKey> {
        vec![self.0.clone()]
    }
}
/// The Cloud in memory: a catalog, certificates from its authority, and
/// tunnels that end at the Server's SSH endpoint.
pub struct Fake {
    device: String,
    /// The stable address the catalog gives it, as for a cloud computer's.
    pub address: Mutex<Option<String>>,
    ca: PrivateKey,
    ssh_endpoint: ServerSsh,
    host_key: String,
    pub online: Mutex<bool>,
    pub refuse: Mutex<Option<&'static str>>,
    /// The next tunnels that are lost before they open.
    pub lose: Mutex<usize>,
    pub tunnels: Mutex<Vec<String>>,
    pub revoked: Mutex<Vec<String>>,
}
impl Fake {
    pub fn enable_apps(&mut self, factory: po_server_ports::apps::Factory, root: &std::path::Path) {
        self.ssh_endpoint.apps = factory(root, ACCOUNT, &self.device);
    }
    pub fn device_exec(&self, grant: Option<String>) {
        self.ssh_endpoint.set_device_grant(grant);
    }
    pub fn enforce(&self) {
        self.ssh_endpoint.enforce(FOLDER);
    }

    pub fn disconnect(&self) {
        self.ssh_endpoint.close_all();
    }

    /// Exercise the production SSH byte bridge on both ends of a routed socket.
    pub fn ssh_stream(
        &self,
        client: Box<dyn Socket>,
        server: Box<dyn Socket>,
    ) -> tokio::io::DuplexStream {
        let ssh_endpoint = self.ssh_endpoint.clone();
        tokio::spawn(async move { ssh_endpoint.serve(bytes(server), FOLDER.into()).await });
        bytes(client)
    }
}
impl Fake {
    fn issue(&self, device: &str, public_key: &str, key_id: String) -> Result<Value, ServerError> {
        assert_eq!(device, self.device);
        let key = PublicKey::from_openssh(public_key).unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut builder = ssh_key::certificate::Builder::new(
            [9u8; 16],
            key.key_data().clone(),
            now - 60,
            now + 300,
        )
        .unwrap();
        builder.cert_type(CertType::User).unwrap();
        builder.key_id(key_id).unwrap();
        builder.valid_principal(device).unwrap();
        let certificate = builder.sign(&self.ca).unwrap().to_openssh().unwrap();
        Ok(json!({"certificate": certificate, "host_key": self.host_key, "gateway_url": ""}))
    }
}

impl AccessGateway for Fake {
    fn catalog(&self) -> Result<Value, ServerError> {
        let mut capabilities = vec![
            "folder.read",
            "folder.write",
            "folder.shell",
            "folder.git",
            "folder.someday",
        ];
        if self.ssh_endpoint.agent_sessions.is_some() {
            capabilities.push("folder.agent");
        }
        let address = self.address.lock().unwrap().clone();
        // Another machine of the same project, which is not the one that runs its Agents.
        let sibling = address.as_ref().map(|vm| json!({
            "id": "5c1d2e3f-2222-4c2a-8b2e-7a6b5c4d3e2f", "device_id": vm, "name": "Files",
            "platform": "linux", "state": "active", "online": true, "folders": []
        }));
        Ok(json!({"devices": [sibling, {
            "device_id": address.unwrap_or_else(|| self.device.clone()),
            "exec_grant":self.ssh_endpoint.device_grant.borrow().clone(),
            "id": self.device, "name": "Studio Mac", "platform": "darwin", "state": "active",
            "revision": 1, "online": *self.online.lock().unwrap(), "last_seen_at": null,
            "folders": [{"id": FOLDER, "name": "notes", "state": "active", "revision": 3,
                "capabilities": capabilities}]
        }, {"id": "not-a-uuid", "name": "x", "folders": []}]}))
    }
    fn revoke(&self, device: &str) -> Result<Value, ServerError> {
        self.revoked.lock().unwrap().push(device.to_owned());
        Ok(json!({ "revoked": true }))
    }
    fn certificate(&self, device: &str, public_key: &str) -> Result<Value, ServerError> {
        self.issue(device, public_key, format!("user:{ACCOUNT}"))
    }

    fn apps_certificate(&self, device: &str, key: &str) -> Result<Value, ServerError> {
        self.issue(device, key, format!("apps-v1:{ACCOUNT}:{APPS_CALLER}"))
    }
    fn device_certificate(
        &self,
        device: &str,
        grant: &str,
        key: &str,
    ) -> Result<Value, ServerError> {
        self.issue(device, key, format!("device-exec-v1:{ACCOUNT}:{grant}"))
    }
    fn exec_certificate(
        &self,
        device: &str,
        folder: &str,
        public_key: &str,
    ) -> Result<Value, ServerError> {
        self.issue(device, public_key, format!("exec-v1:{ACCOUNT}:{folder}"))
    }
    fn read_certificate(
        &self,
        device: &str,
        folder: &str,
        public_key: &str,
    ) -> Result<Value, ServerError> {
        self.issue(device, public_key, format!("read-v1:{ACCOUNT}:{folder}"))
    }
    fn tunnel(
        &self,
        target: &TunnelTarget,
        gateway: Option<&str>,
    ) -> Result<Box<dyn Socket>, ServerError> {
        let (url, _) = target.endpoint("https://api.puppyone.ai", gateway)?;
        self.tunnels.lock().unwrap().push(url.to_string());
        {
            let mut lose = self.lose.lock().unwrap();
            if *lose > 0 {
                *lose -= 1;
                return Err(ServerError::new("network_unavailable"));
            }
        }
        let refuse = *self.refuse.lock().unwrap();
        let (ssh_endpoint, folder) = match target {
            TunnelTarget::Apps(id) if id == &self.device => (
                self.ssh_endpoint
                    .apps_endpoint()
                    .ok_or_else(|| ServerError::new("not_allowed"))?,
                APPS_CALLER.into(),
            ),
            TunnelTarget::Apps(_) => return Err(ServerError::new("not_allowed")),
            TunnelTarget::Computer(device) if device == &self.device => {
                let id = self
                    .ssh_endpoint
                    .device_grant
                    .borrow()
                    .clone()
                    .ok_or_else(|| ServerError::new("not_allowed"))?;
                (
                    self.ssh_endpoint
                        .device_endpoint(&id)
                        .ok_or_else(|| ServerError::new("not_allowed"))?,
                    id,
                )
            }
            TunnelTarget::Computer(_) => return Err(ServerError::new("folder_unavailable")),
            TunnelTarget::Folder(id) => (self.ssh_endpoint.clone(), id.clone()),
        };
        let (near, far) = tokio::io::duplex(256 * 1024);
        let client = runtime().block_on(async move {
            tokio::spawn(async move {
                let mut server = tokio_tungstenite::accept_async(far).await.unwrap();
                let frame = match refuse {
                    Some(code) => json!({"type": "error", "code": code}),
                    None => json!({"type": "ready"}),
                };
                server
                    .send(Message::Text(frame.to_string().into()))
                    .await
                    .unwrap();
                if refuse.is_some() {
                    return;
                }
                ssh_endpoint.serve(bytes(Box::new(server)), folder).await;
            });
            tokio_tungstenite::client_async("ws://localhost/", near)
                .await
                .unwrap()
                .0
        });
        Ok(Box::new(client))
    }
}

pub fn fake(root: std::path::PathBuf) -> Arc<Fake> {
    fake_with_handler(root,None)
}

pub fn fake_with_handler(
    root: std::path::PathBuf,
    handler: Option<Arc<dyn super::agent_session::Channel1Handler>>,
) -> Arc<Fake> {
    fake_computer(DEVICE, Arc::new(Shared(root)), handler)
}

/// One independent Server endpoint. Tests can route the same account's
/// folder tunnels to distinct identities, file systems and Agent handlers.
pub fn fake_computer(
    device: &str,
    folders: Arc<dyn Folders>,
    handler: Option<Arc<dyn super::agent_session::Channel1Handler>>,
) -> Arc<Fake> {
    let (ca, host_key) = (new_key(), new_key());
    let mut ssh_endpoint = ServerSsh::new(
        Arc::new(ServerIdentity {
            account: ACCOUNT.into(),
            device: device.into(),
            key: host_key.clone(),
        }),
        Arc::new(Ca(ca.public_key().clone())),
        folders,
        Some(Arc::new(Plain)),
    );
    ssh_endpoint.enable_computer_cli(Some(Arc::new(Plain)));
    ssh_endpoint.git = Some(Arc::new(super::git::GitService::new(Arc::new(
        super::git::PlainGit,
    ))));
    ssh_endpoint.agent_sessions = handler;
    Arc::new(Fake {
        address: Mutex::default(),
        device: device.into(),
        ssh_endpoint,
        ca,
        host_key: public_line(&host_key),
        online: Mutex::new(true),
        refuse: Mutex::new(None),
        lose: Mutex::new(0),
        tunnels: Mutex::default(),
        revoked: Mutex::default(),
    })
}

/// Providers for this crate's own tests: the workspace layer names no
/// product, so its tests register terminal launchers shaped like the shipped
/// ones (the composition root's tests check the shipped list itself).
pub fn install_fixture_providers() {
    use crate::agent::contract::provider_catalog::{
        ProviderCapabilities, ProviderId, ProviderSpec, register_providers,
    };
    use std::borrow::Cow;
    let launcher =
        |id: &'static str, order: u16, dirs: &'static [Cow<'static, str>]| ProviderSpec {
            id: ProviderId::new(id),
            display_name: Cow::Borrowed(id),
            capabilities: ProviderCapabilities {
                chat: true,
                terminal: true,
                ..Default::default()
            },
            terminal_sort_order: order,
            credential_dirs: Cow::Borrowed(dirs),
            ..Default::default()
        };
    register_providers(vec![
        ProviderSpec {
            remote_sign_in_args: &["login", "--device-auth"],
            ..launcher("codex", 1, &[Cow::Borrowed(".codex")])
        },
        launcher("claude", 2, &[Cow::Borrowed(".claude")]),
        launcher("pi", 5, &[Cow::Borrowed(".pi")]),
    ]);
    super::protocol::install_default_agent_launcher("pi");
}

/// Deterministic, synchronous Channel 1 peer for cloud-client and mobile tests.
/// The real streaming, lifecycle and transport conformance suites live with Server.
pub mod agent_peer {
    use super::{Fake, fake_with_handler};
    use crate::agent::contract::session_port::{
        DurableRun, DurableRunState, MachineCapabilities, ProviderCapability, SessionPortError,
        SessionSummary, SubmitTurn,
    };
    use crate::agent_session::{
        Channel1Handler, protocol::{AgentSessionRequest as Request, AgentSessionResponse as Response},
    };
    use std::{path::PathBuf, sync::{Arc, Mutex}};

    pub trait Agent: Send + Sync {
        fn providers(&self) -> Vec<ProviderCapability>;
        fn reply(&self, turn: SubmitTurn) -> Result<String, SessionPortError>;
    }

    struct Peer {
        agent: Arc<dyn Agent>,
        runs: Mutex<Vec<DurableRun>>,
    }

    pub fn fake_with_agent(root: PathBuf, agent: Arc<dyn Agent>) -> Arc<Fake> {
        fake_with_handler(root, Some(Arc::new(Peer { agent, runs: Mutex::default() })))
    }

    impl Channel1Handler for Peer {
        fn handle_with_root(&self, _: &str, _: Option<PathBuf>, request: Request)
            -> Result<Response, SessionPortError> {
            let mut runs = self.runs.lock().unwrap();
            Ok(match request {
                Request::Capabilities { .. } => Response::Capabilities {
                    capabilities: MachineCapabilities::remote_computer(self.agent.providers()),
                },
                Request::Submit { turn } => {
                    let mut run = DurableRun {
                        id: format!("peer-{}", runs.len()),
                        session_id: turn.session_id.clone().unwrap_or_else(||format!("chat-{}", runs.len())),
                        prompt: turn.prompt_text(),
                        provider_id: turn.provider_id.clone(),
                        request_id: turn.request_id.clone(),
                        sequence: 1,
                        ..Default::default()
                    };
                    match self.agent.reply(turn) {
                        Ok(text) => {
                            run.assistant_text = text;
                            run.state = DurableRunState::Succeeded;
                        }
                        Err(error) => {
                            run.error_code = Some(format!("{:?}", error.code));
                            run.state = DurableRunState::Failed;
                        }
                    }
                    runs.push(run.clone());
                    Response::Run { run }
                }
                Request::GetRuns { session_id } => Response::Runs {
                    session: None,
                    runs: runs.iter().filter(|r|r.session_id == session_id).cloned().collect(),
                },
                Request::ListSessions { .. } | Request::ProjectDirectory { .. } => {
                    let mut seen = std::collections::HashSet::new();
                    let sessions = runs.iter().filter(|r| seen.insert(&r.session_id))
                        .map(|r| SessionSummary {
                            id: r.session_id.clone(),
                            title: Some(r.prompt.clone()),
                            provider_id: r.provider_id.clone(),
                            ..Default::default()
                        }).collect();
                    if matches!(request, Request::ListSessions { .. }) {
                        Response::Sessions { sessions }
                    } else {
                        use crate::agent::contract::chat_directory::ProjectDirectory;
                        let mut directory = ProjectDirectory::single_folder(sessions);
                        directory.revision = "test".into();
                        Response::Projects { directory, next: 0 }
                    }
                },
                Request::Receipt { request_id } => Response::Receipt {
                    run: runs.iter().find(|r|r.request_id == request_id).cloned(),
                },
                _ => return Err(SessionPortError::unsupported("Unsupported test peer operation.")),
            })
        }
    }
}

/// Test the deployed relay with the same module and sandbox gates as the executable.
pub fn folder_server(
    dir: std::path::PathBuf,
    app_data: Vec<std::path::PathBuf>,
    version: &str,
    keys: super::service::Keys,
    sandbox: Option<super::process_channel::Mechanism>,
    authority: super::access::AgentAuthority,
    modules: super::process::ServerModules,
) -> Arc<super::service::ServerService> {
    let supported = modules.folder_access(authority, sandbox.is_some(), false);
    super::service::ServerService::with_access(
        dir, app_data, version, None, keys, sandbox, supported, authority, modules,
    )
}
