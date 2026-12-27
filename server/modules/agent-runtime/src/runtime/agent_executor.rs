//! Server implementation of [`ServerAgentExecutor`]
//! backed by `po-agent`'s real [`AgentEngineHandle`].
//!
//! Keeps the crate DAG strictly downward (the Server program composes the
//! engine, the products and `po-client`; `po-client` never depends on
//! `po-agent`).
//!
//! Security boundary:
//! - Every turn execution requires an authoritative `folder_root` resolved by
//!   `ServerSsh` from the Server's local `Folders` registry after checking
//!   `Capability::Agent`. Missing or non-directory roots are refused with
//!   `PermissionDenied`.
//! - Only canonicalized granted folder roots are authorized on the Server's
//!   internal `AgentEngineHandle`.
use crate::agent::contract::dto::{
    AccountState, AgentProjection, ControlCommand, DraftReference, LocalConnectionsSnapshot,
    OperationFailure, Receipt, RuntimeInspection, RuntimeReadiness, SessionControl, SessionFrame,
    SessionOpenResult, SessionSnapshot,
};
use crate::agent::contract::operation_error::read_agent_operation_failure;
use crate::agent::contract::protocol::{
    AgentEvent, AgentOperation, AgentRequest, AgentResponse, ApprovalDecision,
    CommandPreconditions, CreateSession, FeedAck, InterruptTurn, ListSessions, OpenSession,
    ResolveApproval, ResolveQuestion, ResolveWorkspaceReferences, ResumeSession, RevokeReferences,
    RuntimeQuery, SessionTarget, StageFile, StageReferences, StartTurn, SteerTurn,
};
use crate::agent::contract::session_port::{
    AgentAvailability, AgentCatalogMode, AgentListing, BackgroundProcessInfo,
    BackgroundProcessOutput, BackgroundProcessState, DurableRun, DurableRunState,
    IncrementalRunProjector, IncrementalStep, InputPart, ModelConnectionsRead,
    ProviderAccountStatus, ProviderCapability, ProviderModelInfo, RunEventKind,
    ServerManagedComputeInfo, ServerModelConnectionInfo, SessionPortError, SessionPortErrorCode,
    SessionSummary, StageReferenceInput, SubmitTurn, turn_failure_reason,
};
use crate::agent::model_connections::ModelConnectionService;
use crate::platform::host_budget::{Budget, Cleanup, Row};
use crate::runtime::channel1::server::SessionRunHistory;
use crate::runtime::channel1::{
    AgentSessionService, ServerAgentExecutor, ServerExecutionContext, ServerExecutionMode,
    ServerExecutionOutput, ServerRunSink,
};
use base64::Engine as _;
use po_providers::{AgentEngineHandle, AgentEngineOptions, start_production_engine};
use po_server_runtime::agent_session::is_home_directory;
use po_server_runtime::protocol::relative_path;
use po_server_runtime::relay::runtime;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

mod bindings;
mod inventory;
use crate::runtime::channel1::server::AgentCatalog;
pub(crate) use inventory::CatalogRevision;
mod run_projection;
mod subscriptions;

#[cfg(test)]
use bindings::recovered_run_id;
use bindings::{BoundRun, BoundSession};
pub use inventory::providers_from_inspection;
pub use run_projection::project_projection_to_durable_runs;
#[cfg(test)]
pub use run_projection::project_to_server_output;
pub use subscriptions::{FeedControl, SessionFrameDispatcher};
use subscriptions::{HandleFeedControl, confirmed_outcome};

/// Virtual window ID used by the Window process's Channel 1 remote proxy when
/// operating on `po-agent`'s single `AgentEngineHandle`.
pub use crate::agent::contract::session_status::HOST_VIRTUAL_WINDOW_ID;

/// Principal window ID used by the local computer's Channel 1 socket server so
/// local desktop conversations are never classified as remote-initiated (and
/// distinct from legacy `HostServer`'s `0x504f_4c48_0000` during coexistence).
pub const LOCAL_HOST_PRINCIPAL_WINDOW: u64 = 0x504f_4c48_0001;

/// Abstract server-side runtime driver seam separating [`RuntimeAgentExecutor`]'s
/// folder-grant enforcement from [`AgentEngineHandle`]'s live process runtime (enabling
/// deterministic tests over real `russh` without spawning external CLIs).
pub trait ServerRuntimeDriver: Send + Sync {
    fn release_guest_root(&self, _root: &Path) {}
    fn authorize_control(&self, _root: &Path) -> Result<(), SessionPortError> {
        Ok(())
    }

    fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError>;

    fn agent_catalog(
        &self,
        _mode: AgentCatalogMode,
        _refresh: bool,
    ) -> Result<AgentCatalog, SessionPortError> {
        Ok(AgentCatalog {
            providers: self.discover_providers()?,
            listings: None,
        })
    }

    fn catalog_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        None
    }
    /// One runtime's provider and readiness, inspecting only that runtime
    /// (see [`ServerAgentExecutor::runtime_capabilities`]).
    fn discover_runtime(
        &self,
        runtime_id: &str,
        _refresh: bool,
    ) -> Result<(Vec<ProviderCapability>, Option<RuntimeReadiness>), SessionPortError> {
        Ok((
            self.discover_providers()?
                .into_iter()
                .filter(|provider| provider.id == runtime_id)
                .collect(),
            None,
        ))
    }
    fn run_turn(
        &self,
        root_path: &Path,
        ctx: &ServerExecutionContext,
    ) -> Result<ServerExecutionOutput, SessionPortError>;
    fn resolve_approval(
        &self,
        root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
    ) -> Result<Option<ServerExecutionOutput>, SessionPortError>;

    /// Non-blocking streaming turn submission. Default implementation bridges
    /// synchronous test mocks into `sink`.
    fn start_turn(
        &self,
        root_path: &Path,
        ctx: &ServerExecutionContext,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let outcome = self.run_turn(root_path, ctx);
        sink.complete_with_output(outcome);
        Ok(ServerExecutionMode::Completed)
    }

    /// Non-blocking streaming approval resolution. Default implementation
    /// bridges synchronous test mocks into `sink`.
    fn start_resolve_approval(
        &self,
        root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        if let Some(out) = self.resolve_approval(root_path, run_id, call_id, allow)? {
            sink.complete_with_output(Ok(out));
        }
        Ok(ServerExecutionMode::Completed)
    }

    /// Non-blocking streaming approval resolution with optional provider
    /// decision (`"acceptForSession"`, `"cancel"`, etc.).
    fn start_resolve_approval_with_decision(
        &self,
        root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
        _decision: Option<&str>,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        self.start_resolve_approval(root_path, run_id, call_id, allow, sink)
    }

    fn stop_run(
        &self,
        root_path: &Path,
        run_id: &str,
        sink: ServerRunSink,
    ) -> Result<(), SessionPortError>;

    /// Delivers a mid-turn steering prompt onto an active run.
    fn steer_turn(
        &self,
        _root_path: &Path,
        _run_id: &str,
        _prompt: &str,
        _sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        Ok(ServerExecutionMode::Completed)
    }

    fn list_sessions(
        &self,
        _root_path: &Path,
        _limit: usize,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        Ok(None)
    }

    /// `None` delegates to Channel 1's in-memory session store. A driver
    /// owning its own records must return a binding or an error.
    fn session_runtime(
        &self,
        _root_path: &Path,
        _folder_id: &str,
        _session_id: &str,
    ) -> Result<Option<String>, SessionPortError> {
        Ok(None)
    }

    fn get_runs(
        &self,
        _root_path: &Path,
        _folder_id: &str,
        _session_id: &str,
    ) -> Result<Option<SessionRunHistory>, SessionPortError> {
        Ok(None)
    }

    fn prepare_session(
        &self,
        _root_path: &Path,
        _folder_id: &str,
        _turn: &SubmitTurn,
    ) -> Result<Option<String>, SessionPortError> {
        Ok(None)
    }

    fn start_resolve_question(
        &self,
        _root_path: &Path,
        _run_id: &str,
        _request_id: &str,
        _answers: Vec<Vec<String>>,
        _sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        Ok(ServerExecutionMode::Completed)
    }

    fn start_resolve_question_with_rejection(
        &self,
        root_path: &Path,
        run_id: &str,
        request_id: &str,
        answers: Vec<Vec<String>>,
        _rejected: bool,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        self.start_resolve_question(root_path, run_id, request_id, answers, sink)
    }

    // --- Channel 1 v2 driver extensions ---

    fn list_sessions_with_options(
        &self,
        root_path: &Path,
        limit: usize,
        _include_archived: bool,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        self.list_sessions(root_path, limit)
    }

    fn fork_session(
        &self,
        _root_path: &Path,
        _folder_id: &str,
        _session_id: &str,
        _message_id: Option<&str>,
    ) -> Result<Option<SessionSummary>, SessionPortError> {
        Ok(None)
    }

    fn rename_session(
        &self,
        _root_path: &Path,
        _session_id: &str,
        _title: &str,
    ) -> Result<String, SessionPortError> {
        Err(SessionPortError::unsupported(
            "This Server cannot rename chats.",
        ))
    }

    fn archive_session(
        &self,
        _root_path: &Path,
        _session_id: &str,
        _archived: bool,
        _archive_native: bool,
    ) -> Result<Option<bool>, SessionPortError> {
        Ok(None)
    }

    fn delete_session(
        &self,
        _root_path: &Path,
        _session_id: &str,
        _delete_native: bool,
    ) -> Result<Option<(bool, bool)>, SessionPortError> {
        Ok(None)
    }

    fn compact_session(
        &self,
        _root_path: &Path,
        _session_id: &str,
    ) -> Result<Option<bool>, SessionPortError> {
        Ok(None)
    }

    fn stage_references(
        &self,
        _root_path: &Path,
        _epoch: &str,
        _files: Vec<StageReferenceInput>,
    ) -> Result<Option<Vec<DraftReference>>, SessionPortError> {
        Ok(None)
    }

    fn revoke_references(
        &self,
        _root_path: &Path,
        _tokens: Vec<String>,
    ) -> Result<Option<usize>, SessionPortError> {
        Ok(None)
    }

    fn resolve_workspace_references(
        &self,
        _root_path: &Path,
        _paths: Vec<String>,
    ) -> Result<Option<Vec<DraftReference>>, SessionPortError> {
        Ok(None)
    }

    fn list_model_connections(
        &self,
        _refresh: bool,
    ) -> Result<Option<ModelConnectionsRead>, SessionPortError> {
        Ok(None)
    }

    fn read_account(
        &self,
        _root_path: Option<&Path>,
        _runtime_id: Option<&str>,
        _refresh: bool,
    ) -> Result<Option<ProviderAccountStatus>, SessionPortError> {
        Ok(None)
    }

    fn list_background_processes(
        &self,
        _root_path: &Path,
        _session_id: Option<&str>,
    ) -> Result<Option<Vec<BackgroundProcessInfo>>, SessionPortError> {
        Ok(None)
    }

    fn read_background_process_output(
        &self,
        _root_path: &Path,
        _process_id: &str,
        _offset: u64,
        _max_bytes: usize,
    ) -> Result<Option<BackgroundProcessOutput>, SessionPortError> {
        Ok(None)
    }

    fn stop_background_process(
        &self,
        _root_path: &Path,
        _process_id: &str,
        _force: bool,
    ) -> Result<Option<BackgroundProcessInfo>, SessionPortError> {
        Ok(None)
    }
}

