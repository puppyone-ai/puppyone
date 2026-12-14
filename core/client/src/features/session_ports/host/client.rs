//! Unified Channel 1 [`HostClient`] implementing [`AgentSessionPort`] and
//! [`RunSource`] identically across local Unix socket, remote SSH relay, and
//! in-process duplex Host transports.
use crate::agent::contract::dto::{
    AttachmentInputCapability, Capabilities, DraftReference, Model, ModelCapabilities,
    ReferenceInputCapabilities, RuntimeCatalogEntry, RuntimeDescriptor, RuntimeInspection,
    RuntimeReadiness, SessionControl, SessionMetadata, WorkspaceInputCapability,
};
use crate::agent::contract::protocol::StageFile;
use crate::agent::contract::session_port::{
    AgentControllerPhase, AgentControllerState, AgentSessionPort, AgentSessionPreparation,
    DisplayRead, DurableRun, DurableRunState, InputPart, MachineCapabilities, MachineKind,
    ModelConnectionsRead, ProviderAccountStatus, ProviderCapability, ReplicaStatus, RunEvent,
    RunSessions, RunSource, SessionBindingMode, SessionCommand, SessionCommandOutcome,
    SessionControlAction, SessionPortError, SessionPortErrorCode, SessionStatus, SessionSummary,
    StageReferenceInput, SubmitTurn,
};
use crate::workspace::hosts::agent_session::server::RootResolver;
use crate::workspace::hosts::agent_session::{
    AgentSessionClient, Channel1Handler, connect_local_socket_with_welcome, server,
};
use crate::workspace::hosts::lines::{Allow, HostError};
use crate::workspace::hosts::remote::{Hosts, runtime};
use base64::Engine as _;
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use tokio::task::JoinHandle;

type WakeListener = Arc<dyn Fn() + Send + Sync>;

/// Transport seam opening one Channel 1 [`AgentSessionClient`] to a PuppyOne
/// Host (local socket, remote SSH tunnel, or in-process duplex service).
pub trait Channel1Connector: Send + Sync + 'static {
    fn connect(&self) -> BoxFuture<'static, Result<AgentSessionClient, SessionPortError>>;

    fn machine_kind(&self) -> MachineKind;

    fn workspace_root(&self) -> Option<String> {
        None
    }

    fn map_port_error(&self, err: SessionPortError) -> SessionPortError {
        err
    }
}

/// Connects to this computer's local PuppyOne Host over its private `0600`
/// Channel 1 socket (`channel1.sock` / `channel1.token`).
pub struct LocalSocketTransport {
    data_dir: PathBuf,
    workspace_root: String,
    expected_host_version: Option<String>,
}

impl LocalSocketTransport {
    pub fn new(
        data_dir: PathBuf,
        workspace_root: String,
        expected_host_version: Option<String>,
    ) -> Self {
        Self {
            data_dir,
            workspace_root,
            expected_host_version,
        }
    }
}

impl Channel1Connector for LocalSocketTransport {
    fn connect(&self) -> BoxFuture<'static, Result<AgentSessionClient, SessionPortError>> {
        let dir = self.data_dir.clone();
        let folder_id = self.workspace_root.clone();
        let expected = self.expected_host_version.clone();
        Box::pin(async move {
            let (client, welcome) = connect_local_socket_with_welcome(&dir, &folder_id).await?;
            if let Some(expected_version) = expected.as_deref()
                && welcome.host_version.trim() != expected_version.trim()
            {
                return Err(SessionPortError::unavailable(
                    "PuppyOne Host is updating to match this App build. Try again in a moment.",
                ));
            }
            Ok(client)
        })
    }

    fn machine_kind(&self) -> MachineKind {
        MachineKind::Local
    }

    fn workspace_root(&self) -> Option<String> {
        Some(self.workspace_root.clone())
    }
}

/// Connects to another computer's (or cloud computer's) Host over its shared
/// SSH Channel 1 tunnel (`Hosts::agent_session`).
pub struct SshHostTransport {
    hosts: Arc<Hosts>,
    folder_id: String,
    device_name: String,
}

impl SshHostTransport {
    pub fn new(hosts: Arc<Hosts>, folder_id: String, device_name: String) -> Self {
        Self {
            hosts,
            folder_id,
            device_name,
        }
    }

    fn localized_app_not_running(&self) -> SessionPortError {
        SessionPortError::new(
            SessionPortErrorCode::AppNotRunning,
            crate::localization::tf(
                "hosts.agent.appNotRunning",
                &[("computer", self.device_name.clone().into())],
            ),
            true,
        )
    }

    fn map_host_error(&self, err: HostError) -> SessionPortError {
        if err.code == "app_not_running" {
            return self.localized_app_not_running();
        }
        if err.status == 401 || err.status == 403 || err.code == "folder_unavailable" {
            return SessionPortError::new(
                SessionPortErrorCode::PermissionDenied,
                crate::localization::t("hosts.folder.denied"),
                false,
            );
        }
        if matches!(
            err.code.as_str(),
            "device_offline" | "device_disconnected" | "device_timeout" | "network_unavailable"
        ) || err.status == 0
        {
            return SessionPortError::new(
                SessionPortErrorCode::Unavailable,
                crate::localization::tf(
                    "hosts.folder.offline",
                    &[("computer", self.device_name.clone().into())],
                ),
                true,
            );
        }
        SessionPortError::unavailable(err.code)
    }
}

impl Channel1Connector for SshHostTransport {
    fn connect(&self) -> BoxFuture<'static, Result<AgentSessionClient, SessionPortError>> {
        let hosts = self.hosts.clone();
        let folder_id = self.folder_id.clone();
        let device_name = self.device_name.clone();
        Box::pin(async move {
            hosts.agent_session(&folder_id).await.map_err(|err| {
                let mapper = SshHostTransport {
                    hosts,
                    folder_id,
                    device_name,
                };
                mapper.map_host_error(err)
            })
        })
    }

    fn machine_kind(&self) -> MachineKind {
        MachineKind::RemoteHost
    }

    fn map_port_error(&self, err: SessionPortError) -> SessionPortError {
        if err.code == SessionPortErrorCode::AppNotRunning {
            return self.localized_app_not_running();
        }
        err
    }
}

/// Wraps an already-connected Channel 1 [`AgentSessionClient`].
pub struct DirectClientTransport {
    client: AgentSessionClient,
    machine_kind: MachineKind,
    workspace_root: Option<String>,
}

impl DirectClientTransport {
    pub fn new(
        client: AgentSessionClient,
        machine_kind: MachineKind,
        workspace_root: Option<String>,
    ) -> Self {
        Self {
            client,
            machine_kind,
            workspace_root,
        }
    }
}

impl Channel1Connector for DirectClientTransport {
    fn connect(&self) -> BoxFuture<'static, Result<AgentSessionClient, SessionPortError>> {
        let client = self.client.clone();
        Box::pin(async move { Ok(client) })
    }

    fn machine_kind(&self) -> MachineKind {
        self.machine_kind
    }

    fn workspace_root(&self) -> Option<String> {
        self.workspace_root.clone()
    }
}

/// Connects to an in-process [`Channel1Handler`] over a Tokio duplex
/// stream (used by tests and `dev-capture` runs without spawning a Host daemon).
pub struct DuplexServiceTransport {
    service: Arc<dyn Channel1Handler>,
    folder_id: String,
    resolve_root: RootResolver,
    allow: Allow,
    machine_kind: MachineKind,
    workspace_root: Option<String>,
}

