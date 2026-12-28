//! Unified Channel 1 [`AgentClient`] implementing [`AgentSessionPort`] and
//! [`RunSource`] identically across local Unix socket, remote SSH relay, and
//! in-process duplex Server transports.
use crate::agent::contract::chat_directory::{ChatKey, DirectoryChanges, ProjectDirectory, ProjectEdit};
use crate::agent::contract::dto::{
    AttachmentInputCapability, Capabilities, DraftReference, ReferenceInputCapabilities,
    RuntimeInspection, RuntimeReadiness, SessionControl, SessionMetadata, WorkspaceInputCapability,
};
use crate::agent::contract::protocol::StageFile;
use crate::agent::contract::session_port::{
    AgentAvailability, AgentCatalogMode, AgentControllerPhase, AgentControllerState,
    AgentSessionPort, AgentSessionPreparation, DisplayRead, DurableRun, DurableRunState, InputPart,
    MachineCapabilities, MachineKind, ModelConnectionsRead, ProviderAccountStatus, ReplicaStatus,
    RunEvent, RunSessions, RunSource, SessionBindingMode, SessionCommand, SessionCommandOutcome,
    SessionControlAction, SessionPortError, SessionPortErrorCode, SessionStatus, SessionSummary,
    StageReferenceInput, SubmitTurn,
};
use crate::server_access::agent_session::protocol::{AgentSessionRequest, AgentSessionResponse};
use crate::server_access::agent_session::server::RootResolver;
use crate::server_access::agent_session::{
    AgentSessionClient, Channel1Handler, connect_local_socket_with_welcome, server,
};
use crate::server_access::{CapabilityCheck, ServerError};
use crate::server_access::connections::{ServerConnections, runtime};
use base64::Engine as _;
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use tokio::task::JoinHandle;

mod follow;
mod restore;
mod watch;

type WakeListener = Arc<dyn Fn() + Send + Sync>;

/// Transport seam opening one Channel 1 [`AgentSessionClient`] to a PuppyOne
/// Server (local socket, remote SSH tunnel, or in-process duplex service).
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

/// Connects to this computer's local PuppyOne Server over its private `0600`
/// Channel 1 socket (`channel1.sock` / `channel1.token`).
pub struct LocalSocketTransport {
    data_dir: PathBuf,
    workspace_root: String,
    expected_server_version: String,
}

impl LocalSocketTransport {
    pub fn new(data_dir: PathBuf, workspace_root: String, expected_server_version: String) -> Self {
        Self {
            data_dir,
            workspace_root,
            expected_server_version,
        }
    }
}