/// Server-side Channel 1 [`ServerAgentExecutor`] wired at the composition root.
///
/// Enforces that every turn carries a Server-resolved `folder_root` backed by an
/// existing directory before invoking [`ServerRuntimeDriver`].
pub struct RuntimeAgentExecutor {
    driver: Arc<dyn ServerRuntimeDriver>,
    forbid_home: bool,
    run_roots: Mutex<HashMap<String, PathBuf>>,
}

impl RuntimeAgentExecutor {
    pub fn new(driver: Arc<dyn ServerRuntimeDriver>) -> Self {
        Self {
            driver,
            forbid_home: true,
            run_roots: Mutex::default(),
        }
    }

    /// Local-computer Channel 1 executor permitting any canonical existing
    /// local directory on this machine (including `$HOME`).
    pub fn new_local(driver: Arc<dyn ServerRuntimeDriver>) -> Self {
        Self {
            driver,
            forbid_home: false,
            run_roots: Mutex::default(),
        }
    }

    fn validate_root(&self, root: Option<&Path>) -> Result<PathBuf, SessionPortError> {
        let Some(root) = root else {
            return Err(SessionPortError::permission_denied(
                "Folder is not shared or lacks folder.agent capability.",
            ));
        };
        let canonical = crate::platform::paths::canonical_user_path(root).map_err(|_| {
            SessionPortError::permission_denied(
                "Shared folder root is unavailable on this computer.",
            )
        })?;
        if !canonical.is_dir() {
            return Err(SessionPortError::permission_denied(
                "Shared folder root is not a directory.",
            ));
        }
        if self.forbid_home && is_home_directory(&canonical) {
            return Err(SessionPortError::permission_denied(
                "Home directory sessions are not available remotely.",
            ));
        }
        Ok(canonical)
    }

    fn validate_and_record_root(
        &self,
        ctx: &ServerExecutionContext,
    ) -> Result<PathBuf, SessionPortError> {
        let canonical = self.validate_root(ctx.folder_root.as_deref())?;
        self.run_roots
            .lock()
            .unwrap()
            .insert(ctx.run_id.clone(), canonical.clone());
        Ok(canonical)
    }
}

impl ServerAgentExecutor for RuntimeAgentExecutor {
    fn bind_control_root(&self, root: &Path, run: &str) -> Result<(), SessionPortError> {
        let root = self.validate_root(Some(root))?;
        self.driver.authorize_control(&root)?;
        self.run_roots.lock().unwrap().insert(run.to_owned(), root);
        Ok(())
    }

    fn release_guest_root(&self, root: &Path) {
        self.run_roots
            .lock()
            .unwrap()
            .retain(|_, path| path != root);
        self.driver.release_guest_root(root);
    }

    /// The Core walks each turn's workspace and reports new artifacts as
    /// artifact activities, which the run projector publishes.
    fn projects_artifacts(&self) -> bool {
        true
    }

    fn providers(&self) -> Vec<ProviderCapability> {
        self.driver.discover_providers().unwrap_or_default()
    }

    fn agent_catalog(
        &self,
        mode: AgentCatalogMode,
        refresh: bool,
    ) -> Result<AgentCatalog, SessionPortError> {
        self.driver.agent_catalog(mode, refresh)
    }

    fn catalog_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.driver.catalog_changes()
    }

    fn runtime_capabilities(
        &self,
        runtime_id: &str,
        refresh: bool,
    ) -> Result<(Vec<ProviderCapability>, Option<RuntimeReadiness>), SessionPortError> {
        self.driver.discover_runtime(runtime_id, refresh)
    }

    fn execute(
        &self,
        ctx: ServerExecutionContext,
    ) -> Result<ServerExecutionOutput, SessionPortError> {
        let canonical = self.validate_and_record_root(&ctx)?;
        self.driver.run_turn(&canonical, &ctx)
    }

    fn start_turn(
        &self,
        ctx: ServerExecutionContext,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let canonical = self.validate_and_record_root(&ctx)?;
        self.driver.start_turn(&canonical, &ctx, sink)
    }

    fn resolve_approval(
        &self,
        _folder_id: &str,
        run_id: &str,
        call_id: &str,
        allow: bool,
    ) -> Result<Option<ServerExecutionOutput>, SessionPortError> {
        let Some(root) = self.run_roots.lock().unwrap().get(run_id).cloned() else {
            return Err(SessionPortError::not_found(
                "Active Server run not found for approval resolution.",
            ));
        };
        self.driver.resolve_approval(&root, run_id, call_id, allow)
    }

    fn start_resolve_approval(
        &self,
        _folder_id: &str,
        run_id: &str,
        call_id: &str,
        allow: bool,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let Some(root) = self.run_roots.lock().unwrap().get(run_id).cloned() else {
            return Err(SessionPortError::not_found(
                "Active Server run not found for approval resolution.",
            ));
        };
        self.driver
            .start_resolve_approval(&root, run_id, call_id, allow, sink)
    }

    fn start_resolve_approval_with_decision(
        &self,
        _folder_id: &str,
        run_id: &str,
        call_id: &str,
        allow: bool,
        decision: Option<&str>,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let Some(root) = self.run_roots.lock().unwrap().get(run_id).cloned() else {
            return Err(SessionPortError::not_found(
                "Active Server run not found for approval resolution.",
            ));
        };
        self.driver
            .start_resolve_approval_with_decision(&root, run_id, call_id, allow, decision, sink)
    }

    fn stop(
        &self,
        _folder_id: &str,
        run_id: &str,
        sink: ServerRunSink,
    ) -> Result<(), SessionPortError> {
        let Some(root) = self.run_roots.lock().unwrap().get(run_id).cloned() else {
            return Err(SessionPortError::not_found("Run root unavailable."));
        };
        self.driver.stop_run(&root, run_id, sink)
    }

    fn steer_turn(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        run_id: &str,
        prompt: &str,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let root = match self.run_roots.lock().unwrap().get(run_id).cloned() {
            Some(root) => root,
            None => self.validate_root(folder_root)?,
        };
        self.driver.steer_turn(&root, run_id, prompt, sink)
    }

    fn list_sessions(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        limit: usize,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver.list_sessions(&canonical, limit)
    }

    fn session_runtime(
        &self,
        folder_id: &str,
        folder_root: Option<&Path>,
        session_id: &str,
    ) -> Result<Option<String>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver
            .session_runtime(&canonical, folder_id, session_id)
    }

    fn get_runs(
        &self,
        folder_id: &str,
        folder_root: Option<&Path>,
        session_id: &str,
    ) -> Result<Option<SessionRunHistory>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        let runs = self.driver.get_runs(&canonical, folder_id, session_id)?;
        if let Some((_, runs)) = &runs {
            let mut roots = self.run_roots.lock().unwrap();
            for run in runs {
                roots.insert(run.id.clone(), canonical.clone());
            }
        }
        Ok(runs)
    }

    fn prepare_session(
        &self,
        folder_id: &str,
        folder_root: Option<&Path>,
        turn: &SubmitTurn,
    ) -> Result<Option<String>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver.prepare_session(&canonical, folder_id, turn)
    }

    fn start_resolve_question(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        run_id: &str,
        request_id: &str,
        answers: Vec<Vec<String>>,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let root = match self.run_roots.lock().unwrap().get(run_id).cloned() {
            Some(root) => root,
            None => self.validate_root(folder_root)?,
        };
        self.driver
            .start_resolve_question(&root, run_id, request_id, answers, sink)
    }

    fn start_resolve_question_with_rejection(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        run_id: &str,
        request_id: &str,
        answers: Vec<Vec<String>>,
        rejected: bool,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let root = match self.run_roots.lock().unwrap().get(run_id).cloned() {
            Some(root) => root,
            None => self.validate_root(folder_root)?,
        };
        self.driver.start_resolve_question_with_rejection(
            &root, run_id, request_id, answers, rejected, sink,
        )
    }

    fn list_sessions_with_options(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        limit: usize,
        include_archived: bool,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver
            .list_sessions_with_options(&canonical, limit, include_archived)
    }

    fn fork_session(
        &self,
        folder_id: &str,
        folder_root: Option<&Path>,
        session_id: &str,
        message_id: Option<&str>,
    ) -> Result<Option<SessionSummary>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver
            .fork_session(&canonical, folder_id, session_id, message_id)
    }

    fn rename_session(
        &self,
        folder_root: Option<&Path>,
        session_id: &str,
        title: &str,
    ) -> Result<String, SessionPortError> {
        let root = self.validate_root(folder_root)?;
        self.driver.rename_session(&root, session_id, title)
    }

    fn archive_session(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        session_id: &str,
        archived: bool,
        archive_native: bool,
    ) -> Result<Option<bool>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver
            .archive_session(&canonical, session_id, archived, archive_native)
    }

    fn delete_session(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        session_id: &str,
        delete_native: bool,
    ) -> Result<Option<(bool, bool)>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver
            .delete_session(&canonical, session_id, delete_native)
    }

    fn compact_session(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        session_id: &str,
    ) -> Result<Option<bool>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver.compact_session(&canonical, session_id)
    }

    fn stage_references(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        epoch: &str,
        files: Vec<StageReferenceInput>,
    ) -> Result<Option<Vec<DraftReference>>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver.stage_references(&canonical, epoch, files)
    }

    fn revoke_references(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        tokens: Vec<String>,
    ) -> Result<Option<usize>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver.revoke_references(&canonical, tokens)
    }

    fn resolve_workspace_references(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        paths: Vec<String>,
    ) -> Result<Option<Vec<DraftReference>>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver.resolve_workspace_references(&canonical, paths)
    }

    fn list_model_connections(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        refresh: bool,
    ) -> Result<Option<ModelConnectionsRead>, SessionPortError> {
        if let Some(root) = folder_root {
            let _ = self.validate_root(Some(root))?;
        }
        self.driver.list_model_connections(refresh)
    }

    fn read_account(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        runtime_id: Option<&str>,
        refresh: bool,
    ) -> Result<Option<ProviderAccountStatus>, SessionPortError> {
        let canonical = folder_root
            .map(|root| self.validate_root(Some(root)))
            .transpose()?;
        self.driver
            .read_account(canonical.as_deref(), runtime_id, refresh)
    }

    fn list_background_processes(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        session_id: Option<&str>,
    ) -> Result<Option<Vec<BackgroundProcessInfo>>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver
            .list_background_processes(&canonical, session_id)
    }

    fn read_background_process_output(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        process_id: &str,
        offset: u64,
        max_bytes: usize,
    ) -> Result<Option<BackgroundProcessOutput>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver
            .read_background_process_output(&canonical, process_id, offset, max_bytes)
    }

    fn stop_background_process(
        &self,
        _folder_id: &str,
        folder_root: Option<&Path>,
        process_id: &str,
        force: bool,
    ) -> Result<Option<BackgroundProcessInfo>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        self.driver
            .stop_background_process(&canonical, process_id, force)
    }
}