impl DuplexServiceTransport {
    pub fn new(
        service: Arc<dyn Channel1Handler>,
        folder_id: String,
        resolve_root: RootResolver,
        allow: Allow,
        machine_kind: MachineKind,
        workspace_root: Option<String>,
    ) -> Self {
        Self {
            service,
            folder_id,
            resolve_root,
            allow,
            machine_kind,
            workspace_root,
        }
    }
}

impl Channel1Connector for DuplexServiceTransport {
    fn connect(&self) -> BoxFuture<'static, Result<AgentSessionClient, SessionPortError>> {
        let service = self.service.clone();
        let folder_id = self.folder_id.clone();
        let resolve_root = self.resolve_root.clone();
        let allow = self.allow.clone();
        Box::pin(async move {
            let (client_stream, server_stream) = tokio::io::duplex(512 * 1024);
            tokio::spawn(async move {
                server::serve(server_stream, service, folder_id, resolve_root, allow).await;
            });
            Ok(AgentSessionClient::new(client_stream).with_negotiated_protocol(
                crate::workspace::hosts::agent_session::AGENT_SESSION_PROTOCOL_VERSION,
                crate::workspace::hosts::agent_session::AGENT_SESSION_V2_OPS
                    .iter()
                    .map(|op| (*op).to_owned())
                    .collect(),
            ))
        })
    }

    fn machine_kind(&self) -> MachineKind {
        self.machine_kind
    }

    fn workspace_root(&self) -> Option<String> {
        self.workspace_root.clone()
    }
}

#[derive(Clone, Default)]
struct SelectedControls {
    provider_id: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    mode: Option<String>,
}

struct Shared {
    connector: Arc<dyn Channel1Connector>,
    client: Mutex<Option<AgentSessionClient>>,
    cached_capabilities: Mutex<Option<MachineCapabilities>>,
    selected: Mutex<SelectedControls>,
    bound_session_id: Mutex<Option<String>>,
    binding_mode: Mutex<SessionBindingMode>,
    initialized: Mutex<bool>,
    preparation: Mutex<AgentSessionPreparation>,
    reference_epoch: String,
    staged_references: Mutex<Vec<DraftReference>>,
    reference_previews: Mutex<HashMap<String, String>>,
    sessions: Arc<RunSessions>,
    listeners: Mutex<Vec<(u64, WakeListener)>>,
    next_listener: AtomicU64,
    subscriptions: Mutex<HashMap<String, JoinHandle<()>>>,
    listing_sessions: Mutex<std::collections::HashSet<String>>,
}

impl Drop for Shared {
    fn drop(&mut self) {
        if let Ok(mut subs) = self.subscriptions.lock() {
            for (_, task) in subs.drain() {
                task.abort();
            }
        }
    }
}

/// Unified Channel 1 Host client for local, remote, cloud, and in-process Hosts.
#[derive(Clone)]
pub struct HostClient {
    shared: Arc<Shared>,
}

impl HostClient {
    pub fn from_connector(connector: Arc<dyn Channel1Connector>) -> Self {
        Self {
            shared: Arc::new(Shared {
                connector,
                client: Mutex::new(None),
                cached_capabilities: Mutex::new(None),
                selected: Mutex::default(),
                bound_session_id: Mutex::new(None),
                binding_mode: Mutex::new(SessionBindingMode::Unbound),
                initialized: Mutex::new(false),
                preparation: Mutex::new(AgentSessionPreparation::Idle),
                reference_epoch: format!("ch1-{}", uuid::Uuid::new_v4()),
                staged_references: Mutex::default(),
                reference_previews: Mutex::default(),
                sessions: Arc::new(RunSessions::new(None)),
                listeners: Mutex::default(),
                next_listener: AtomicU64::new(1),
                subscriptions: Mutex::default(),
                listing_sessions: Mutex::default(),
            }),
        }
    }

    /// Connects to this computer's local PuppyOne Host over `channel1.sock`.
    pub fn local_socket(
        data_dir: PathBuf,
        workspace_root: String,
        expected_host_version: Option<String>,
    ) -> Self {
        Self::from_connector(Arc::new(LocalSocketTransport::new(
            data_dir,
            workspace_root,
            expected_host_version,
        )))
    }

    /// Connects lazily to another computer's Host over SSH Channel 1.
    pub fn remote_ssh(hosts: Arc<Hosts>, folder_id: String, device_name: String) -> Self {
        Self::from_connector(Arc::new(SshHostTransport::new(
            hosts,
            folder_id,
            device_name,
        )))
    }

    /// Wraps an already-connected Channel 1 [`AgentSessionClient`].
    pub fn direct(
        client: AgentSessionClient,
        machine_kind: MachineKind,
        workspace_root: Option<String>,
    ) -> Self {
        Self::from_connector(Arc::new(DirectClientTransport::new(
            client,
            machine_kind,
            workspace_root,
        )))
    }

    /// Connects to an in-process [`Channel1Handler`] over a duplex stream.
    pub fn duplex_service(
        service: Arc<dyn Channel1Handler>,
        folder_id: String,
        resolve_root: RootResolver,
        machine_kind: MachineKind,
        workspace_root: Option<String>,
    ) -> Self {
        Self::from_connector(Arc::new(DuplexServiceTransport::new(
            service,
            folder_id,
            resolve_root,
            Arc::new(|_| true),
            machine_kind,
            workspace_root,
        )))
    }

    /// Pre-selects a runtime/provider id (e.g., when opening a tab for `"codex"`).
    pub fn select_provider(&self, provider_id: impl Into<String>) {
        let pid = provider_id.into();
        let mut selected = self.shared.selected.lock().unwrap();
        selected.provider_id = Some(pid.clone());
        drop(selected);
        let mut mode = self.shared.binding_mode.lock().unwrap();
        if matches!(*mode, SessionBindingMode::Unbound) {
            *mode = SessionBindingMode::BoundNew { runtime_id: pid };
        }
        drop(mode);
        self.notify_listeners();
    }

    /// Pre-binds this client to an existing saved `session_id` and `provider_id`.
    pub fn bind_saved_session(&self, session_id: String, provider_id: Option<String>) {
        *self.shared.bound_session_id.lock().unwrap() = Some(session_id.clone());
        *self.shared.binding_mode.lock().unwrap() = SessionBindingMode::BoundSaved {
            session_id: session_id.clone(),
            runtime_id: provider_id.clone().unwrap_or_default(),
        };
        if let Some(pid) = provider_id {
            self.shared.selected.lock().unwrap().provider_id = Some(pid);
        }
        let _ = self.shared.sessions.ensure_listed(self, &session_id);
        let active_runs = self.shared.sessions.runs(&session_id);
        for run in active_runs {
            if run.state.is_active() {
                self.ensure_push_subscription(run.session_id.clone(), run.id.clone(), run.sequence);
            }
        }
        *self.shared.initialized.lock().unwrap() = true;
        *self.shared.preparation.lock().unwrap() = AgentSessionPreparation::Ready;
        self.notify_listeners();
    }

    /// Opens a saved conversation by loading its runs from the Host over
    /// Channel 1 and binding the session locally.
    pub fn open_saved_session(
        &self,
        session_id: &str,
        provider_id: Option<&str>,
    ) -> Result<(), SessionPortError> {
        if let Some(pid) = provider_id.filter(|p| !p.trim().is_empty()) {
            self.select_provider(pid);
        }
        let _ = self.fetch_capabilities(false);
        let _ = self.shared.sessions.ensure_listed(self, session_id)?;
        self.bind_saved_session(session_id.to_owned(), provider_id.map(str::to_owned));
        Ok(())
    }