impl Channel1Connector for LocalSocketTransport {
    fn connect(&self) -> BoxFuture<'static, Result<AgentSessionClient, SessionPortError>> {
        let dir = self.data_dir.clone();
        let folder_id = self.workspace_root.clone();
        let expected = self.expected_server_version.clone();
        Box::pin(async move {
            let (client, welcome) = connect_local_socket_with_welcome(&dir, &folder_id).await?;
            if !welcome.compatible(&expected) {
                return Err(SessionPortError::unavailable(
                    "PuppyOne Server is updating to match this App build. Try again in a moment.",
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

/// Connects to another computer's (or cloud computer's) Server over its shared
/// SSH Channel 1 tunnel (`ServerConnections::agent_session`).
pub struct SshServerTransport {
    servers: Arc<ServerConnections>,
    folder_id: String,
    device_name: String,
}

impl SshServerTransport {
    pub fn new(servers: Arc<ServerConnections>, folder_id: String, device_name: String) -> Self {
        Self {
            servers,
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

    fn map_server_error(&self, err: ServerError) -> SessionPortError {
        if err.code == "app_not_running" {
            return self.localized_app_not_running();
        }
        use crate::server_access::files::Availability;
        let availability = Availability::of(&err);
        if availability != Availability::Online {
            return SessionPortError::new(
                if availability.retryable() || availability == Availability::Protocol {
                    SessionPortErrorCode::Unavailable
                } else {
                    SessionPortErrorCode::PermissionDenied
                },
                availability.message(&self.device_name),
                availability.retryable(),
            );
        }
        SessionPortError::unavailable(err.code)
    }
}

impl Channel1Connector for SshServerTransport {
    fn connect(&self) -> BoxFuture<'static, Result<AgentSessionClient, SessionPortError>> {
        let servers = self.servers.clone();
        let folder_id = self.folder_id.clone();
        let device_name = self.device_name.clone();
        Box::pin(async move {
            servers.agent_session(&folder_id).await.map_err(|err| {
                let mapper = SshServerTransport {
                    servers,
                    folder_id,
                    device_name,
                };
                mapper.map_server_error(err)
            })
        })
    }

    fn machine_kind(&self) -> MachineKind {
        MachineKind::RemoteComputer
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
/// stream (used by tests and `dev-capture` runs without spawning a Server daemon).
pub struct DuplexServiceTransport {
    service: Arc<dyn Channel1Handler>,
    folder_id: String,
    resolve_root: RootResolver,
    allow: CapabilityCheck,
    machine_kind: MachineKind,
    workspace_root: Option<String>,
}

impl DuplexServiceTransport {
    pub fn new(
        service: Arc<dyn Channel1Handler>,
        folder_id: String,
        resolve_root: RootResolver,
        allow: CapabilityCheck,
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
            Ok(
                AgentSessionClient::new(client_stream).with_negotiated_protocol(
                    crate::server_access::agent_session::AGENT_SESSION_PROTOCOL_VERSION,
                    crate::server_access::agent_session::AGENT_SESSION_V2_OPS
                        .iter()
                        .map(|op| (*op).to_owned())
                        .collect(),
                ),
            )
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

struct DraftAttachments {
    epoch: String,
    references: Mutex<Vec<DraftReference>>,
    previews: Mutex<HashMap<String, String>>,
}

struct Shared {
    connector: Arc<dyn Channel1Connector>,
    client: Mutex<Option<AgentSessionClient>>,
    cached_capabilities: Mutex<Option<MachineCapabilities>>,
    selected: Mutex<SelectedControls>,
    bound_session_id: Mutex<Option<String>>,
    binding_mode: Mutex<SessionBindingMode>,
    restore_error: Mutex<Option<SessionPortError>>,
    initialized: Mutex<bool>,
    preparation: Mutex<AgentSessionPreparation>,
    draft: Arc<DraftAttachments>,
    sessions: Arc<RunSessions>,
    listeners: Mutex<Vec<(u64, WakeListener)>>,
    next_listener: AtomicU64,
    subscriptions: Mutex<HashMap<String, JoinHandle<()>>>,
    watch: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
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

/// A snapshot belongs to the connection that produced it. Keeping the
/// receiver alive retains that link, without polling or a second tunnel.
pub struct AgentCatalogStream {
    pub capabilities: MachineCapabilities,
    pub updates: CatalogUpdates,
}

pub struct CatalogUpdates {
    changes: tokio::sync::watch::Receiver<()>,
    client: AgentClient,
}

impl CatalogUpdates {
    pub async fn changed(&mut self) -> bool {
        self.changes.changed().await.is_ok()
    }

    pub fn client(&self) -> AgentClient {
        self.client.clone()
    }
}

pub(super) fn needs_login_recheck(caps: &MachineCapabilities) -> bool {
    caps.agent_list
        .iter()
        .flatten()
        .any(|row| row.availability == AgentAvailability::SignInRequired)
}

fn normalize_catalog(caps: &mut MachineCapabilities) {
    let mut ids = std::collections::HashSet::new();
    if let Some(rows) = &mut caps.agent_list {
        rows.retain(|row| !row.id.trim().is_empty() && ids.insert(row.id.clone()));
        ids.clear();
    }
    caps.providers.retain(|p| {
        !p.id.trim().is_empty()
            && ids.insert(p.id.clone())
            && caps.agent_list.as_ref().is_none_or(|rows| {
                rows.iter()
                    .any(|row| row.id == p.id && row.availability == AgentAvailability::Ready)
            })
    });
}

/// Unified Channel 1 Server client for local, remote, cloud, and in-process ServerConnections.
#[derive(Clone)]
pub struct AgentClient {
    shared: Arc<Shared>,
}

impl Shared {
    fn scoped_client(&self, client: AgentSessionClient) -> AgentSessionClient {
        if self.connector.machine_kind() == MachineKind::RemoteComputer {
            client.for_session(
                self.binding_mode
                    .lock()
                    .unwrap()
                    .session_id()
                    .map(str::to_owned),
            )
        } else {
            client
        }
    }
}

impl AgentClient {
    pub fn from_connector(connector: Arc<dyn Channel1Connector>) -> Self {
        let draft = Arc::new(DraftAttachments {
            epoch: format!("ch1-{}", uuid::Uuid::new_v4()),
            references: Mutex::default(),
            previews: Mutex::default(),
        });
        Self::with_draft(connector, draft)
    }

    /// A different conversation for the same composer and folder. Only its
    /// unsent attachments follow it, never the runtime, controls or session.
    pub fn new_session_for_draft(&self) -> Self {
        Self::with_draft(self.shared.connector.clone(), self.shared.draft.clone())
    }

    fn with_draft(connector: Arc<dyn Channel1Connector>, draft: Arc<DraftAttachments>) -> Self {
        Self {
            shared: Arc::new(Shared {
                connector,
                client: Mutex::new(None),
                cached_capabilities: Mutex::new(None),
                selected: Mutex::default(),
                bound_session_id: Mutex::new(None),
                binding_mode: Mutex::new(SessionBindingMode::Unbound),
                restore_error: Mutex::new(None),
                initialized: Mutex::new(false),
                preparation: Mutex::new(AgentSessionPreparation::Idle),
                draft,
                sessions: Arc::new(RunSessions::new(None)),
                listeners: Mutex::default(),
                next_listener: AtomicU64::new(1),
                subscriptions: Mutex::default(),
                watch: Mutex::default(),
                listing_sessions: Mutex::default(),
            }),
        }
    }

    /// Connects to this computer's local PuppyOne Server over `channel1.sock`.
    pub fn local_socket(
        data_dir: PathBuf,
        workspace_root: String,
        expected_server_version: String,
    ) -> Self {
        Self::from_connector(Arc::new(LocalSocketTransport::new(
            data_dir,
            workspace_root,
            expected_server_version,
        )))
    }

    /// Connects lazily to another computer's Server over SSH Channel 1.
    pub fn remote_ssh(
        servers: Arc<ServerConnections>,
        folder_id: String,
        device_name: String,
    ) -> Self {
        Self::from_connector(Arc::new(SshServerTransport::new(
            servers,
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
        let mut mode = self.shared.binding_mode.lock().unwrap();
        if mode.is_locked() || pid.trim().is_empty() {
            return;
        }
        self.shared.selected.lock().unwrap().provider_id = Some(pid.clone());
        *mode = SessionBindingMode::BoundNew { runtime_id: pid };
        drop(mode);
        self.notify_listeners();
    }

    /// Returns the currently bound session id (from `bind_saved_session` or
    /// the last submitted turn).
    pub fn bound_session_id(&self) -> Option<String> {
        self.shared
            .binding_mode
            .lock()
            .unwrap()
            .session_id()
            .map(str::to_owned)
            .or_else(|| self.shared.bound_session_id.lock().unwrap().clone())
    }

    /// A retained chat can be inspected on every workbench notification.
    /// Reading its last advertisement must never open a transport.
    pub(crate) fn cached_capabilities(&self) -> Option<MachineCapabilities> {
        self.shared.cached_capabilities.lock().unwrap().clone()
    }

    /// One machine-scoped discovery API for local IPC, peer SSH and reached
    /// cloud computers. Subscribe before issuing the request so a concurrent
    /// install or login cannot land between the reply and registration.
    pub fn agent_catalog(
        &self,
        mode: AgentCatalogMode,
        refresh: bool,
    ) -> Result<AgentCatalogStream, SessionPortError> {
        self.read_catalog(mode, refresh, false)
    }

    pub(super) fn read_catalog(
        &self,
        mode: AgentCatalogMode,
        refresh: bool,
        opening: bool,
    ) -> Result<AgentCatalogStream, SessionPortError> {
        let (mut caps, changes) = self.with_client(move |client| async move {
            let changes = client.catalog_changes();
            let mut caps = client.query_capabilities(None, refresh, Some(mode)).await?;
            // A CLI login outside PuppyOne need not invalidate a cached negative.
            // Recheck it once on picker entry, before publishing a default. A
            // refresh itself invalidates the catalog, so never do this on push.
            if opening
                && !refresh
                && mode == AgentCatalogMode::Detailed
                && needs_login_recheck(&caps)
            {
                caps = client.query_capabilities(None, true, Some(mode)).await?;
            }
            Ok((caps, changes))
        })?;
        normalize_catalog(&mut caps);
        if mode == AgentCatalogMode::Detailed && self.chat_runtime().is_none() {
            *self.shared.cached_capabilities.lock().unwrap() = Some(caps.clone());
            *self.shared.initialized.lock().unwrap() = true;
            self.notify_listeners();
        }
        Ok(AgentCatalogStream {
            capabilities: caps,
            updates: CatalogUpdates {
                changes,
                client: self.clone(),
            },
        })
    }

    /// Triggers an immediate capabilities discovery (populates local
    /// inspection): of the chat's Agent alone once it has one, `refresh`
    /// rereading it past the Server's caches.
    pub fn discover(&self, refresh: bool) -> Result<MachineCapabilities, SessionPortError> {
        let caps = self.fetch_capabilities(refresh)?;
        *self.shared.initialized.lock().unwrap() = true;
        self.notify_listeners();
        Ok(caps)
    }

    /// Reads secret-free model connections from the Server over Channel 1 v2.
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

    // Never expose a peer's raw protocol error in a sidebar. Keep typed codes
    // intact for authorization, retry and diagnostics on both desktop and mobile.
    fn directory_error(mut error: SessionPortError, editing: bool) -> SessionPortError {
        let key = match error.code {
            SessionPortErrorCode::Unsupported => "hosts.groups.unsupported",
            SessionPortErrorCode::PermissionDenied | SessionPortErrorCode::Unauthorized => {
                "hosts.groups.denied"
            }
            _ if editing => "hosts.groups.editFailed",
            SessionPortErrorCode::AppNotRunning => return error,
            _ => "hosts.groups.failed",
        };
        error.message = crate::localization::t(key).to_owned();
        error
    }

    /// Exercise the raw directory transport in cross-crate server tests.
    #[cfg(feature = "test-support")]
    pub fn projects_for_test(
        &self,
        edits: Vec<ProjectEdit>,
    ) -> Result<(ProjectDirectory, tokio::sync::watch::Receiver<()>), SessionPortError> {
        self.projects(edits)
    }

    /// Register the invalidation listener before requesting page one, including on reconnect.
    /// An unsupported directory is an error, never an invitation to query list_sessions.
    pub(crate) fn projects(
        &self,
        edits: Vec<ProjectEdit>,
    ) -> Result<(ProjectDirectory, tokio::sync::watch::Receiver<()>), SessionPortError> {
        let editing = !edits.is_empty();
        self.with_client(|client| async move {
            let changes = client.project_changes();
            let directory = client.project_directory(edits).await?;
            Ok((directory, changes))
        })
        .map_err(|e| Self::directory_error(e, editing))
    }

    /// The catalog is an expectation, not authority. Only the Server selects
    /// the actual scope. Never paint a wrong-scope reply as an empty computer.
    pub(crate) fn projects_for_grant(
        &self,
        is_home: bool,
        edits: Vec<ProjectEdit>,
    ) -> Result<(ProjectDirectory, tokio::sync::watch::Receiver<()>), SessionPortError> {
        if !is_home && !edits.is_empty() {
            return Err(Self::directory_error(
                SessionPortError::permission_denied("Folder projects are read-only."),
                true,
            ));
        }
        let result = self.projects(edits)?;
        if result.0.is_single_folder() == is_home {
            return Err(Self::directory_error(
                SessionPortError::permission_denied("Directory scope changed."),
                false,
            ));
        }
        Ok(result)
    }

    pub(crate) fn sync_local_directory(
        &self,
        edits: Vec<(ChatKey, bool)>,
        after: i64,
    ) -> Result<DirectoryChanges, SessionPortError> {
        if self.shared.connector.machine_kind() != MachineKind::Local {
            return Err(SessionPortError::permission_denied("Local IPC required."));
        }
        let editing = !edits.is_empty();
        self.with_client(|client| async move {
            match client
                .request(AgentSessionRequest::LocalDirectory { edits, after })
                .await?
            {
                AgentSessionResponse::LocalDirectory { changes } => Ok(changes),
                _ => Err(SessionPortError::unavailable(
                    "Unexpected local directory response.",
                )),
            }
        })
        .map_err(|e| Self::directory_error(e, editing))
    }

    pub fn list_sessions_with_options(
        &self,
        limit: usize,
        include_archived: bool,
    ) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.with_client(
            |c| async move { c.list_sessions_with_options(limit, include_archived).await },
        )
    }

    pub fn rename_session(
        &self,
        session_id: String,
        title: String,
    ) -> Result<String, SessionPortError> {
        let id = session_id.clone();
        let saved = self.with_client(|c| async move { c.rename_session(id, title).await })?;
        self.shared
            .sessions
            .install_title(&session_id, Some(saved.clone()));
        Ok(saved)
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

    /// Lists background processes managed by the Server for this folder.
    pub fn list_background_processes(
        &self,
        session_id: Option<String>,
    ) -> Result<Vec<crate::agent::contract::session_port::BackgroundProcessInfo>, SessionPortError>
    {
        self.with_client(|c| async move { c.list_background_processes(session_id).await })
    }

    /// Stops a background process managed by the Server.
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
            return Ok(self.shared.scoped_client(existing));
        }
        let opened = self.run_async(self.shared.connector.connect())?;
        *self.shared.client.lock().unwrap() = Some(opened.clone());
        Ok(self.shared.scoped_client(opened))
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
    pub(crate) fn chat_runtime(&self) -> Option<String> {
        let bound = self
            .shared
            .binding_mode
            .lock()
            .unwrap()
            .runtime_id()
            .map(str::to_owned);
        bound
            .or_else(|| self.shared.selected.lock().unwrap().provider_id.clone())
            .filter(|id| !id.trim().is_empty())
    }

    /// An explicit reply selection replaces the pair, including clearing an old
    /// reasoning level when the next model does not support reasoning.
    pub(crate) fn select_reply_model(&self, model: String, effort: Option<String>) {
        let mut selected = self.shared.selected.lock().unwrap();
        selected.model = Some(model);
        selected.effort = effort;
    }

    /// The capabilities of `runtime_id` alone: the Server inspects only that
    /// Agent (`refresh` rereads it past the Server's caches). An older Server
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
            // A Server that predates per-runtime readiness and lists no such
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
            None => self
                .with_client(|c| async move { c.query_capabilities(None, refresh, None).await })?,
        };
        if self.shared.connector.machine_kind() == MachineKind::Local {
            let mut local_caps = MachineCapabilities::local(caps.providers.clone(), true, true);
            local_caps.reports_session_state = true;
            local_caps.supports_model_connections = true;
            local_caps.attachments.staging = true;
            local_caps.supports_queue = caps.supports_queue;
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
        let epoch = self.shared.draft.epoch.clone();
        let staged = self.with_client(|c| async move { c.stage_references(epoch, inputs).await })?;
        let added = staged.len();
        {
            let mut refs = self.shared.draft.references.lock().unwrap();
            let mut previews = self.shared.draft.previews.lock().unwrap();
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
            let mut refs = self.shared.draft.references.lock().unwrap();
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
        let selected_runtime_id = selected.provider_id.clone().or_else(|| {
            caps.providers
                .first()
                .filter(|_| session_id.is_none())
                .map(|p| p.id.clone())
        });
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
            title: status.record_title.clone().unwrap_or_default(),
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
    let mut inspection = crate::application::chat::domain::runtime_inventory::runtime_inventory(
        caps,
        selected_runtime_id,
    );
    inspection.capabilities = Some(Capabilities {
        streaming_text: true,
        structured_tool_events: true,
        command_output_streaming: true,
        file_change_events: true,
        manual_approvals: true,
        structured_questions: caps.supports_questions,
        resume: true,
        fork: true,
        steer: caps.supports_steer,
        queue: caps.supports_queue,
        attachments: true,
        context_references: true,
        model_selection: !inspection.models.is_empty(),
        mode_selection: !inspection.mode_list().is_empty(),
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
    inspection
}

impl AgentSessionPort for AgentClient {
    fn chat_computers(
        &self,
        session_id: String,
        update: Option<crate::agent::contract::session_port::ChatComputerUpdate>,
    ) -> Result<Vec<crate::agent::contract::session_port::ChatComputer>, SessionPortError> {
        if self.shared.connector.machine_kind() != MachineKind::Local {
            return Err(SessionPortError::permission_denied("Local IPC required."));
        }
        self.with_client(|client| async move {
            match client
                .request(AgentSessionRequest::ChatComputers { session_id, update })
                .await?
            {
                AgentSessionResponse::ChatComputers { selections } => Ok(selections),
                _ => Err(SessionPortError::unavailable(
                    "Unexpected chat computers response.",
                )),
            }
        })
    }

    fn chat_computer(
        &self,
        session_id: String,
        remove: Option<crate::agent::contract::session_port::ChatComputer>,
    ) -> Result<Option<crate::agent::contract::session_port::ChatComputer>, SessionPortError> {
        if self.shared.connector.machine_kind() != MachineKind::Local {
            return Err(SessionPortError::permission_denied("Local IPC required."));
        }
        self.with_client(|client| async move {
            match client
                .request(AgentSessionRequest::ChatComputer { session_id, remove })
                .await?
            {
                AgentSessionResponse::ChatComputer { selection } => Ok(selection),
                _ => Err(SessionPortError::unavailable(
                    "Unexpected chat computer response.",
                )),
            }
        })
    }

    fn capabilities(&self) -> MachineCapabilities {
        if let Some(cached) = self.cached_capabilities() {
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
                MachineKind::RemoteComputer => MachineCapabilities::remote_computer(Vec::new()),
            },
        }
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        self.with_client(|c| async move { c.list_sessions(limit).await })
    }

    fn submit(&self, mut turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        // A stale picker or a late controller update cannot reroute a bound
        // conversation, even if the replacement is a valid provider here.
        let binding = self.shared.binding_mode.lock().unwrap().clone();
        if matches!(binding, SessionBindingMode::Restoring { .. }) {
            return Err(SessionPortError::conflict(
                "Wait for the Server to confirm the chat's Agent.",
            ));
        }
        if let Some(sid) = binding.session_id() {
            if turn.session_id.as_deref().is_some_and(|id| id != sid) {
                return Err(SessionPortError::conflict(
                    "This tab belongs to another chat.",
                ));
            }
            turn.session_id = Some(sid.to_owned());
        }
        if let Some(bound) = self.chat_runtime() {
            if turn.provider_id.as_ref().is_some_and(|id| id != &bound) {
                return Err(SessionPortError::conflict(
                    "This chat is bound to another Agent.",
                ));
            }
            turn.provider_id = Some(bound);
        }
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
            // A turn is not a settings write. In particular a rejected mode
            // must not become the implicit policy on the next submission.
            if turn.mode_id.is_none() {
                turn.mode_id.clone_from(&selected.mode);
            }
        }
        if self.shared.connector.machine_kind() == MachineKind::Local
            && turn.session_id.is_none()
            && let Some(bound) = self.shared.bound_session_id.lock().unwrap().clone()
        {
            turn.session_id = Some(bound);
        }
        // Submit always means a new request. Only an explicit Steer control
        // may change the active turn, even if this client is on the Server.
        let staged: Vec<DraftReference> = {
            let mut guard = self.shared.draft.references.lock().unwrap();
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
        let expected_session = turn.session_id.clone();
        let expected_agent = turn.provider_id.clone();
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
            })
            .and_then(|run| {
                if run.request_id != request_id
                    || run.session_id.trim().is_empty()
                    || expected_session
                        .as_ref()
                        .is_some_and(|sid| sid != &run.session_id)
                    || matches!((&expected_agent, &run.provider_id), (Some(a), Some(b)) if a != b)
                {
                    // It may have run. Never adopt a foreign receipt or encourage a resend.
                    return Err(SessionPortError::outcome_unknown(
                        "Unexpected chat or Agent in submit reply.",
                    ));
                }
                Ok(run)
            });
        match result {
            Ok(run) => {
                if !run.session_id.is_empty() {
                    let mut mode = self.shared.binding_mode.lock().unwrap();
                    if let SessionBindingMode::BoundNew { runtime_id } = &*mode {
                        *mode = SessionBindingMode::BoundSaved {
                            session_id: run.session_id.clone(),
                            runtime_id: runtime_id.clone(),
                        };
                    } else if !mode.is_locked() {
                        *self.shared.bound_session_id.lock().unwrap() =
                            Some(run.session_id.clone());
                    }
                }
                self.shared.draft.previews.lock().unwrap().clear();
                self.shared.sessions.track(&run);
                if run.state.is_active() {
                    self.ensure_push_subscription(&run);
                }
                self.watch_bound_chat();
                self.notify_listeners();
                Ok(run)
            }
            Err(err) => {
                if !staged.is_empty() {
                    *self.shared.draft.references.lock().unwrap() = staged;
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
        if self.restoring() {
            return Err(SessionPortError::conflict(
                "Wait for the Server to confirm the chat's Agent.",
            ));
        }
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
                    session_id: self.bound_session_id().unwrap_or_default(),
                    state: DurableRunState::Succeeded,
                    ..DurableRun::default()
                });
            }
        }
        let owned_run_id = run_id.to_owned();
        let run = self.with_client(|c| async move { c.control(owned_run_id, action).await })?;
        self.shared.sessions.track(&run);
        if run.state.is_active() {
            self.ensure_push_subscription(&run);
        }
        self.notify_listeners();
        Ok(run)
    }

    fn status(&self, session_id: Option<&str>) -> SessionStatus {
        let binding = self.shared.binding_mode.lock().unwrap().clone();
        let last = self.shared.bound_session_id.lock().unwrap().clone();
        let effective_sid = binding.session_id().or(session_id).or(last.as_deref());
        let mut status = self.shared.sessions.status(effective_sid);
        let mut selected = self.shared.selected.lock().unwrap().clone();
        let caps = self.shared.cached_capabilities.lock().unwrap().clone();
        if binding.is_locked() {
            selected.provider_id = binding.runtime_id().map(str::to_owned);
        }
        status.runtime_id = selected.provider_id.clone();
        if matches!(binding, SessionBindingMode::Restoring { .. }) {
            let error = self.shared.restore_error.lock().unwrap().clone();
            status.loading = error.is_none();
            status.diagnostic =
                error.map(
                    |error| crate::agent::contract::session_port::SessionDiagnostic {
                        summary: error.message,
                        blocking: true,
                        retryable: true,
                        ..Default::default()
                    },
                );
        }
        if status.controls.is_empty()
            && let Some(caps) = caps.as_ref()
        {
            let provider = match selected.provider_id.as_deref() {
                Some(pid) => caps.providers.iter().find(|p| p.id == pid),
                None if effective_sid.is_none() => caps.providers.first(),
                None => None,
            };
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
            .draft
            .previews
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
            let refs = self.shared.draft.references.lock().unwrap().clone();
            status.agent = Some(Box::new(self.build_local_agent_state(
                effective_sid,
                &effective_caps,
                &status,
                &selected,
                refs,
            )));
        }
        status.binding_mode = binding;
        status
    }

    fn read_display(
        &self,
        session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        let bound = self.bound_session_id();
        if let Some(sid) = self.shared.binding_mode.lock().unwrap().session_id()
            && session_id.is_some_and(|id| id != sid)
        {
            return Err(SessionPortError::conflict(
                "This tab belongs to another chat.",
            ));
        }
        let Some(effective_sid) = session_id.or(bound.as_deref()).filter(|s| !s.is_empty()) else {
            return Ok(DisplayRead::Unchanged);
        };
        if self.restoring() {
            return Ok(self
                .shared
                .sessions
                .read_cached_display(Some(effective_sid), after_revision));
        }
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
                                loader.ensure_push_subscription(run);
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
                    self.ensure_push_subscription(run);
                }
            }
            self.shared
                .sessions
                .read_display(self, Some(effective_sid), after_revision)
        }
    }

    fn retry(&self) -> Result<(), SessionPortError> {
        self.retry_restore()
    }

    fn subscribe_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) -> Option<Box<dyn FnOnce() + Send>> {
        let id = self.shared.next_listener.fetch_add(1, Ordering::SeqCst);
        self.shared.listeners.lock().unwrap().push((id, wake));
        self.watch_bound_chat();
        let weak = Arc::downgrade(&self.shared);
        Some(Box::new(move || {
            if let Some(shared) = weak.upgrade() {
                let mut listeners = shared.listeners.lock().unwrap();
                listeners.retain(|(lid, _)| *lid != id);
                if listeners.is_empty() {
                    shared.watch.lock().unwrap().take();
                }
            }
        }))
    }

    fn workspace_root(&self) -> Option<String> {
        self.shared.connector.workspace_root()
    }

    fn command(&self, command: SessionCommand) -> Result<SessionCommandOutcome, SessionPortError> {
        match command {
            SessionCommand::Discover { refresh } => {
                if !self.restoring() {
                    let _ = self.discover(refresh)?;
                }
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
                if self
                    .shared
                    .binding_mode
                    .lock()
                    .unwrap()
                    .session_id()
                    .is_some()
                {
                    return Err(SessionPortError::conflict(
                        "Start a new chat to change the connection.",
                    ));
                }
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
                    let mut refs = self.shared.draft.references.lock().unwrap();
                    let removed = refs
                        .iter()
                        .position(|r| r.id == id)
                        .map(|idx| refs.remove(idx));
                    removed.and_then(|r| r.token).unwrap_or_else(|| id.clone())
                };
                self.shared.draft.previews.lock().unwrap().remove(&id);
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
        self.shared.watch.lock().unwrap().take();
        let mut subs = self.shared.subscriptions.lock().unwrap();
        for (_, task) in subs.drain() {
            task.abort();
        }
    }
}

impl RunSource for AgentClient {
    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        let sid = session_id.to_owned();
        let (header, runs) = self.with_client(|c| async move { c.session_runs(sid).await })?;
        self.shared
            .sessions
            .install_title(session_id, header.and_then(|s| s.title));
        Ok(runs)
    }

    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        let rid = run_id.to_owned();
        self.with_client(|c| async move { c.poll_events(rid, after_seq).await })
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/chat/integration/po_client/server_access/agent/channel/client.rs"]
mod integration_tests;