/// Both owner endpoints keep their own event sinks and session provenance.
/// A guest never participates in that pair, even though it uses the same
/// virtual window number on a guest deployment.
enum ChannelPrincipal {
    Local,
    RemoteOwner,
    RemoteGuest,
}

/// Production [`ServerRuntimeDriver`] lazily starting `po-agent`'s real
/// [`AgentEngineHandle`] inside `--puppyone-server` and streaming incremental
/// `SessionFrame::Delta` patches directly into [`ServerRunSink`] with zero
/// `ResumeSession` polling.
pub struct AgentEngineDriver {
    user_data_path: PathBuf,
    app_version: String,
    window_id: u64,
    handle: OnceLock<Result<AgentEngineHandle, String>>,
    model_connections: Option<Arc<ModelConnectionService>>,
    managed_guest_roots: bool,
    authorized_roots: Mutex<HashSet<String>>,
    sessions: Mutex<HashMap<(String, String), BoundSession>>,
    staged_references: Mutex<HashMap<String, (Option<String>, DraftReference)>>,
    catalog_revision: CatalogRevision,
    catalog_cache: inventory::CatalogCache,
    dispatcher: Arc<SessionFrameDispatcher>,
}

impl AgentEngineDriver {
    #[allow(dead_code)]
    pub fn new(user_data_path: PathBuf, app_version: String) -> Self {
        Self {
            user_data_path,
            app_version,
            window_id: HOST_VIRTUAL_WINDOW_ID,
            handle: OnceLock::new(),
            model_connections: None,
            managed_guest_roots: false,
            authorized_roots: Mutex::default(),
            sessions: Mutex::default(),
            staged_references: Mutex::default(),
            catalog_revision: CatalogRevision::default(),
            catalog_cache: inventory::CatalogCache::default(),
            dispatcher: Arc::new(SessionFrameDispatcher::new()),
        }
    }

    /// Creates a driver attached to an existing [`AgentEngineHandle`] without
    /// starting a second Agent runtime. Its window is a remote guest limited
    /// to the shared folders the Server's Channel 1 server resolved.
    pub fn with_handle(handle: AgentEngineHandle) -> Self {
        Self::with_handle_and_models(handle, None)
    }

    /// Creates a driver attached to an existing [`AgentEngineHandle`] and an
    /// optional [`ModelConnectionService`] so Channel 1 v2 clients can read
    /// secret-free model connections & managed compute status.
    pub fn with_handle_and_models(
        handle: AgentEngineHandle,
        model_connections: Option<Arc<ModelConnectionService>>,
    ) -> Self {
        Self::with_window_and_models(handle, model_connections, ChannelPrincipal::RemoteGuest)
    }

    /// A verified personal or cloud owner can use the native Agent in
    /// the exact workspace resolved by Channel 1, without a guest sandbox.
    pub fn with_owner_handle_and_models(
        handle: AgentEngineHandle,
        model_connections: Option<Arc<ModelConnectionService>>,
    ) -> Self {
        Self::with_window_and_models(handle, model_connections, ChannelPrincipal::RemoteOwner)
    }

    /// Local-computer Channel 1 driver running under [`LOCAL_HOST_PRINCIPAL_WINDOW`]
    /// and authorizing canonical local workspace roots directly on `handle`.
    pub fn with_local_handle_and_models(
        handle: AgentEngineHandle,
        model_connections: Option<Arc<ModelConnectionService>>,
    ) -> Self {
        Self::with_window_and_models(handle, model_connections, ChannelPrincipal::Local)
    }

    fn with_window_and_models(
        handle: AgentEngineHandle,
        model_connections: Option<Arc<ModelConnectionService>>,
        principal: ChannelPrincipal,
    ) -> Self {
        Self::with_dispatcher(handle, model_connections, principal, Arc::default())
    }

    fn with_dispatcher(
        handle: AgentEngineHandle,
        model_connections: Option<Arc<ModelConnectionService>>,
        principal: ChannelPrincipal,
        dispatcher: Arc<SessionFrameDispatcher>,
    ) -> Self {
        let (window_id, owner_peer) = match principal {
            ChannelPrincipal::Local => (LOCAL_HOST_PRINCIPAL_WINDOW, Some(HOST_VIRTUAL_WINDOW_ID)),
            ChannelPrincipal::RemoteOwner => {
                (HOST_VIRTUAL_WINDOW_ID, Some(LOCAL_HOST_PRINCIPAL_WINDOW))
            }
            ChannelPrincipal::RemoteGuest => (HOST_VIRTUAL_WINDOW_ID, None),
        };
        Self::attach_virtual_window(&handle, window_id, owner_peer, &dispatcher);
        let cell = OnceLock::new();
        let _ = cell.set(Ok(handle));
        Self {
            user_data_path: PathBuf::new(),
            app_version: String::new(),
            window_id,
            handle: cell,
            model_connections,
            managed_guest_roots: matches!(principal, ChannelPrincipal::RemoteGuest),
            authorized_roots: Mutex::default(),
            sessions: Mutex::default(),
            staged_references: Mutex::default(),
            catalog_revision: CatalogRevision::default(),
            catalog_cache: inventory::CatalogCache::default(),
            dispatcher,
        }
    }

    fn attach_virtual_window(
        handle: &AgentEngineHandle,
        window_id: u64,
        owner_peer: Option<u64>,
        dispatcher: &Arc<SessionFrameDispatcher>,
    ) {
        let (tx, rx) = mpsc::channel::<SessionFrame>();
        let dispatcher = dispatcher.clone();
        let control = HandleFeedControl {
            handle: handle.clone(),
            window_id,
        };
        let _ = std::thread::Builder::new()
            .name("puppyone-host-stream-dispatcher".into())
            .spawn(move || {
                while let Ok(frame) = rx.recv() {
                    dispatcher.handle_frame(frame, &control);
                }
            });
        handle.open_channel_window(
            window_id,
            owner_peer,
            Box::new(move |event: AgentEvent| {
                let AgentEvent::SessionFrame(frame) = event;
                let _ = tx.send(frame);
            }),
        );
    }