    /// Returns the currently bound session id (from `bind_saved_session` or
    /// the last submitted turn).
    pub fn bound_session_id(&self) -> Option<String> {
        self.shared.bound_session_id.lock().unwrap().clone()
    }

    /// Triggers an immediate capabilities discovery (populates local
    /// inspection): of the chat's Agent alone once it has one, `refresh`
    /// rereading it past the Host's caches.
    pub fn discover(&self, refresh: bool) -> Result<MachineCapabilities, SessionPortError> {
        let caps = self.fetch_capabilities(refresh)?;
        *self.shared.initialized.lock().unwrap() = true;
        self.notify_listeners();
        Ok(caps)
    }

    /// Reads secret-free model connections from the Host over Channel 1 v2.
    pub fn list_model_connections(
        &self,
        refresh: bool,
    ) -> Result<ModelConnectionsRead, SessionPortError> {
        self.with_client(|c| async move { c.list_model_connections(refresh).await })
    }

    /// Reads account status for `runtime_id` over Channel 1 v2.
    pub fn read_account(
        &self,
        runtime_id: Option<String>,
        refresh: bool,
    ) -> Result<ProviderAccountStatus, SessionPortError> {
        self.with_client(|c| async move { c.read_account(runtime_id, refresh).await })
    }

    /// Lists sessions including archived ones when `include_archived` is true.
    pub fn list_sessions_with_options(
        &self,
        limit: usize,
        include_archived: bool,
    ) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.with_client(
            |c| async move { c.list_sessions_with_options(limit, include_archived).await },
        )
    }

    /// Archives or unarchives a session over Channel 1 v2.
    pub fn archive_session(
        &self,
        session_id: String,
        archived: bool,
        archive_native: bool,
    ) -> Result<bool, SessionPortError> {
        self.with_client(|c| async move {
            c.archive_session(session_id, archived, archive_native).await
        })
    }

    /// Deletes a session over Channel 1 v2.
    pub fn delete_session(
        &self,
        session_id: String,
        delete_native: bool,
    ) -> Result<(bool, bool), SessionPortError> {
        self.with_client(|c| async move { c.delete_session(session_id, delete_native).await })
    }

    /// Forks a session over Channel 1 v2.
    pub fn fork_session(
        &self,
        session_id: String,
        message_id: Option<String>,
    ) -> Result<SessionSummary, SessionPortError> {
        self.with_client(|c| async move { c.fork_session(session_id, message_id).await })
    }

    /// Compacts a session over Channel 1 v2.
    pub fn compact_session(&self, session_id: String) -> Result<bool, SessionPortError> {
        self.with_client(|c| async move { c.compact_session(session_id).await })
    }

    /// Lists background processes managed by the Host for this folder.
    pub fn list_background_processes(
        &self,
        session_id: Option<String>,
    ) -> Result<Vec<crate::agent::contract::session_port::BackgroundProcessInfo>, SessionPortError>
    {
        self.with_client(|c| async move { c.list_background_processes(session_id).await })
    }

    /// Stops a background process managed by the Host.
    pub fn stop_background_process(
        &self,
        process_id: String,
        force: bool,
    ) -> Result<crate::agent::contract::session_port::BackgroundProcessInfo, SessionPortError> {
        self.with_client(|c| async move { c.stop_background_process(process_id, force).await })
    }

    fn run_async<F, T>(&self, future: F) -> T
    where
        F: std::future::Future<Output = T>,
    {
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => tokio::task::block_in_place(|| handle.block_on(future)),
            Err(_) => runtime().block_on(future),
        }
    }

    fn client(&self) -> Result<AgentSessionClient, SessionPortError> {
        if let Some(existing) = self.shared.client.lock().unwrap().clone()
            && existing.is_open()
        {
            return Ok(existing);
        }
        let opened = self.run_async(self.shared.connector.connect())?;
        *self.shared.client.lock().unwrap() = Some(opened.clone());
        Ok(opened)
    }

    fn map_and_reset_on_disconnect(&self, err: SessionPortError) -> SessionPortError {
        if matches!(
            err.code,
            SessionPortErrorCode::Unavailable | SessionPortErrorCode::AppNotRunning
        ) {
            *self.shared.client.lock().unwrap() = None;
        }
        self.shared.connector.map_port_error(err)
    }

    fn with_client<F, Fut, T>(&self, f: F) -> Result<T, SessionPortError>
    where
        F: FnOnce(AgentSessionClient) -> Fut,
        Fut: std::future::Future<Output = Result<T, SessionPortError>>,
    {
        let client = self.client()?;
        self.run_async(f(client))
            .map_err(|err| self.map_and_reset_on_disconnect(err))
    }

    /// The Agent this chat runs, once it is chosen or bound.
    fn chat_runtime(&self) -> Option<String> {
        let bound = match &*self.shared.binding_mode.lock().unwrap() {
            SessionBindingMode::BoundNew { runtime_id }
            | SessionBindingMode::BoundSaved { runtime_id, .. } => Some(runtime_id.clone()),
            SessionBindingMode::Unbound => None,
        };
        bound
            .or_else(|| self.shared.selected.lock().unwrap().provider_id.clone())
            .filter(|id| !id.trim().is_empty())
    }

    /// The capabilities of `runtime_id` alone: the Host inspects only that
    /// Agent (`refresh` rereads it past the Host's caches). An older Host
    /// answers with every Agent; only the asked one is kept, never another.
    fn runtime_capabilities(
        &self,
        runtime_id: &str,
        refresh: bool,
    ) -> Result<MachineCapabilities, SessionPortError> {
        let asked = runtime_id.to_owned();
        let mut caps =
            self.with_client(|c| async move { c.runtime_capabilities(asked, refresh).await })?;
        caps.providers.retain(|provider| provider.id == runtime_id);
        if caps
            .runtime_readiness
            .as_ref()
            .is_some_and(|r| r.runtime_id.as_deref().is_some_and(|id| id != runtime_id))
        {
            caps.runtime_readiness = None;
        }
        Ok(caps)
    }

    /// The chat's Agent's models and sign-in, read now for the person (a
    /// model check): only that Agent is inspected, and an Agent that cannot
    /// run here says why instead of borrowing another Agent's models.
    pub fn inspect_runtime(
        &self,
        runtime_id: &str,
        refresh: bool,
    ) -> Result<RuntimeInspection, SessionPortError> {
        let caps = self.runtime_capabilities(runtime_id, refresh)?;
        let mut inspection = inspection_from_capabilities(&caps, Some(runtime_id));
        inspection.selected_runtime_id = Some(runtime_id.to_owned());
        if inspection.runtime.is_none() && inspection.readiness.is_none() {
            // A Host that predates per-runtime readiness and lists no such
            // Agent: it cannot run here.
            inspection.readiness = Some(RuntimeReadiness {
                runtime_id: Some(runtime_id.to_owned()),
                provider: runtime_id.to_owned(),
                status: "error".into(),
                code: "RUNTIME_INSPECTION_FAILED".into(),
                selectable: Some(false),
                ..RuntimeReadiness::default()
            });
        }
        Ok(inspection)
    }

    /// Reads the machine's capabilities and keeps them for the chat: its
    /// own Agent's alone once it has one, every Agent's before that.
    fn fetch_capabilities(&self, refresh: bool) -> Result<MachineCapabilities, SessionPortError> {
        let mut caps = match self.chat_runtime() {
            Some(runtime_id) => self.runtime_capabilities(&runtime_id, refresh)?,
            None => self.with_client(|c| async move { c.capabilities().await })?,
        };
        if self.shared.connector.machine_kind() == MachineKind::Local {
            let mut local_caps = MachineCapabilities::local(caps.providers.clone(), true, true);
            local_caps.reports_session_state = true;
            local_caps.supports_model_connections = true;
            local_caps.attachments.staging = true;
            local_caps.protocol_version = caps.protocol_version;
            local_caps.supported_ops = caps.supported_ops.clone();
            local_caps.runtime_readiness = caps.runtime_readiness.clone();
            caps = local_caps;
        }
        *self.shared.cached_capabilities.lock().unwrap() = Some(caps.clone());
        Ok(caps)
    }

    fn notify_listeners(&self) {
        notify_shared(&self.shared);
    }

    fn ensure_push_subscription(&self, session_id: String, run_id: String, after_seq: u64) {
        if session_id.is_empty() || run_id.is_empty() {
            return;
        }
        let Ok(client) = self.client() else {
            return;
        };
        let mut subs = self.shared.subscriptions.lock().unwrap();
        if let Some(existing) = subs.get(&run_id)
            && !existing.is_finished()
        {
            return;
        }
        let weak: Weak<Shared> = Arc::downgrade(&self.shared);
        let run_key = run_id.clone();
        let handle = runtime().spawn(async move {
            let Ok(mut sub) = client.subscribe_run_events(run_id.clone(), after_seq).await else {
                return;
            };
            let sub_id = sub.subscription_id.clone();
            let is_push = sub.is_push;
            while let Some(event) = sub.events.recv().await {
                let Some(shared) = weak.upgrade() else {
                    break;
                };
                let terminal = matches!(
                    event.kind,
                    crate::agent::contract::session_port::RunEventKind::Terminal { .. }
                ) || matches!(
                    event.kind,
                    crate::agent::contract::session_port::RunEventKind::StateChanged { state, .. }
                        if state.is_terminal()
                );
                if shared.sessions.apply_pushed_event(&session_id, &event) {
                    notify_shared(&shared);
                }
                if terminal {
                    break;
                }
            }
            if is_push {
                let _ = client.unsubscribe_events(sub_id).await;
            }
            if let Some(shared) = weak.upgrade() {
                shared.subscriptions.lock().unwrap().remove(&run_id);
            }
        });
        subs.insert(run_key, handle);
    }

    fn stage_files_command(
        &self,
        files: Vec<StageFile>,
    ) -> Result<SessionCommandOutcome, SessionPortError> {
        let mut inputs = Vec::with_capacity(files.len());
        let mut local_previews = Vec::new();
        for file in files {
            let preview_data = if file.mime.starts_with("image/") {
                file.bytes.as_ref().map(|bytes| {
                    format!(
                        "data:{};base64,{}",
                        file.mime,
                        base64::engine::general_purpose::STANDARD.encode(bytes.as_slice())
                    )
                })
            } else {
                None
            };
            let data_base64 = file
                .bytes
                .as_ref()
                .map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes.as_slice()));
            let rel_path = file.path.as_deref().and_then(|raw| {
                let ws = self.shared.connector.workspace_root()?;
                let candidate = Path::new(raw);
                if candidate.is_absolute() {
                    let canon_ws = crate::platform::paths::canonical_user_path_or_self(Path::new(&ws));
                    let canon_file = crate::platform::paths::canonical_user_path_or_self(candidate);
                    canon_file
                        .strip_prefix(&canon_ws)
                        .ok()
                        .map(|p| p.to_string_lossy().replace('\\', "/"))
                } else {
                    Some(raw.to_owned())
                }
            });
            let data_base64 = match (data_base64, &rel_path, file.path.as_deref()) {
                (Some(b64), _, _) => Some(b64),
                (None, None, Some(abs_path)) => {
                    // External file outside workspace root: read bytes inline for Channel 1.
                    let bytes = std::fs::read(abs_path).map_err(|err| {
                        SessionPortError::unavailable(format!("Unable to read file '{abs_path}': {err}"))
                    })?;
                    Some(base64::engine::general_purpose::STANDARD.encode(&bytes))
                }
                (None, Some(_), _) => None,
                (None, None, None) => None,
            };
            local_previews.push((file.name.clone(), preview_data));
            inputs.push(StageReferenceInput {
                name: file.name,
                mime_type: file.mime,
                data_base64,
                path: rel_path,
            });
        }
        let epoch = self.shared.reference_epoch.clone();
        let staged = self.with_client(|c| async move { c.stage_references(epoch, inputs).await })?;
        let added = staged.len();
        {
            let mut refs = self.shared.staged_references.lock().unwrap();
            let mut previews = self.shared.reference_previews.lock().unwrap();
            for (idx, item) in staged.into_iter().enumerate() {
                if let Some((_, Some(data_url))) = local_previews.get(idx) {
                    previews.insert(item.id.clone(), data_url.clone());
                }
                if !refs.iter().any(|existing| existing.id == item.id) {
                    refs.push(item);
                }
            }
        }
        self.notify_listeners();
        Ok(SessionCommandOutcome::Added(added))
    }

    fn add_workspace_paths_command(
        &self,
        paths: Vec<String>,
    ) -> Result<SessionCommandOutcome, SessionPortError> {
        let mut normalized = Vec::with_capacity(paths.len());
        let ws_root = self.shared.connector.workspace_root();
        for raw in paths {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let rel = if let Some(ws) = ws_root.as_deref() {
                let candidate = Path::new(trimmed);
                if candidate.is_absolute() {
                    let canon_ws = crate::platform::paths::canonical_user_path_or_self(Path::new(ws));
                    let canon_f = crate::platform::paths::canonical_user_path_or_self(candidate);
                    match canon_f.strip_prefix(&canon_ws) {
                        Ok(stripped) => stripped.to_string_lossy().replace('\\', "/"),
                        Err(_) => trimmed.to_owned(),
                    }
                } else {
                    trimmed.to_owned()
                }
            } else {
                trimmed.to_owned()
            };
            normalized.push(rel);
        }
        if normalized.is_empty() {
            return Ok(SessionCommandOutcome::Added(0));
        }
        let resolved =
            self.with_client(|c| async move { c.resolve_workspace_references(normalized).await })?;
        let added = resolved.len();
        {
            let mut refs = self.shared.staged_references.lock().unwrap();
            for item in resolved {
                if !refs.iter().any(|existing| existing.id == item.id) {
                    refs.push(item);
                }
            }
        }
        self.notify_listeners();
        Ok(SessionCommandOutcome::Added(added))
    }

    fn build_local_agent_state(
        &self,
        session_id: Option<&str>,
        caps: &MachineCapabilities,
        status: &SessionStatus,
        selected: &SelectedControls,
        references: Vec<DraftReference>,
    ) -> AgentControllerState {
        let initialized = *self.shared.initialized.lock().unwrap();
        let preparation = *self.shared.preparation.lock().unwrap();
        let selected_runtime_id = selected
            .provider_id
            .clone()
            .or_else(|| caps.providers.first().map(|p| p.id.clone()));
        let inspection = inspection_from_capabilities(
            caps,
            selected_runtime_id.as_deref(),
        );
        let projection = self.shared.sessions.current_projection(session_id);
        let phase = if !initialized {
            AgentControllerPhase::Idle
        } else if status.waiting_approval || status.waiting_question {
            AgentControllerPhase::Waiting
        } else if status.running {
            AgentControllerPhase::Running
        } else {
            AgentControllerPhase::Ready
        };
        let session = session_id.map(|sid| SessionMetadata {
            id: sid.to_owned(),
            runtime_id: selected_runtime_id.clone(),
            provider: selected_runtime_id.clone().unwrap_or_default(),
            workspace_root: self.shared.connector.workspace_root().unwrap_or_default(),
            title: status.title_hint.clone().unwrap_or_default(),
            ..SessionMetadata::default()
        });
        let control = Some(SessionControl {
            schema_version: 1,
            ..SessionControl::default()
        });
        let default_model = inspection
            .models
            .iter()
            .find(|m| m.is_default)
            .or_else(|| inspection.models.first());
        let selected_model = selected
            .model
            .clone()
            .or_else(|| default_model.map(|m| m.model.clone()));
        let selected_effort = selected.effort.clone().or_else(|| {
            selected_model.as_deref().and_then(|mid| {
                inspection
                    .models
                    .iter()
                    .find(|m| m.model == mid || m.id == mid)
                    .and_then(|m| m.default_variant.clone())
            })
        });
        let selected_mode = selected.mode.clone().or_else(|| {
            inspection.modes.as_ref().and_then(|modes| {
                modes
                    .iter()
                    .find(|m| m.is_default)
                    .or_else(|| modes.first())
                    .map(|m| m.id.clone())
            })
        });
        AgentControllerState {
            phase,
            inspection: Some(inspection),
            session,
            control,
            replica_status: ReplicaStatus::Live,
            projection,
            selected_runtime_id: selected_runtime_id.clone(),
            selected_provider_id: selected_runtime_id,
            selected_model,
            selected_effort,
            selected_mode,
            session_preparation: preparation,
            references,
            submitting: status.submitting,
            stopping: status.stopping,
            initialized,
            ..AgentControllerState::default()
        }
    }
}

fn notify_shared(shared: &Shared) {
    let listeners: Vec<WakeListener> = shared
        .listeners
        .lock()
        .unwrap()
        .iter()
        .map(|(_, l)| l.clone())
        .collect();
    for listener in listeners {
        listener();
    }
}

/// Converts Channel 1 [`MachineCapabilities`] into a [`RuntimeInspection`]
/// snapshot for local desktop UI components (`AgentChats::inspect_runtime`,
/// `AgentControllerState::inspection`).
pub fn inspection_from_capabilities(
    caps: &MachineCapabilities,
    selected_runtime_id: Option<&str>,
) -> RuntimeInspection {
    let runtimes: Vec<RuntimeCatalogEntry> = caps
        .providers
        .iter()
        .map(|p| RuntimeCatalogEntry {
            descriptor: RuntimeDescriptor {
                id: p.id.clone(),
                display_name: p.display_name.clone(),
                icon_key: p.icon_key.clone(),
                ..RuntimeDescriptor::default()
            },
            readiness: RuntimeReadiness {
                runtime_id: Some(p.id.clone()),
                provider: p.id.clone(),
                status: "ready".into(),
                code: "READY".into(),
                selectable: Some(true),
                ..RuntimeReadiness::default()
            },
        })
        .collect();
    // An asked runtime is that runtime or nothing: never another Agent's
    // models under its name.
    let active = match selected_runtime_id {
        Some(id) => caps.providers.iter().find(|p| p.id == id),
        None => caps.providers.first(),
    };
    let (runtime, readiness, models, modes) = if let Some(provider) = active {
        let descriptor = RuntimeDescriptor {
            id: provider.id.clone(),
            display_name: provider.display_name.clone(),
            icon_key: provider.icon_key.clone(),
            ..RuntimeDescriptor::default()
        };
        let readiness = RuntimeReadiness {
            runtime_id: Some(provider.id.clone()),
            provider: provider.id.clone(),
            status: "ready".into(),
            code: "READY".into(),
            selectable: Some(true),
            ..RuntimeReadiness::default()
        };
        let models = provider_models(provider);
        let modes = if provider.modes.is_empty() {
            None
        } else {
            Some(
                provider
                    .modes
                    .iter()
                    .enumerate()
                    .map(|(idx, mode_id)| crate::agent::contract::dto::Mode {
                        id: mode_id.clone(),
                        display_name: mode_id.clone(),
                        description: String::new(),
                        is_default: idx == 0,
                    })
                    .collect(),
            )
        };
        (Some(descriptor), Some(readiness), models, modes)
    } else {
        // The Host's word on why the asked runtime has no provider here.
        let readiness = caps
            .runtime_readiness
            .as_deref()
            .filter(|r| r.runtime_id.as_deref().is_none_or(|id| Some(id) == selected_runtime_id))
            .filter(|_| selected_runtime_id.is_some())
            .cloned();
        (None, readiness, Vec::new(), None)
    };
    let capabilities = Some(Capabilities {
        streaming_text: true,
        structured_tool_events: true,
        command_output_streaming: true,
        file_change_events: true,
        manual_approvals: true,
        structured_questions: caps.supports_questions,
        resume: true,
        fork: true,
        steer: caps.supports_steer,
        attachments: true,
        context_references: true,
        model_selection: !models.is_empty(),
        mode_selection: active.is_some_and(|p| !p.modes.is_empty()),
        reference_inputs: Some(ReferenceInputCapabilities {
            schema_version: 1,
            workspace: WorkspaceInputCapability {
                files: true,
                directories: true,
                ..WorkspaceInputCapability::default()
            },
            attachments: crate::agent::contract::dto::AttachmentInputCapabilities {
                image: AttachmentInputCapability {
                    accepted: true,
                    ..AttachmentInputCapability::default()
                },
                text: AttachmentInputCapability {
                    accepted: true,
                    ..AttachmentInputCapability::default()
                },
                binary: AttachmentInputCapability {
                    accepted: true,
                    ..AttachmentInputCapability::default()
                },
                ..crate::agent::contract::dto::AttachmentInputCapabilities::default()
            },
            ..ReferenceInputCapabilities::default()
        }),
        ..Capabilities::default()
    });
    RuntimeInspection {
        runtimes: Some(runtimes),
        selected_runtime_id: active.map(|p| p.id.clone()),
        runtime,
        readiness,
        models,
        modes,
        capabilities,
        ..RuntimeInspection::default()
    }
}