    fn handle(&self) -> Result<AgentEngineHandle, SessionPortError> {
        let result = self.handle.get_or_init(|| {
            let options = AgentEngineOptions {
                user_data_path: self.user_data_path.clone(),
                app_version: self.app_version.clone(),
                executable_path: std::env::current_exe()
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned()),
                ..AgentEngineOptions::default()
            };
            let handle = start_production_engine(options).map_err(|e| e.to_string())?;
            Self::attach_virtual_window(&handle, self.window_id, None, &self.dispatcher);
            Ok(handle)
        });
        match result {
            Ok(handle) => Ok(handle.clone()),
            Err(err) => Err(SessionPortError::unavailable(format!(
                "Unable to start the Agent runtime: {err}"
            ))),
        }
    }

    fn request(&self, req: AgentRequest) -> Result<AgentResponse, SessionPortError> {
        let handle = self.handle()?;
        let reply = runtime().block_on(handle.request(self.window_id, req));
        reply.map_err(engine_failure)
    }

    fn request_transport(
        &self,
        operation: AgentOperation,
        payload: Value,
    ) -> Result<Value, SessionPortError> {
        let handle = self.handle()?;
        let reply =
            runtime().block_on(handle.request_transport(self.window_id, operation, payload));
        match read_agent_operation_failure(&reply) {
            Ok(Some(failure_val)) => {
                let failure: OperationFailure =
                    serde_json::from_value(failure_val).unwrap_or_else(|_| OperationFailure {
                        code: "OPERATION_FAILED".into(),
                        message: "Server Agent operation failed.".into(),
                        ..Default::default()
                    });
                return Err(engine_failure(failure));
            }
            Err(err) => {
                return Err(SessionPortError::unavailable(format!(
                    "Server Agent operation returned malformed failure: {}",
                    err.0
                )));
            }
            Ok(None) => {}
        }
        Ok(reply)
    }

    /// Opens `root_path` for this driver's window on first use. Remote roots
    /// come from the Server's Channel 1 server, which hands over only the
    /// folder it resolved from an active `folder.agent` grant; a guest window
    /// may use exactly the roots it has been given, sandboxed to them.
    fn ensure_root_authorized(&self, root_path: &Path) -> Result<String, SessionPortError> {
        let root_str = root_path.to_string_lossy().into_owned();
        let handle = self.handle()?;
        let mut set = self.authorized_roots.lock().unwrap();
        if set.insert(root_str.clone()) {
            self.sync_roots(&handle, &set);
        }
        Ok(root_str)
    }

    fn sync_roots(&self, handle: &AgentEngineHandle, roots: &HashSet<String>) {
        if self.managed_guest_roots {
            handle.configure_remote_guest(self.window_id, roots.iter().cloned());
        } else {
            handle.authorize_roots(self.window_id, roots.iter().cloned());
        }
    }

    fn snapshot_runtime(snapshot: &SessionSnapshot) -> Result<&str, SessionPortError> {
        snapshot
            .session
            .runtime_id
            .as_deref()
            .filter(|id| !id.trim().is_empty())
            .or_else(|| {
                (!snapshot.session.provider.trim().is_empty())
                    .then_some(snapshot.session.provider.as_str())
            })
            .ok_or_else(|| SessionPortError::conflict("The chat has no Agent binding."))
    }

    fn bind_snapshot(
        &self,
        folder_id: &str,
        server_session_id: &str,
        root_str: &str,
        snapshot: Box<SessionSnapshot>,
    ) -> Result<BoundSession, SessionPortError> {
        let runtime_id = Self::snapshot_runtime(&snapshot)?.to_owned();
        if snapshot.session.id != server_session_id {
            return Err(SessionPortError::conflict(
                "The Server opened a different chat.",
            ));
        }
        let agent_session_id = snapshot.session.id.clone();
        let instance_id = snapshot.session.instance_id.clone();
        let attach_resp = self.request(AgentRequest::AttachSession(SessionTarget {
            root_path: root_str.to_owned(),
            session_id: agent_session_id.clone(),
            instance_id: instance_id.clone(),
        }))?;
        let AgentResponse::FeedReceipt(receipt) = attach_resp else {
            return Err(SessionPortError::unavailable(
                "Server Agent runtime returned unexpected attach-session response.",
            ));
        };
        let baseline = receipt.snapshot.unwrap_or(snapshot);
        if baseline.session.id != agent_session_id
            || baseline.session.instance_id != instance_id
            || Self::snapshot_runtime(&baseline)? != runtime_id
        {
            return Err(SessionPortError::conflict(
                "The attached chat changed identity.",
            ));
        }
        let subscription_id = receipt.subscription_id;
        let baseline_instance = baseline.session.instance_id.clone().or(instance_id);
        let baseline_stream_id = baseline.cursor.stream_id.clone();
        let baseline_revision = baseline.cursor.revision;
        self.dispatcher.register_subscription(
            root_str.to_owned(),
            agent_session_id.clone(),
            baseline_instance.clone(),
            subscription_id.clone(),
            &baseline,
        )?;
        // Send the mandatory initial `AcknowledgeFeed` at the attached
        // snapshot's revision so `AgentSessionFeed` flips `subscription.ready`
        // to `true` and delivers live `SessionFrame::Delta` frames immediately.
        if let Err(error) = self.request(AgentRequest::AcknowledgeFeed(FeedAck {
            root_path: root_str.to_owned(),
            session_id: agent_session_id.clone(),
            instance_id: baseline_instance.clone(),
            subscription_id: subscription_id.clone(),
            stream_id: baseline_stream_id,
            revision: baseline_revision,
        })) {
            self.dispatcher.forget_subscription(&subscription_id);
            return Err(error);
        }
        let bound = BoundSession {
            runtime_id,
            instance_id: baseline_instance,
            root_path: root_str.to_owned(),
            agent_session_id: agent_session_id.clone(),
            subscription_id,
        };
        let old = self
            .sessions
            .lock()
            .unwrap()
            .insert((folder_id.to_owned(), agent_session_id), bound.clone());
        if let Some(old) = old {
            self.dispatcher.forget_subscription(&old.subscription_id);
        }
        Ok(bound)
    }

    /// The runtime of `session_id` as this computer lists it (recorded
    /// conversations and the archived catalog); opening needs it.
    fn saved_runtime(
        &self,
        root_str: &str,
        folder_id: &str,
        session_id: &str,
    ) -> Result<String, SessionPortError> {
        let key = (folder_id.to_owned(), session_id.to_owned());
        if let Some(bound) = self.sessions.lock().unwrap().get(&key) {
            if bound.root_path != root_str {
                return Err(SessionPortError::conflict(
                    "The chat belongs to another folder.",
                ));
            }
            return Ok(bound.runtime_id.clone());
        }
        let AgentResponse::Sessions(page) =
            self.request(AgentRequest::ListSessions(ListSessions {
                root_path: root_str.to_owned(),
                include_archived: Some(true),
                ..ListSessions::default()
            }))?
        else {
            return Err(SessionPortError::unavailable(
                "The Server could not read chat history.",
            ));
        };
        page.sessions
            .into_iter()
            .find(|item| item.id == session_id)
            .and_then(|item| {
                item.runtime_id
                    .filter(|id| !id.trim().is_empty())
                    .or_else(|| (!item.provider.trim().is_empty()).then_some(item.provider))
            })
            .ok_or_else(|| {
                SessionPortError::not_found("This saved chat is not available in this folder.")
            })
    }

    fn ensure_session(
        &self,
        folder_id: &str,
        server_session_id: &str,
        root_str: &str,
        ctx: &ServerExecutionContext,
    ) -> Result<BoundSession, SessionPortError> {
        let key = (folder_id.to_owned(), server_session_id.to_owned());
        let existing = self.sessions.lock().unwrap().get(&key).cloned();
        if let Some(bound) = &existing {
            if bound.root_path != root_str
                || ctx
                    .turn
                    .provider_id
                    .as_ref()
                    .is_some_and(|id| id != &bound.runtime_id)
            {
                return Err(SessionPortError::conflict(
                    "This chat is bound to another Agent or folder.",
                ));
            }
            if self.dispatcher.can_take_turns(&bound.subscription_id) {
                return Ok(bound.clone());
            }
        }
        // Only prepare_session creates. A missing attachment (e.g. after a
        // restart) must never turn a continuation into a new conversation.
        let resumed = self.request(AgentRequest::ResumeSession(ResumeSession {
            root_path: root_str.to_owned(),
            session_id: Some(server_session_id.to_owned()),
            runtime_id: ctx.turn.provider_id.clone(),
            ..ResumeSession::default()
        }))?;
        let AgentResponse::Snapshot(resumed) = resumed else {
            return Err(SessionPortError::not_found(
                "This conversation could not be continued on this computer.",
            ));
        };
        let runtime = Self::snapshot_runtime(&resumed)?;
        if resumed.session.id != server_session_id
            || ctx
                .turn
                .provider_id
                .as_deref()
                .is_some_and(|id| id != runtime)
        {
            return Err(SessionPortError::conflict(
                "The resumed chat changed identity.",
            ));
        }
        self.bind_snapshot(folder_id, server_session_id, root_str, resumed)
    }

    fn collect_turn_references(
        &self,
        root_path: &Path,
        root_str: &str,
        ctx: &ServerExecutionContext,
    ) -> Result<(Option<String>, Option<Vec<DraftReference>>), SessionPortError> {
        let mut epoch: Option<String> = None;
        let mut refs: Vec<DraftReference> = Vec::new();
        let (img_epoch, img_refs) = self.stage_inline_images(root_str, ctx)?;
        if let Some(e) = img_epoch {
            epoch = Some(e);
        }
        if let Some(items) = img_refs {
            refs.extend(items);
        }
        let mut workspace_paths = Vec::new();
        for part in &ctx.turn.parts {
            match part {
                InputPart::StagedReference { id } => {
                    if let Some((ref_epoch, draft)) =
                        self.staged_references.lock().unwrap().get(id).cloned()
                    {
                        if epoch.is_none() {
                            epoch = ref_epoch;
                        }
                        refs.push(draft);
                    }
                }
                InputPart::WorkspaceMention { relative_path, .. } => {
                    if !relative_path.trim().is_empty() {
                        workspace_paths.push(relative_path.clone());
                    }
                }
                InputPart::Text { .. } | InputPart::Computer(_) | InputPart::Attachment(_) => {}
            }
        }
        if !workspace_paths.is_empty()
            && let Some(resolved) = self.resolve_workspace_references(root_path, workspace_paths)?
        {
            refs.extend(resolved);
        }
        if refs.is_empty() {
            Ok((epoch, None))
        } else {
            Ok((epoch, Some(refs)))
        }
    }

    fn stage_inline_images(
        &self,
        root_str: &str,
        ctx: &ServerExecutionContext,
    ) -> Result<(Option<String>, Option<Vec<DraftReference>>), SessionPortError> {
        let images = ctx.turn.image_attachments();
        if images.is_empty() {
            return Ok((None, None));
        }
        let mut files = Vec::with_capacity(images.len());
        for img in images {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(img.data_base64.trim())
                .map_err(|_| {
                    SessionPortError::invalid_input("Invalid base64 image attachment payload.")
                })?;
            files.push(StageFile {
                name: img.name.clone(),
                mime: img.mime_type.clone(),
                size: bytes.len() as f64,
                path: None,
                bytes: Some(Arc::new(bytes)),
            });
        }
        let epoch = format!("host-{}", ctx.run_id);
        let resp = self.request(AgentRequest::StageReferences(StageReferences {
            root_path: root_str.to_owned(),
            epoch: epoch.clone(),
            files,
        }))?;
        match resp {
            AgentResponse::References(refs) => Ok((Some(epoch), Some(refs))),
            _ => Ok((None, None)),
        }
    }
}