fn provider_models(provider: &ProviderCapability) -> Vec<Model> {
    provider
        .resolved_models()
        .into_iter()
        .map(|info| Model {
            id: info.id.clone(),
            model: info.id.clone(),
            display_name: info.display_name.unwrap_or_else(|| info.id.clone()),
            description: info.description.unwrap_or_default(),
            is_default: info.is_default,
            provider_id: Some(provider.id.clone()),
            model_id: Some(info.id),
            variants: (!info.reasoning_efforts.is_empty()).then_some(info.reasoning_efforts),
            default_variant: info.default_reasoning_effort,
            model_capabilities: Some(ModelCapabilities {
                text: "supported".into(),
                tools: "supported".into(),
                images: "supported".into(),
                reasoning: Some("supported".into()),
            }),
            ..Model::default()
        })
        .collect()
}

impl AgentSessionPort for HostClient {
    fn capabilities(&self) -> MachineCapabilities {
        if let Some(cached) = self.shared.cached_capabilities.lock().unwrap().clone() {
            return cached;
        }
        if self.shared.connector.machine_kind() == MachineKind::Local {
            // Never block the UI thread during initial panel construction;
            // `SessionCommand::Discover` fetches live provider capabilities on
            // the controller's worker thread and wakes listeners.
            let mut caps = MachineCapabilities::local(Vec::new(), true, true);
            caps.reports_session_state = true;
            caps.supports_model_connections = true;
            caps.attachments.staging = true;
            return caps;
        }
        match self.fetch_capabilities(false) {
            Ok(caps) => caps,
            Err(_) => match self.shared.connector.machine_kind() {
                MachineKind::Local => unreachable!(),
                MachineKind::Cloud => MachineCapabilities::cloud_computer(Vec::new()),
                MachineKind::RemoteHost => MachineCapabilities::remote_host(Vec::new()),
            },
        }
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.with_client(|c| async move { c.list_sessions(limit).await })
    }

    fn submit(&self, mut turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        {
            let mut selected = self.shared.selected.lock().unwrap();
            if turn.provider_id.is_some() {
                selected.provider_id = turn.provider_id.clone();
            } else if let Some(pid) = selected.provider_id.clone() {
                turn.provider_id = Some(pid);
            }
            if turn.model_id.is_some() {
                selected.model = turn.model_id.clone();
            } else if let Some(model) = selected.model.clone() {
                turn.model_id = Some(model);
            }
            if turn.effort.is_some() {
                selected.effort = turn.effort.clone();
            } else if let Some(effort) = selected.effort.clone() {
                turn.effort = Some(effort);
            }
            if turn.mode_id.is_some() {
                selected.mode = turn.mode_id.clone();
            } else if let Some(mode) = selected.mode.clone() {
                turn.mode_id = Some(mode);
            }
        }
        if self.shared.connector.machine_kind() == MachineKind::Local
            && turn.session_id.is_none()
            && let Some(bound) = self.shared.bound_session_id.lock().unwrap().clone()
        {
            turn.session_id = Some(bound);
        }
        // When the session already has an active running turn and the user
        // submits a prompt (UI composer steer), route it through Channel 1
        // `SessionControlAction::Steer` so `UnifiedSessionController::submit_draft`
        // steers live turns identically to the legacy local controller.
        if self.shared.connector.machine_kind() == MachineKind::Local
            && let Some(sid) = turn.session_id.as_deref()
        {
            let active_run = self.shared.sessions.runs(sid).into_iter().rev().find(|r| {
                r.state == DurableRunState::Running
                    && !r.stop_requested
                    && !r.awaiting_confirmation()
                    && r.questions.is_empty()
            });
            let prompt_text = turn.prompt_text();
            if let Some(active) = active_run
                && active.request_id != turn.request_id
                && !prompt_text.trim().is_empty()
            {
                return self.control(&active.id, SessionControlAction::Steer { text: prompt_text });
            }
        }
        let staged: Vec<DraftReference> = {
            let mut guard = self.shared.staged_references.lock().unwrap();
            std::mem::take(&mut *guard)
        };
        if !staged.is_empty() {
            for item in &staged {
                let already_present = turn.parts.iter().any(|p| {
                    matches!(p, InputPart::StagedReference { id } if id == &item.id)
                });
                if !already_present {
                    turn.parts.push(InputPart::StagedReference {
                        id: item.id.clone(),
                    });
                }
            }
        }
        let request_id = turn.request_id.clone();
        let result = self
            .with_client(|c| async move { c.submit(turn).await })
            .or_else(|error| {
                if error.code != SessionPortErrorCode::OutcomeUnknown {
                    return Err(error);
                }
                // The original submission may already be running. Only read
                // the receipt, and keep uncertainty if it cannot be verified.
                let lookup = request_id.clone();
                self.with_client(|c| async move { c.receipt(lookup).await })
                    .ok()
                    .flatten()
                    .filter(|r| r.request_id == request_id)
                    .ok_or(error)
            });
        match result {
            Ok(run) => {
                if !run.session_id.is_empty() {
                    *self.shared.bound_session_id.lock().unwrap() = Some(run.session_id.clone());
                }
                self.shared.reference_previews.lock().unwrap().clear();
                self.shared.sessions.track(&run);
                if run.state.is_active() {
                    self.ensure_push_subscription(
                        run.session_id.clone(),
                        run.id.clone(),
                        run.sequence,
                    );
                }
                self.notify_listeners();
                Ok(run)
            }
            Err(err) => {
                if !staged.is_empty() {
                    *self.shared.staged_references.lock().unwrap() = staged;
                }
                Err(err)
            }
        }
    }

    fn control(
        &self,
        run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        if let SessionControlAction::SetControls {
            model,
            effort,
            mode,
        } = &action
        {
            let mut selected = self.shared.selected.lock().unwrap();
            if model.is_some() {
                selected.model = model.clone();
            }
            if effort.is_some() {
                selected.effort = effort.clone();
            }
            if mode.is_some() {
                selected.mode = mode.clone();
            }
            drop(selected);
            self.notify_listeners();
            if run_id.trim().is_empty() {
                return Ok(DurableRun {
                    id: String::new(),
                    session_id: self
                        .shared
                        .bound_session_id
                        .lock()
                        .unwrap()
                        .clone()
                        .unwrap_or_default(),
                    state: DurableRunState::Succeeded,
                    ..DurableRun::default()
                });
            }
        }
        let owned_run_id = run_id.to_owned();
        let run = self.with_client(|c| async move { c.control(owned_run_id, action).await })?;
        self.shared.sessions.track(&run);
        if run.state.is_active() {
            self.ensure_push_subscription(run.session_id.clone(), run.id.clone(), run.sequence);
        }
        self.notify_listeners();
        Ok(run)
    }

    fn status(&self, session_id: Option<&str>) -> SessionStatus {
        let bound = self.shared.bound_session_id.lock().unwrap().clone();
        let effective_sid = session_id.or(bound.as_deref());
        let mut status = self.shared.sessions.status(effective_sid);
        let selected = self.shared.selected.lock().unwrap().clone();
        let caps = self.shared.cached_capabilities.lock().unwrap().clone();
        if status.runtime_id.is_none() {
            status.runtime_id = selected.provider_id.clone();
        }
        status.binding_mode = self.shared.binding_mode.lock().unwrap().clone();
        if status.controls.is_empty()
            && let Some(caps) = caps.as_ref()
        {
            let provider = selected
                .provider_id
                .as_deref()
                .and_then(|pid| caps.providers.iter().find(|p| p.id == pid))
                .or_else(|| caps.providers.first());
            if let Some(provider) = provider {
                status.controls = provider.session_controls(
                    selected.model.as_deref(),
                    selected.effort.as_deref(),
                    selected.mode.as_deref(),
                );
            }
        }
        let previews: Vec<(String, String)> = self
            .shared
            .reference_previews
            .lock()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        status.reference_previews = previews;
        if self.shared.connector.machine_kind() == MachineKind::Local {
            let effective_caps = caps.unwrap_or_else(|| {
                let mut c = MachineCapabilities::local(Vec::new(), true, true);
                c.reports_session_state = true;
                c
            });
            let refs = self.shared.staged_references.lock().unwrap().clone();
            status.agent = Some(Box::new(self.build_local_agent_state(
                effective_sid,
                &effective_caps,
                &status,
                &selected,
                refs,
            )));
        }
        status
    }