impl ServerRuntimeDriver for AgentEngineDriver {
    fn authorize_control(&self, root: &Path) -> Result<(), SessionPortError> {
        self.ensure_root_authorized(root).map(|_| ())
    }

    fn release_guest_root(&self, root: &Path) {
        // Revocation applies to a remote owner as well as to a sandboxed guest.
        if let Some(Ok(handle)) = self.handle.get() {
            let mut set = self.authorized_roots.lock().unwrap();
            if set.remove(root.to_string_lossy().as_ref()) {
                self.sync_roots(handle, &set);
            }
        }
    }

    fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError> {
        Ok(self.inventory(AgentCatalogMode::Detailed, false)?.providers)
    }

    fn agent_catalog(
        &self,
        mode: AgentCatalogMode,
        refresh: bool,
    ) -> Result<AgentCatalog, SessionPortError> {
        self.inventory(mode, refresh)
    }

    fn catalog_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        Some(self.catalog_revision.subscribe())
    }

    fn discover_runtime(
        &self,
        runtime_id: &str,
        refresh: bool,
    ) -> Result<(Vec<ProviderCapability>, Option<RuntimeReadiness>), SessionPortError> {
        self.runtime_inventory(runtime_id, refresh)
    }

    fn run_turn(
        &self,
        _root_path: &Path,
        _ctx: &ServerExecutionContext,
    ) -> Result<ServerExecutionOutput, SessionPortError> {
        Err(SessionPortError::unsupported(
            "AgentEngineDriver uses non-blocking start_turn streaming.",
        ))
    }

    fn start_turn(
        &self,
        root_path: &Path,
        ctx: &ServerExecutionContext,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let bound = self.ensure_session(&ctx.folder_id, &ctx.session_id, &root_str, ctx)?;
        let (reference_epoch, references) =
            self.collect_turn_references(root_path, &root_str, ctx)?;
        let prompt = ctx.turn.prompt_text();
        let prompt = if prompt.trim().is_empty() && references.is_some() {
            "Inspect the attached image(s).".into()
        } else {
            prompt
        };

        // Channel 1 accepts opaque request IDs. Core expects a restricted
        // command ID and would silently generate a different one for e.g. a
        // Unicode request ID. Bind the registered command to the unique run.
        let command_id = ctx.run_id.clone();
        // Attach streaming sink BEFORE sending StartTurn so immediate deltas
        // cannot outrace registration.
        self.dispatcher.begin_run(
            &bound.subscription_id,
            ctx.run_id.clone(),
            command_id.clone(),
            sink,
        )?;

        let resp = match self.request(AgentRequest::StartTurn(StartTurn {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            command_id: Some(command_id),
            preconditions: CommandPreconditions {
                instance_id: bound.instance_id.clone(),
                ..Default::default()
            },
            prompt,
            computer: ctx.turn.provider_computers(),
            model: ctx.turn.model_id.clone(),
            effort: ctx.turn.effort.clone(),
            mode: ctx.turn.mode_id.clone(),
            reference_epoch,
            references,
            ..StartTurn::default()
        })) {
            Ok(resp) => resp,
            Err(err) if err.code == SessionPortErrorCode::OutcomeUnknown => {
                self.dispatcher.accept_start(
                    &bound.subscription_id,
                    &ctx.run_id,
                    &Receipt::default(),
                );
                return Ok(ServerExecutionMode::Streaming);
            }
            Err(err) => {
                self.dispatcher
                    .clear_run(&bound.subscription_id, &ctx.run_id);
                return Err(err);
            }
        };

        let receipt = match resp {
            AgentResponse::Receipt(receipt) => receipt,
            // No trustworthy receipt: the command may have reached the CLI.
            _ => Receipt::default(),
        };
        self.dispatcher
            .accept_start(&bound.subscription_id, &ctx.run_id, &receipt);
        Ok(ServerExecutionMode::Streaming)
    }

    fn resolve_approval(
        &self,
        _root_path: &Path,
        _run_id: &str,
        _call_id: &str,
        _allow: bool,
    ) -> Result<Option<ServerExecutionOutput>, SessionPortError> {
        Err(SessionPortError::unsupported(
            "AgentEngineDriver uses non-blocking start_resolve_approval streaming.",
        ))
    }

    fn start_resolve_approval(
        &self,
        root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        self.start_resolve_approval_with_decision(root_path, run_id, call_id, allow, None, sink)
    }

    fn start_resolve_approval_with_decision(
        &self,
        root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
        decision: Option<&str>,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let (bound, preconditions) = self.dispatcher.control_target(root_path, run_id)?;
        self.dispatcher
            .resume_after_approval(&bound.subscription_id, run_id, &bound.turn_id, sink);
        let decision = decision
            .and_then(ApprovalDecision::parse)
            .unwrap_or(if allow {
                ApprovalDecision::Accept
            } else {
                ApprovalDecision::Decline
            });
        self.request(AgentRequest::ResolveApproval(ResolveApproval {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            turn_id: bound.turn_id.clone(),
            request_id: call_id.to_owned(),
            command_id: None,
            preconditions,
            decision,
        }))?;
        Ok(ServerExecutionMode::Streaming)
    }

    fn stop_run(
        &self,
        root_path: &Path,
        run_id: &str,
        sink: ServerRunSink,
    ) -> Result<(), SessionPortError> {
        if let Some(queued) = self.dispatcher.queued_target(root_path, run_id) {
            let reply = self.request(AgentRequest::InterruptTurn(queued))?;
            return match reply {
                AgentResponse::Receipt(r)
                    if r.rest.text("queuedCommandId") == Some(run_id)
                        && r.rest.is_true("interruptRequested") =>
                {
                    Ok(())
                }
                _ => Err(SessionPortError::outcome_unknown(
                    "Cancellation not confirmed.",
                )),
            };
        }
        let (bound, preconditions) = self.dispatcher.control_target(root_path, run_id)?;
        self.dispatcher
            .resume_after_approval(&bound.subscription_id, run_id, &bound.turn_id, sink);
        let command_id = format!("stop-{run_id}");
        let response = self.request(AgentRequest::InterruptTurn(InterruptTurn {
            queued_command_id: None,
            root_path: bound.root_path,
            session_id: bound.agent_session_id,
            turn_id: bound.turn_id.clone(),
            command_id: Some(command_id.clone()),
            preconditions,
        }))?;
        let AgentResponse::Receipt(receipt) = response else {
            return Err(SessionPortError::outcome_unknown(
                "Missing interrupt receipt.",
            ));
        };
        if receipt.accepted == Some(false)
            || receipt.rest.text("deliveryStatus") == Some("rejected")
        {
            return Err(SessionPortError::conflict(
                "The Agent rejected the interrupt.",
            ));
        }
        if receipt.turn_id.as_deref() != Some(&bound.turn_id)
            || receipt.command_id.as_deref() != Some(&command_id)
            || !receipt.rest.is_true("interruptRequested")
            || receipt.rest.is_true("outcomeUnknown")
        {
            return Err(SessionPortError::outcome_unknown(
                "Interrupt not confirmed.",
            ));
        }
        Ok(())
    }

    fn steer_turn(
        &self,
        root_path: &Path,
        run_id: &str,
        prompt: &str,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let (bound, preconditions) = self.dispatcher.control_target(root_path, run_id)?;
        self.dispatcher
            .resume_after_approval(&bound.subscription_id, run_id, &bound.turn_id, sink);
        self.request(AgentRequest::SteerTurn(SteerTurn {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            turn_id: bound.turn_id.clone(),
            command_id: None,
            preconditions,
            message: prompt.to_owned(),
            reference_epoch: None,
            prompt_mentions: None,
            references: None,
        }))?;
        Ok(ServerExecutionMode::Streaming)
    }

    fn list_sessions(
        &self,
        root_path: &Path,
        limit: usize,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        self.list_sessions_with_options(root_path, limit, false)
    }

    fn list_sessions_with_options(
        &self,
        root_path: &Path,
        limit: usize,
        include_archived: bool,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let mut items = Vec::new();
        let mut cursor = None;
        let mut seen = std::collections::HashSet::new();
        loop {
            let resp = self.request(AgentRequest::ListSessions(ListSessions {
                root_path: root_str.clone(),
                include_archived: Some(include_archived),
                catalog_cursor: cursor,
                limit: (limit > 0).then_some(limit as i64),
                ..ListSessions::default()
            }))?;
            let AgentResponse::Sessions(page) = resp else {
                return Err(SessionPortError::unavailable(
                    "Unexpected Server history reply.",
                ));
            };
            items.extend(page.sessions);
            let Some(next) = page.catalog_next_cursor.filter(|s| !s.is_empty()) else {
                break;
            };
            if !seen.insert(next.clone()) {
                return Err(SessionPortError::unavailable(
                    "Server history cursor repeated.",
                ));
            }
            cursor = Some(next);
        }
        let summaries = items
            .into_iter()
            .map(|item| SessionSummary {
                id: item.id,
                history_only: item.history_only,
                title: (!item.title.trim().is_empty()).then_some(item.title),
                provider_id: item
                    .runtime_id
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| (!item.provider.trim().is_empty()).then_some(item.provider)),
                updated_at: item.updated_at,
                archived: item
                    .archived_at
                    .as_deref()
                    .is_some_and(|ts| !ts.trim().is_empty()),
                ..SessionSummary::default()
            })
            .collect();
        Ok(Some(summaries))
    }

    fn prepare_session(
        &self,
        root_path: &Path,
        folder_id: &str,
        turn: &SubmitTurn,
    ) -> Result<Option<String>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        if self.managed_guest_roots
            && turn
                .mode_id
                .as_deref()
                .is_some_and(crate::agent::contract::session_port::permission::is_permission)
        {
            return Err(SessionPortError::invalid_input(
                "Permission changes are unavailable in shared folders.",
            ));
        }
        if turn
            .provider_id
            .as_deref()
            .is_none_or(|id| id.trim().is_empty())
        {
            return Err(SessionPortError::invalid_input(
                "Choose an Agent before starting a chat.",
            ));
        }
        let resp = self.request(AgentRequest::CreateSession(CreateSession {
            root_path: root_str.clone(),
            runtime_id: turn.provider_id.clone(),
            model: turn.model_id.clone(),
            effort: turn.effort.clone(),
            mode: turn.mode_id.clone(),
            ..CreateSession::default()
        }))?;
        let AgentResponse::Snapshot(created_snapshot) = resp else {
            return Err(SessionPortError::unavailable(
                "Server Agent runtime returned unexpected create-session response.",
            ));
        };
        if Some(Self::snapshot_runtime(&created_snapshot)?) != turn.provider_id.as_deref() {
            return Err(SessionPortError::conflict(
                "The Server started another Agent.",
            ));
        }
        let real_id = created_snapshot.session.id.clone();
        self.bind_snapshot(folder_id, &real_id, &root_str, created_snapshot)?;
        Ok(Some(real_id))
    }

    fn session_runtime(
        &self,
        root_path: &Path,
        folder_id: &str,
        session_id: &str,
    ) -> Result<Option<String>, SessionPortError> {
        let root = self.ensure_root_authorized(root_path)?;
        self.saved_runtime(&root, folder_id, session_id).map(Some)
    }

    fn get_runs(
        &self,
        root_path: &Path,
        folder_id: &str,
        session_id: &str,
    ) -> Result<Option<SessionRunHistory>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let runtime_id = self.saved_runtime(&root_str, folder_id, session_id)?;
        let opened = self.request(AgentRequest::OpenSession(OpenSession {
            root_path: root_str.clone(),
            session_id: session_id.to_owned(),
            runtime_id: runtime_id.clone(),
            item_id: None,
        }))?;
        let snapshot = match opened {
            AgentResponse::Opened(SessionOpenResult::Opened(snapshot)) => snapshot,
            AgentResponse::Opened(SessionOpenResult::Failed(failure)) => {
                return Err(SessionPortError::unavailable(failure.message));
            }
            _ => {
                return Err(SessionPortError::unavailable(
                    "Unexpected open-session response.",
                ));
            }
        };
        if snapshot.session.id != session_id || Self::snapshot_runtime(&snapshot)? != runtime_id {
            return Err(SessionPortError::conflict(
                "The Server opened another chat or Agent.",
            ));
        }
        let projection = AgentProjection::project(&snapshot.display, None).map_err(|err| {
            SessionPortError::unavailable(format!(
                "Server Agent session snapshot failed projection: {err}"
            ))
        })?;
        let header = SessionSummary {
            id: session_id.to_owned(),
            provider_id: Some(runtime_id.clone()),
            title: (!snapshot.session.title.trim().is_empty())
                .then(|| snapshot.session.title.clone()),
            updated_at: snapshot.session.updated_at.clone(),
            ..Default::default()
        };
        let real_session_id = snapshot.session.id.clone();
        let control = snapshot.control.clone();
        let mut runs = project_projection_to_durable_runs(
            &real_session_id,
            Some(&runtime_id),
            &snapshot.session.updated_at,
            snapshot.last_sequence,
            &projection,
        );
        // Ensure the session is attached and any active run (including turns
        // started locally on Machine A) is bound so remote Approve / Answer / Stop
        // work immediately.
        let key = (folder_id.to_owned(), real_session_id.clone());
        // Release the lock before binding: `bind_snapshot` takes it again.
        let existing = self.sessions.lock().unwrap().get(&key).cloned();
        let bound = match existing {
            Some(existing) if existing.instance_id == snapshot.session.instance_id => existing,
            _ => self.bind_snapshot(folder_id, &real_session_id, &root_str, snapshot)?,
        };
        self.dispatcher
            .restore_bindings(folder_id, &bound, &control, &mut runs);
        Ok(Some((Some(header), runs)))
    }

    fn start_resolve_question(
        &self,
        root_path: &Path,
        run_id: &str,
        request_id: &str,
        answers: Vec<Vec<String>>,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        self.start_resolve_question_with_rejection(
            root_path, run_id, request_id, answers, false, sink,
        )
    }

    fn start_resolve_question_with_rejection(
        &self,
        root_path: &Path,
        run_id: &str,
        request_id: &str,
        answers: Vec<Vec<String>>,
        rejected: bool,
        sink: ServerRunSink,
    ) -> Result<ServerExecutionMode, SessionPortError> {
        let (bound, preconditions) = self.dispatcher.control_target(root_path, run_id)?;
        self.dispatcher
            .resume_after_approval(&bound.subscription_id, run_id, &bound.turn_id, sink);
        self.request(AgentRequest::ResolveQuestion(ResolveQuestion {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            turn_id: bound.turn_id.clone(),
            request_id: request_id.to_owned(),
            command_id: None,
            preconditions,
            answers: (!rejected).then_some(answers),
            rejected: Some(rejected),
        }))?;
        Ok(ServerExecutionMode::Streaming)
    }

    fn fork_session(
        &self,
        root_path: &Path,
        folder_id: &str,
        session_id: &str,
        message_id: Option<&str>,
    ) -> Result<Option<SessionSummary>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let mut payload = serde_json::json!({
            "rootPath": root_str,
            "sessionId": session_id,
        });
        if let Some(mid) = message_id.filter(|s| !s.trim().is_empty()) {
            payload["messageId"] = Value::String(mid.to_owned());
        }
        let reply = self.request_transport(AgentOperation::ForkSession, payload)?;
        let snapshot = match AgentResponse::from_transport(AgentOperation::ForkSession, &reply) {
            Ok(AgentResponse::Snapshot(snapshot)) => snapshot,
            Ok(_) => {
                return Err(SessionPortError::unavailable(
                    "Server Agent runtime returned unexpected fork-session response.",
                ));
            }
            Err(err) => {
                return Err(SessionPortError::unavailable(format!(
                    "Server Agent runtime returned unexpected fork-session snapshot: {err}"
                )));
            }
        };
        let summary = SessionSummary {
            id: snapshot.session.id.clone(),
            title: (!snapshot.session.title.trim().is_empty())
                .then(|| snapshot.session.title.clone()),
            provider_id: snapshot
                .session
                .runtime_id
                .clone()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    (!snapshot.session.provider.trim().is_empty())
                        .then(|| snapshot.session.provider.clone())
                }),
            updated_at: snapshot.session.updated_at.clone(),
            archived: false,
            ..SessionSummary::default()
        };
        let _ = self.bind_snapshot(folder_id, &summary.id, &root_str, snapshot);
        Ok(Some(summary))
    }

    fn rename_session(
        &self,
        root_path: &Path,
        session_id: &str,
        title: &str,
    ) -> Result<String, SessionPortError> {
        let root = self.ensure_root_authorized(root_path)?;
        let reply = self.request_transport(
            AgentOperation::RenameSession,
            serde_json::json!({"rootPath":root, "sessionId":session_id, "title":title}),
        )?;
        reply["title"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| SessionPortError::unavailable("Missing chat title."))
    }

    fn archive_session(
        &self,
        root_path: &Path,
        session_id: &str,
        archived: bool,
        archive_native: bool,
    ) -> Result<Option<bool>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let reply = self.request_transport(
            AgentOperation::ArchiveSession,
            serde_json::json!({
                "rootPath": root_str,
                "sessionId": session_id,
                "archived": archived,
                "archiveNative": archive_native,
            }),
        )?;
        let result = reply
            .get("archived")
            .and_then(Value::as_bool)
            .unwrap_or(archived);
        if result {
            self.sessions.lock().unwrap().retain(|(_, sid), bound| {
                sid != session_id && bound.agent_session_id != session_id
            });
        }
        Ok(Some(result))
    }

    fn delete_session(
        &self,
        root_path: &Path,
        session_id: &str,
        delete_native: bool,
    ) -> Result<Option<(bool, bool)>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let reply = self.request_transport(
            AgentOperation::DeleteSession,
            serde_json::json!({
                "rootPath": root_str,
                "sessionId": session_id,
                "deleteNative": delete_native,
            }),
        )?;
        self.sessions
            .lock()
            .unwrap()
            .retain(|(_, sid), bound| sid != session_id && bound.agent_session_id != session_id);
        self.dispatcher
            .bindings
            .lock()
            .unwrap()
            .retain(|_, bound| bound.agent_session_id != session_id);
        let deleted = reply
            .get("deleted")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let native_deleted = reply
            .get("nativeDeleted")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(Some((deleted, native_deleted)))
    }

    fn compact_session(
        &self,
        root_path: &Path,
        session_id: &str,
    ) -> Result<Option<bool>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let reply = self.request_transport(
            AgentOperation::CompactSession,
            serde_json::json!({
                "rootPath": root_str,
                "sessionId": session_id,
            }),
        )?;
        let compacted = reply
            .get("compacted")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        Ok(Some(compacted))
    }

    fn stage_references(
        &self,
        root_path: &Path,
        epoch: &str,
        files: Vec<StageReferenceInput>,
    ) -> Result<Option<Vec<DraftReference>>, SessionPortError> {
        const MAX_STAGE_BYTES: usize = 25 * 1024 * 1024;
        let root_str = self.ensure_root_authorized(root_path)?;
        let mut total_bytes = 0usize;
        let mut stage_files = Vec::with_capacity(files.len());
        for item in files {
            let stage_file = if let Some(b64) = item.data_base64.as_deref() {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(b64.trim())
                    .map_err(|err| {
                        SessionPortError::invalid_input(format!(
                            "Invalid base64 staged reference payload: {err}"
                        ))
                    })?;
                total_bytes = total_bytes.saturating_add(bytes.len());
                if total_bytes > MAX_STAGE_BYTES {
                    return Err(SessionPortError::payload_too_large(
                        "Staged references exceed maximum byte limit.",
                    ));
                }
                StageFile {
                    name: item.name,
                    mime: item.mime_type,
                    size: bytes.len() as f64,
                    path: None,
                    bytes: Some(Arc::new(bytes)),
                }
            } else if let Some(raw_path) = item.path.as_deref() {
                let rel = relative_path(raw_path, false).map_err(|_| {
                    SessionPortError::invalid_input(format!(
                        "Staged path '{raw_path}' escapes the granted workspace root."
                    ))
                })?;
                let canonical = crate::platform::paths::canonical_user_path(&root_path.join(&rel))
                    .map_err(|_| {
                        SessionPortError::not_found(format!("Staged file '{rel}' does not exist."))
                    })?;
                if !canonical.starts_with(root_path) {
                    return Err(SessionPortError::invalid_input(format!(
                        "Staged path '{raw_path}' escapes the granted workspace root."
                    )));
                }
                let meta = std::fs::metadata(&canonical).map_err(|err| {
                    SessionPortError::unavailable(format!("Cannot inspect staged file: {err}"))
                })?;
                total_bytes = total_bytes.saturating_add(meta.len() as usize);
                if total_bytes > MAX_STAGE_BYTES {
                    return Err(SessionPortError::payload_too_large(
                        "Staged references exceed maximum byte limit.",
                    ));
                }
                StageFile {
                    name: if item.name.trim().is_empty() {
                        canonical
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("attachment")
                            .to_owned()
                    } else {
                        item.name
                    },
                    mime: item.mime_type,
                    size: meta.len() as f64,
                    path: Some(canonical.to_string_lossy().into_owned()),
                    bytes: None,
                }
            } else {
                return Err(SessionPortError::invalid_input(
                    "StageReferenceInput must include either dataBase64 or path.",
                ));
            };
            stage_files.push(stage_file);
        }
        let resp = match self.request(AgentRequest::StageReferences(StageReferences {
            root_path: root_str,
            epoch: epoch.to_owned(),
            files: stage_files,
        })) {
            Ok(resp) => resp,
            Err(err) if err.message.contains("attachment staging is unavailable") => {
                return Ok(None);
            }
            Err(err) => return Err(err),
        };
        match resp {
            AgentResponse::References(refs) => {
                let mut cache = self.staged_references.lock().unwrap();
                for item in &refs {
                    cache.insert(item.id.clone(), (Some(epoch.to_owned()), item.clone()));
                }
                Ok(Some(refs))
            }
            _ => Err(SessionPortError::unavailable(
                "Server Agent runtime returned unexpected stage-references response.",
            )),
        }
    }

    fn revoke_references(
        &self,
        root_path: &Path,
        tokens: Vec<String>,
    ) -> Result<Option<usize>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let count = tokens.len();
        {
            let mut cache = self.staged_references.lock().unwrap();
            cache.retain(|id, (_, r)| {
                !tokens
                    .iter()
                    .any(|t| t == id || r.token.as_deref() == Some(t.as_str()))
            });
        }
        match self.request(AgentRequest::RevokeReferences(RevokeReferences {
            root_path: root_str,
            tokens,
        })) {
            Ok(_) => Ok(Some(count)),
            Err(err) if err.message.contains("attachment staging is unavailable") => Ok(None),
            Err(err) => Err(err),
        }
    }

    fn resolve_workspace_references(
        &self,
        root_path: &Path,
        paths: Vec<String>,
    ) -> Result<Option<Vec<DraftReference>>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let mut normalized = Vec::with_capacity(paths.len());
        for raw in &paths {
            let candidate = Path::new(raw);
            let rel_input = if candidate.is_absolute() {
                let canonical = crate::platform::paths::canonical_user_path(candidate)
                    .unwrap_or_else(|_| candidate.to_path_buf());
                let stripped = canonical.strip_prefix(root_path).map_err(|_| {
                    SessionPortError::invalid_input(format!(
                        "Workspace reference path '{raw}' escapes the granted workspace."
                    ))
                })?;
                stripped.to_string_lossy().replace('\\', "/")
            } else {
                raw.clone()
            };
            let rel = relative_path(&rel_input, false).map_err(|_| {
                SessionPortError::invalid_input(format!(
                    "Workspace reference path '{raw}' escapes the granted workspace."
                ))
            })?;
            normalized.push(rel);
        }
        let resp = self.request(AgentRequest::ResolveWorkspaceReferences(
            ResolveWorkspaceReferences {
                root_path: root_str,
                paths: normalized,
            },
        ))?;
        match resp {
            AgentResponse::References(refs) => {
                let mut cache = self.staged_references.lock().unwrap();
                for item in &refs {
                    cache.insert(item.id.clone(), (None, item.clone()));
                }
                Ok(Some(refs))
            }
            _ => Err(SessionPortError::unavailable(
                "Server Agent runtime returned unexpected resolve-workspace-references response.",
            )),
        }
    }

    fn list_model_connections(
        &self,
        refresh: bool,
    ) -> Result<Option<ModelConnectionsRead>, SessionPortError> {
        let Some(service) = &self.model_connections else {
            return Ok(None);
        };
        if refresh {
            let _ = service.reread_blocking(std::time::Duration::from_secs(5));
        }
        let snap = service.snapshot();
        let mut connections = Vec::with_capacity(snap.connections.len() + 1);
        for conn in &snap.connections {
            let catalog = snap.catalogs.get(&conn.id);
            let mut models: Vec<String> = catalog
                .map(|c| c.models.iter().map(|m| m.id.clone()).collect())
                .unwrap_or_default();
            if models.is_empty() {
                for candidate in [&conn.default_model_id, &conn.manual_model_id]
                    .into_iter()
                    .flatten()
                {
                    if !candidate.trim().is_empty() && !models.contains(candidate) {
                        models.push(candidate.clone());
                    }
                }
            }
            connections.push(ServerModelConnectionInfo {
                id: conn.id.clone(),
                name: conn.name.clone(),
                driver: conn.driver.key().to_owned(),
                source_kind: conn.source_kind.key().to_owned(),
                managed: conn.managed,
                endpoint: (!conn.endpoint.trim().is_empty()).then(|| conn.endpoint.clone()),
                default_model_id: conn.default_model_id.clone(),
                models,
                catalog_status: catalog
                    .map(|c| c.status.key().to_owned())
                    .unwrap_or_else(|| "idle".to_owned()),
                error_code: catalog.and_then(|c| c.error_code.clone()),
            });
        }
        if !snap.managed_connections.is_empty() {
            let managed_models: Vec<String> = snap
                .managed_connections
                .iter()
                .filter_map(|c| {
                    if !c.model.trim().is_empty() {
                        Some(c.model.clone())
                    } else {
                        c.default_model_id.clone()
                    }
                })
                .collect();
            connections.push(ServerModelConnectionInfo {
                id: "puppyone-managed".into(),
                name: "PuppyOne Compute".into(),
                driver: "managed".into(),
                source_kind: "managed".into(),
                managed: true,
                endpoint: None,
                default_model_id: managed_models.first().cloned(),
                models: managed_models,
                catalog_status: "ready".into(),
                error_code: None,
            });
        }
        let managed = ServerManagedComputeInfo {
            payments_enabled: snap.payments_enabled,
            signed_in: snap.managed.signed_in,
            available: snap.managed.available,
            reason: snap.managed.reason.key().to_owned(),
            error_code: snap.managed.error_code.map(|e| e.key().to_owned()),
            balance_micro_usd: snap.managed.balance.map(|b| b.available_micro_usd),
            trial_credit_micro_usd: snap.managed.trial_credit_micro_usd,
            pending: snap.managed.pending,
        };
        Ok(Some(ModelConnectionsRead {
            revision: snap.revision,
            connections,
            managed,
        }))
    }

    fn read_account(
        &self,
        root_path: Option<&Path>,
        runtime_id: Option<&str>,
        refresh: bool,
    ) -> Result<Option<ProviderAccountStatus>, SessionPortError> {
        let root_str = root_path
            .map(|root| self.ensure_root_authorized(root))
            .transpose()?;
        let mut payload = serde_json::json!({ "refresh": refresh });
        if let Some(root) = &root_str {
            payload["rootPath"] = Value::String(root.clone());
        }
        if let Some(rt) = runtime_id.filter(|s| !s.trim().is_empty()) {
            payload["runtimeId"] = Value::String(rt.to_owned());
        }
        let account = self
            .request_transport(AgentOperation::ReadAccount, payload.clone())
            .ok()
            .and_then(|val| serde_json::from_value::<AccountState>(val).ok());
        let local_connections = self
            .request_transport(AgentOperation::DiscoverLocalConnections, payload)
            .ok()
            .and_then(|val| serde_json::from_value::<LocalConnectionsSnapshot>(val).ok());
        Ok(Some(ProviderAccountStatus {
            runtime_id: runtime_id.map(str::to_owned),
            account,
            local_connections,
        }))
    }

    fn list_background_processes(
        &self,
        root_path: &Path,
        session_id: Option<&str>,
    ) -> Result<Option<Vec<BackgroundProcessInfo>>, SessionPortError> {
        let root_str = root_path.to_string_lossy();
        let processes: Vec<BackgroundProcessInfo> = Budget::global()
            .snapshot()
            .into_iter()
            .filter(|row| row.project == root_str.as_ref())
            .filter(|row| session_id.is_none_or(|sid| row.key.contains(sid) || row.owner == sid))
            .map(budget_row_to_bg_info)
            .collect();
        Ok(Some(processes))
    }

    fn read_background_process_output(
        &self,
        root_path: &Path,
        process_id: &str,
        offset: u64,
        _max_bytes: usize,
    ) -> Result<Option<BackgroundProcessOutput>, SessionPortError> {
        let root_str = root_path.to_string_lossy();
        let matched = Budget::global()
            .snapshot()
            .into_iter()
            .find(|row| row.key == process_id && row.project == root_str.as_ref());
        let Some(row) = matched else {
            return Ok(None);
        };
        let info = budget_row_to_bg_info(row);
        Ok(Some(BackgroundProcessOutput {
            process_id: info.id,
            next_offset: offset,
            output: String::new(),
            truncated: false,
            state: info.state,
            exit_code: info.exit_code,
        }))
    }

    fn stop_background_process(
        &self,
        root_path: &Path,
        process_id: &str,
        _force: bool,
    ) -> Result<Option<BackgroundProcessInfo>, SessionPortError> {
        let root_str = root_path.to_string_lossy();
        let matched = Budget::global()
            .snapshot()
            .into_iter()
            .find(|row| row.key == process_id && row.project == root_str.as_ref());
        let Some(row) = matched else {
            return Ok(None);
        };
        let _ = Budget::global().terminate(process_id);
        let mut info = budget_row_to_bg_info(row);
        info.state = BackgroundProcessState::Stopping;
        Ok(Some(info))
    }
}

fn budget_row_to_bg_info(row: Row) -> BackgroundProcessInfo {
    let state = if row.failed {
        BackgroundProcessState::Failed
    } else if matches!(row.cleanup, Cleanup::Running | Cleanup::Unconfirmed) {
        BackgroundProcessState::Stopping
    } else if row.starting {
        BackgroundProcessState::Starting
    } else {
        BackgroundProcessState::Running
    };
    BackgroundProcessInfo {
        id: row.key,
        session_id: None,
        kind: Some(row.kind.to_owned()),
        command: format!("{} ({})", row.kind, row.owner),
        pid: row.pid,
        state,
        exit_code: None,
        rss_bytes: (row.rss > 0).then_some(row.rss),
        started_at: String::new(),
        updated_at: None,
    }
}

/// An engine failure as Channel 1 says it. An Agent that is not signed in on
/// this computer is `Unauthorized` (not retryable: someone signs it in here
/// first), so the asking computer can offer the sign-in; anything else is a
/// retryable `Unavailable`.
pub fn engine_failure(failure: OperationFailure) -> SessionPortError {
    match failure.code.as_str() {
        "AGENT_REPLY_LOST" => SessionPortError::outcome_unknown(failure.message),
        "AUTHENTICATION_REQUIRED" | "AUTHENTICATION_EXPIRED" | "AUTH_REQUIRED" | "AUTH_EXPIRED" => {
            SessionPortError::new(SessionPortErrorCode::Unauthorized, failure.message, false)
        }
        _ => SessionPortError::unavailable(failure.message),
    }
}