    fn read_display(
        &self,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        let bound = self.shared.bound_session_id.lock().unwrap().clone();
        let Some(effective_sid) = session_id.or(bound.as_deref()).filter(|s| !s.is_empty()) else {
            return Ok(DisplayRead::Unchanged);
        };
        let has_listeners = !self.shared.listeners.lock().unwrap().is_empty();
        if has_listeners {
            // Push-driven callers (`UnifiedSessionController` on the UI thread)
            // read strictly from the in-memory feed updated by `submit`,
            // `open_saved_session`, and Channel 1 v2 `SubscribeEvents` push
            // events — never blocking the UI thread on synchronous IPC. If a
            // saved session id has never been listed yet, kick off a single
            // background load and wake listeners when it lands.
            if !self.shared.sessions.is_known_or_listed(effective_sid)
                && self
                    .shared
                    .listing_sessions
                    .lock()
                    .unwrap()
                    .insert(effective_sid.to_owned())
            {
                let loader = self.clone();
                let sid = effective_sid.to_owned();
                runtime().spawn_blocking(move || {
                    if let Ok(runs) = loader.shared.sessions.ensure_listed(&loader, &sid) {
                        for run in &runs {
                            if run.state.is_active() {
                                loader.ensure_push_subscription(
                                    run.session_id.clone(),
                                    run.id.clone(),
                                    run.sequence,
                                );
                            }
                        }
                    }
                    loader.shared.listing_sessions.lock().unwrap().remove(&sid);
                    loader.notify_listeners();
                });
            }
            Ok(self
                .shared
                .sessions
                .read_cached_display(Some(effective_sid), after_revision))
        } else {
            let runs = self.shared.sessions.ensure_listed(self, effective_sid)?;
            for run in &runs {
                if run.state.is_active() {
                    self.ensure_push_subscription(
                        run.session_id.clone(),
                        run.id.clone(),
                        run.sequence,
                    );
                }
            }
            self.shared
                .sessions
                .read_display(self, Some(effective_sid), after_revision)
        }
    }

    fn subscribe_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) -> Option<Box<dyn FnOnce() + Send>> {
        let id = self.shared.next_listener.fetch_add(1, Ordering::SeqCst);
        self.shared.listeners.lock().unwrap().push((id, wake));
        let weak = Arc::downgrade(&self.shared);
        Some(Box::new(move || {
            if let Some(shared) = weak.upgrade() {
                shared
                    .listeners
                    .lock()
                    .unwrap()
                    .retain(|(lid, _)| *lid != id);
            }
        }))
    }

    fn workspace_root(&self) -> Option<String> {
        self.shared.connector.workspace_root()
    }

    fn command(&self, command: SessionCommand) -> Result<SessionCommandOutcome, SessionPortError> {
        match command {
            SessionCommand::Discover { refresh } => {
                let _ = self.discover(refresh)?;
                Ok(SessionCommandOutcome::Done)
            }
            SessionCommand::Prepare => {
                if self.shared.cached_capabilities.lock().unwrap().is_none() {
                    let _ = self.fetch_capabilities(false);
                }
                *self.shared.initialized.lock().unwrap() = true;
                *self.shared.preparation.lock().unwrap() = AgentSessionPreparation::Ready;
                self.notify_listeners();
                Ok(SessionCommandOutcome::Accepted(true))
            }
            SessionCommand::RefreshModelConnections => {
                let _ = self.list_model_connections(true);
                self.notify_listeners();
                Ok(SessionCommandOutcome::Done)
            }
            SessionCommand::StartModelConnection { model } => {
                self.shared.selected.lock().unwrap().model = Some(model);
                *self.shared.bound_session_id.lock().unwrap() = None;
                self.notify_listeners();
                Ok(SessionCommandOutcome::Done)
            }
            SessionCommand::StageFiles { files } => self.stage_files_command(files),
            SessionCommand::AddWorkspacePaths { paths } => self.add_workspace_paths_command(paths),
            SessionCommand::AddPathText { text } => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    return Ok(SessionCommandOutcome::Accepted(false));
                }
                match self.add_workspace_paths_command(vec![trimmed.to_owned()]) {
                    Ok(SessionCommandOutcome::Added(n)) if n > 0 => {
                        Ok(SessionCommandOutcome::Accepted(true))
                    }
                    _ => Ok(SessionCommandOutcome::Accepted(false)),
                }
            }
            SessionCommand::RemoveReference { id } => {
                let token = {
                    let mut refs = self.shared.staged_references.lock().unwrap();
                    let removed = refs
                        .iter()
                        .position(|r| r.id == id)
                        .map(|idx| refs.remove(idx));
                    removed.and_then(|r| r.token).unwrap_or_else(|| id.clone())
                };
                self.shared.reference_previews.lock().unwrap().remove(&id);
                let _ = self.with_client(|c| async move { c.revoke_references(vec![token]).await });
                self.notify_listeners();
                Ok(SessionCommandOutcome::Done)
            }
            SessionCommand::RetryReference { .. }
            | SessionCommand::RetryDisplay
            | SessionCommand::PauseDisplay => Ok(SessionCommandOutcome::Done),
            SessionCommand::ContinueFromRecovery { prompt, .. } => {
                let turn = SubmitTurn {
                    request_id: uuid::Uuid::new_v4().to_string(),
                    session_id: self.bound_session_id(),
                    parts: vec![InputPart::Text { text: prompt }],
                    ..SubmitTurn::default()
                };
                let _ = self.submit(turn)?;
                Ok(SessionCommandOutcome::Done)
            }
            SessionCommand::ManageExecutions => {
                let _ = self.list_background_processes(self.bound_session_id());
                Ok(SessionCommandOutcome::Done)
            }
        }
    }

    fn close_session(&self) {
        let mut subs = self.shared.subscriptions.lock().unwrap();
        for (_, task) in subs.drain() {
            task.abort();
        }
    }
}