/// Composition-root factory constructing a standalone [`ServerAgentExecutor`] for
/// `--puppyone-server` (retained for Phase 3; unused in Phase 1).
#[allow(dead_code)]
pub fn build_runtime_agent_executor(
    user_data_path: PathBuf,
    app_version: String,
) -> Arc<dyn ServerAgentExecutor> {
    let driver = Arc::new(AgentEngineDriver::new(user_data_path, app_version));
    Arc::new(RuntimeAgentExecutor::new(driver))
}

/// Phase 1 Window-process factory constructing a [`ServerAgentExecutor`] backed
/// by the Window process's single shared [`AgentEngineHandle`].
pub fn build_window_agent_executor(handle: AgentEngineHandle) -> Arc<dyn ServerAgentExecutor> {
    build_window_agent_executor_with_models(handle, None)
}

/// Server-process factory constructing a [`ServerAgentExecutor`] backed by the
/// shared [`AgentEngineHandle`] and [`ModelConnectionService`].
pub fn build_window_agent_executor_with_models(
    handle: AgentEngineHandle,
    model_connections: Option<Arc<ModelConnectionService>>,
) -> Arc<dyn ServerAgentExecutor> {
    build_remote_agent_executor_with_models(handle, model_connections, RemoteTurns::Guest)
}