impl RunSource for HostClient {
    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        let sid = session_id.to_owned();
        self.with_client(|c| async move { c.get_runs(sid).await })
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        let rid = run_id.to_owned();
        self.with_client(|c| async move { c.poll_events(rid, after_seq).await })
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::workspace::hosts::agent_session::protocol::{
        AgentSessionRequest, AgentSessionResponse, WireRequest, WireResponse,
    };
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    struct DroppedReply(AtomicU64);
    impl Channel1Connector for DroppedReply {
        fn machine_kind(&self) -> MachineKind {
            MachineKind::RemoteHost
        }
        fn connect(&self) -> BoxFuture<'static, Result<AgentSessionClient, SessionPortError>> {
            let attempt = self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                let (client, server) = tokio::io::duplex(8192);
                tokio::spawn(async move {
                    let mut server = BufReader::new(server);
                    let mut line = String::new();
                    server.read_line(&mut line).await.unwrap();
                    let request: WireRequest = serde_json::from_str(&line).unwrap();
                    if attempt == 0 {
                        assert!(matches!(
                            request.request,
                            AgentSessionRequest::Submit { .. }
                        ));
                        return;
                    }
                    let AgentSessionRequest::Receipt { request_id } = request.request else {
                        panic!("only a receipt lookup is safe after dispatch");
                    };
                    let receipt = WireResponse {
                        id: request.id,
                        error: None,
                        push: None,
                        result: Some(AgentSessionResponse::Receipt {
                            run: Some(DurableRun {
                                id: "accepted".into(),
                                session_id: "s".into(),
                                request_id,
                                state: DurableRunState::Succeeded,
                                ..Default::default()
                            }),
                        }),
                    };
                    let mut line = serde_json::to_vec(&receipt).unwrap();
                    line.push(b'\n');
                    server.get_mut().write_all(&line).await.unwrap();
                });
                Ok(AgentSessionClient::new(client))
            })
        }
    }

    #[test]
    fn reconnects_to_read_the_receipt_after_submit_loses_the_reply() {
        let connector = Arc::new(DroppedReply(AtomicU64::new(0)));
        let port = HostClient::from_connector(connector.clone());
        let run = port
            .submit(SubmitTurn {
                request_id: "unique".into(),
                parts: vec![InputPart::Text {
                    text: "once".into(),
                }],
                ..Default::default()
            })
            .unwrap();
        assert_eq!(run.id, "accepted");
        assert_eq!(run.request_id, "unique");
        assert_eq!(connector.0.load(Ordering::SeqCst), 2);
    }

    /// A Host with `antigravity` and `codex`, where `claude` is installed
    /// but signed out. `answers_one` is a Host that understands the
    /// per-runtime question; one that predates it answers with everything.
    struct Machine {
        answers_one: bool,
        asked: Mutex<Vec<(Option<String>, bool)>>,
    }

    impl crate::workspace::hosts::agent_session::Channel1Handler for Machine {
        fn handle_with_root(
            &self,
            _folder: &str,
            _root: Option<std::path::PathBuf>,
            request: AgentSessionRequest,
        ) -> Result<AgentSessionResponse, SessionPortError> {
            let AgentSessionRequest::Capabilities {
                runtime_id,
                refresh,
            } = request
            else {
                return Err(SessionPortError::unsupported("only capabilities"));
            };
            self.asked.lock().unwrap().push((runtime_id.clone(), refresh));
            let provider = |id: &str, model: &str| ProviderCapability {
                id: id.into(),
                display_name: id.into(),
                models: vec![model.into()],
                ..ProviderCapability::default()
            };
            let mut caps = MachineCapabilities::local(
                vec![provider("antigravity", "gemini-3"), provider("codex", "gpt-5.5")],
                true,
                true,
            );
            if let Some(id) = runtime_id.filter(|_| self.answers_one) {
                caps.providers.retain(|p| p.id == id);
                caps.runtime_readiness = Some(Box::new(if id == "claude" {
                    RuntimeReadiness {
                        runtime_id: Some(id.clone()),
                        provider: id,
                        status: "installed-not-authenticated".into(),
                        code: "AUTHENTICATION_REQUIRED".into(),
                        message: "Sign in to Claude Code.".into(),
                        ..RuntimeReadiness::default()
                    }
                } else {
                    RuntimeReadiness {
                        runtime_id: Some(id.clone()),
                        provider: id,
                        status: "ready".into(),
                        code: "READY".into(),
                        ..RuntimeReadiness::default()
                    }
                }));
            }
            Ok(AgentSessionResponse::Capabilities { capabilities: caps })
        }
    }

    fn client_of(answers_one: bool) -> (HostClient, Arc<Machine>) {
        let machine = Arc::new(Machine {
            answers_one,
            asked: Mutex::default(),
        });
        let client = HostClient::duplex_service(
            machine.clone(),
            "/workspace".into(),
            Arc::new(|_| Some("/workspace".into())),
            MachineKind::Local,
            Some("/workspace".into()),
        );
        (client, machine)
    }

    fn models(inspection: &RuntimeInspection) -> Vec<String> {
        inspection.models.iter().map(|m| m.id.clone()).collect()
    }

    /// A model check asks the Host about that one Agent, passes `refresh`
    /// on, and gets that Agent's models or the reason it cannot run here
    /// (a sign-in), never another Agent's.
    #[test]
    fn a_model_check_asks_about_its_agent_alone() {
        let (client, machine) = client_of(true);
        let codex = client.inspect_runtime("codex", true).unwrap();
        assert_eq!(models(&codex), ["gpt-5.5"]);
        assert_eq!(codex.selected_runtime_id.as_deref(), Some("codex"));
        assert_eq!(codex.readiness.unwrap().code, "READY");

        let claude = client.inspect_runtime("claude", false).unwrap();
        assert!(claude.models.is_empty(), "never another Agent's models");
        assert!(claude.runtime.is_none());
        assert_eq!(claude.selected_runtime_id.as_deref(), Some("claude"));
        assert_eq!(claude.readiness.unwrap().code, "AUTHENTICATION_REQUIRED");

        assert_eq!(
            *machine.asked.lock().unwrap(),
            [(Some("codex".to_owned()), true), (Some("claude".to_owned()), false)]
        );
    }

    /// A Host that predates the per-runtime question answers with every
    /// Agent: the check keeps only the asked one, and an Agent missing from
    /// the answer is a failed check, not the first Agent's models.
    #[test]
    fn a_model_check_on_an_older_host_keeps_only_its_agent() {
        let (client, _) = client_of(false);
        let codex = client.inspect_runtime("codex", false).unwrap();
        assert_eq!(models(&codex), ["gpt-5.5"]);
        let claude = client.inspect_runtime("claude", false).unwrap();
        assert!(claude.models.is_empty());
        let readiness = claude.readiness.unwrap();
        assert_ne!(readiness.status, "ready");
        assert_eq!(readiness.runtime_id.as_deref(), Some("claude"));
    }

    /// A chat bound to an Agent reads that Agent's capabilities alone when
    /// it prepares or opens a saved conversation; a chat with no Agent yet
    /// still reads every Agent.
    #[test]
    fn a_chat_reads_only_its_own_agents_capabilities() {
        let (client, machine) = client_of(true);
        client.discover(false).unwrap();
        client.select_provider("codex");
        client.discover(true).unwrap();
        let caps = client.capabilities();
        assert_eq!(
            caps.providers.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["codex"]
        );
        assert_eq!(
            *machine.asked.lock().unwrap(),
            [(None, false), (Some("codex".to_owned()), true)]
        );
    }

    /// The chat's own state never shows another Agent's models when its
    /// Agent is missing (signed out): it shows why instead.
    #[test]
    fn a_signed_out_agent_never_borrows_the_first_agents_models() {
        let mut caps = MachineCapabilities::local(
            vec![ProviderCapability {
                id: "antigravity".into(),
                models: vec!["gemini-3".into()],
                ..ProviderCapability::default()
            }],
            true,
            true,
        );
        let unasked = inspection_from_capabilities(&caps, Some("claude"));
        assert!(unasked.models.is_empty());
        assert!(unasked.runtime.is_none());
        assert!(unasked.readiness.is_none(), "nothing said yet, nothing shown");
        caps.runtime_readiness = Some(Box::new(RuntimeReadiness {
            runtime_id: Some("claude".into()),
            provider: "claude".into(),
            status: "installed-not-authenticated".into(),
            code: "AUTHENTICATION_REQUIRED".into(),
            ..RuntimeReadiness::default()
        }));
        let told = inspection_from_capabilities(&caps, Some("claude"));
        assert!(told.models.is_empty());
        assert_eq!(told.readiness.unwrap().code, "AUTHENTICATION_REQUIRED");
        // Another runtime's readiness is not this one's.
        assert!(inspection_from_capabilities(&caps, Some("codex")).readiness.is_none());
        // With no Agent asked, the first one stands (a chat before its pick).
        assert_eq!(
            inspection_from_capabilities(&caps, None)
                .runtime
                .map(|r| r.id),
            Some("antigravity".into())
        );
    }
}