/// Who turns arriving over Channel 1 (from another computer or the Cloud)
/// run as on this Server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteTurns {
    /// A guest deployment runs another computer's turns sandboxed to the
    /// shared folder (the in-process Built-in Agent refuses it).
    Guest,
    /// Signed personal desktop grants can also address this user's home.
    PersonalOwner,
    /// A verified cloud owner runs turns as the
    /// owner's, Built-in Agent included.
    Owner,
}

/// Only the two verified owner channels of one personal computer share
/// turn identities and receipts. Each driver still dispatches operations as
/// its own window and authorizes its own roots, attachments and controls.
pub(super) fn channel_services(
    handle: AgentEngineHandle,
    models: Option<Arc<ModelConnectionService>>,
    turns: RemoteTurns,
    revision: CatalogRevision,
) -> (AgentSessionService, AgentSessionService) {
    if turns != RemoteTurns::PersonalOwner {
        let remote = remote_executor(handle.clone(), models.clone(), turns, revision.clone());
        return (
            AgentSessionService::new_local(local_executor(handle, models, revision)),
            if turns == RemoteTurns::Guest {
                AgentSessionService::new_guest(remote)
            } else {
                AgentSessionService::new(remote)
            },
        );
    }
    let dispatcher = Arc::new(SessionFrameDispatcher::new());
    let driver = |principal| {
        let mut driver = AgentEngineDriver::with_dispatcher(
            handle.clone(),
            models.clone(),
            principal,
            dispatcher.clone(),
        );
        driver.catalog_revision = revision.clone();
        Arc::new(driver)
    };
    AgentSessionService::paired_owners(
        Arc::new(RuntimeAgentExecutor::new_local(driver(
            ChannelPrincipal::Local,
        ))),
        Arc::new(RuntimeAgentExecutor::new_local(driver(
            ChannelPrincipal::RemoteOwner,
        ))),
    )
}

/// Channel 1 executor backed by the shared [`AgentEngineHandle`] and
/// [`ModelConnectionService`], running remote turns as `turns` says.
pub fn build_remote_agent_executor_with_models(
    handle: AgentEngineHandle,
    model_connections: Option<Arc<ModelConnectionService>>,
    turns: RemoteTurns,
) -> Arc<dyn ServerAgentExecutor> {
    remote_executor(handle, model_connections, turns, CatalogRevision::default())
}

pub(super) fn remote_executor(
    handle: AgentEngineHandle,
    model_connections: Option<Arc<ModelConnectionService>>,
    turns: RemoteTurns,
    revision: CatalogRevision,
) -> Arc<dyn ServerAgentExecutor> {
    let mut driver = match turns {
        RemoteTurns::Guest => AgentEngineDriver::with_handle_and_models(handle, model_connections),
        RemoteTurns::Owner | RemoteTurns::PersonalOwner => {
            AgentEngineDriver::with_owner_handle_and_models(handle, model_connections)
        }
    };
    driver.catalog_revision = revision;
    let mut executor = RuntimeAgentExecutor::new(Arc::new(driver));
    executor.forbid_home = turns != RemoteTurns::PersonalOwner;
    Arc::new(executor)
}

/// Local-computer Channel 1 executor backed by the shared [`AgentEngineHandle`]
/// and [`ModelConnectionService`], running under [`LOCAL_HOST_PRINCIPAL_WINDOW`]
/// and permitting any canonical existing local directory.
pub fn build_local_agent_executor_with_models(
    handle: AgentEngineHandle,
    model_connections: Option<Arc<ModelConnectionService>>,
) -> Arc<dyn ServerAgentExecutor> {
    local_executor(handle, model_connections, CatalogRevision::default())
}

pub(super) fn local_executor(
    handle: AgentEngineHandle,
    model_connections: Option<Arc<ModelConnectionService>>,
    revision: CatalogRevision,
) -> Arc<dyn ServerAgentExecutor> {
    let mut driver = AgentEngineDriver::with_local_handle_and_models(handle, model_connections);
    driver.catalog_revision = revision;
    Arc::new(RuntimeAgentExecutor::new_local(Arc::new(driver)))
}

#[cfg(test)]
#[path = "../../../../../tests/regression/server/integration/puppyone_server/runtime/agent_executor/integration_tests.rs"]
mod integration_tests;
