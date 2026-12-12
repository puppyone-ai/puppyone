//! Composition-root implementation of `po-workspace`'s [`HostAgentExecutor`]
//! backed by `po-agent`'s real [`AgentHostHandle`].
//!
//! Keeps the crate DAG strictly downward (the Host program composes the
//! engine, the products and `po-workspace`; `po-workspace` never depends on
//! `po-agent`).
//!
//! Security boundary:
//! - Every turn execution requires an authoritative `folder_root` resolved by
//!   `HostSsh` from the host's local `Folders` registry after checking
//!   `Capability::Agent`. Missing or non-directory roots are refused with
//!   `PermissionDenied`.
//! - Only canonicalized granted folder roots are authorized on the host's
//!   internal `AgentHostHandle`.
use crate::agent::contract::dto::{
    AccountState, AgentProjection, ControlCommand, Receipt, SessionControl, DraftReference, LocalConnectionsSnapshot, OperationFailure,
    RuntimeInspection, SessionFrame, SessionOpenResult, SessionSnapshot,
};
use crate::agent::contract::operation_error::read_agent_operation_failure;
use crate::agent::contract::protocol::{
    AgentEvent, AgentOperation, AgentRequest, AgentResponse, ApprovalDecision, CreateSession,
    FeedAck, InterruptTurn, ListSessions, OpenSession, ResolveApproval, ResolveQuestion,
    ResolveWorkspaceReferences, ResumeSession, RevokeReferences, RuntimeQuery, SessionTarget,
    StageFile, StageReferences, StartTurn, SteerTurn,
};
use crate::agent::contract::session_port::{
    BackgroundProcessInfo, BackgroundProcessOutput, BackgroundProcessState, DurableRun,
    DurableRunState, DurableToolCall, HostManagedComputeInfo, HostModelConnectionInfo,
    IncrementalRunProjector, IncrementalStep, InputPart, RunEventKind, ModelConnectionsRead,
    ProviderAccountStatus, ProviderCapability, ProviderModelInfo, SessionPortError,
    SessionPortErrorCode, SessionSummary, StageReferenceInput, SubmitTurn,
};
use crate::agent::model_connections::ModelConnectionService;
use crate::platform::host_budget::{Budget, Cleanup, Row};
use po_providers::{AgentHostHandle, AgentHostOptions, start_production_host};
use crate::workspace::hosts::agent_session::{
    HostAgentExecutor, HostExecutionContext, HostExecutionMode, HostExecutionOutput, HostRunSink,
    is_home_directory,
};
use crate::workspace::hosts::protocol::relative_path;
use crate::workspace::hosts::remote::runtime;
use base64::Engine as _;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

/// Virtual window ID used by the Window process's Channel 1 remote proxy when
/// operating on `po-agent`'s single `AgentHostHandle`.
pub use crate::agent::contract::session_status::HOST_VIRTUAL_WINDOW_ID;

/// Principal window ID used by the local computer's Channel 1 socket server so
/// local desktop conversations are never classified as remote-initiated (and
/// distinct from legacy `HostServer`'s `0x504f_4c48_0000` during coexistence).
pub const LOCAL_HOST_PRINCIPAL_WINDOW: u64 = 0x504f_4c48_0001;

/// Abstract host-side runtime driver seam separating [`RuntimeHostAgentExecutor`]'s
/// folder-grant enforcement from [`AgentHostHandle`]'s live process runtime (enabling
/// deterministic tests over real `russh` without spawning external CLIs).
pub trait HostRuntimeDriver: Send + Sync {
    fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError>;
    fn run_turn(
        &self,
        root_path: &Path,
        ctx: &HostExecutionContext,
    ) -> Result<HostExecutionOutput, SessionPortError>;
    fn resolve_approval(
        &self,
        root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
    ) -> Result<Option<HostExecutionOutput>, SessionPortError>;

    /// Non-blocking streaming turn submission. Default implementation bridges
    /// synchronous test mocks into `sink`.
    fn start_turn(
        &self,
        root_path: &Path,
        ctx: &HostExecutionContext,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let outcome = self.run_turn(root_path, ctx);
        sink.complete_with_output(outcome);
        Ok(HostExecutionMode::Completed)
    }

    /// Non-blocking streaming approval resolution. Default implementation
    /// bridges synchronous test mocks into `sink`.
    fn start_resolve_approval(
        &self,
        root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        if let Some(out) = self.resolve_approval(root_path, run_id, call_id, allow)? {
            sink.complete_with_output(Ok(out));
        }
        Ok(HostExecutionMode::Completed)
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
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        self.start_resolve_approval(root_path, run_id, call_id, allow, sink)
    }

    fn stop_run(&self, root_path: &Path, run_id: &str, sink: HostRunSink) -> Result<(), SessionPortError>;

    /// Delivers a mid-turn steering prompt onto an active run.
    fn steer_turn(
        &self,
        _root_path: &Path,
        _run_id: &str,
        _prompt: &str,
        _sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        Ok(HostExecutionMode::Completed)
    }

    fn list_sessions(
        &self,
        _root_path: &Path,
        _limit: usize,
    ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
        Ok(None)
    }

    fn get_runs(
        &self,
        _root_path: &Path,
        _folder_id: &str,
        _session_id: &str,
    ) -> Result<Option<Vec<DurableRun>>, SessionPortError> {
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
        _sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        Ok(HostExecutionMode::Completed)
    }

    fn start_resolve_question_with_rejection(
        &self,
        root_path: &Path,
        run_id: &str,
        request_id: &str,
        answers: Vec<Vec<String>>,
        _rejected: bool,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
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

/// Host-side Channel 1 [`HostAgentExecutor`] wired at the composition root.
///
/// Enforces that every turn carries a host-resolved `folder_root` backed by an
/// existing directory before invoking [`HostRuntimeDriver`].
pub struct RuntimeHostAgentExecutor {
    driver: Arc<dyn HostRuntimeDriver>,
    forbid_home: bool,
    run_roots: Mutex<HashMap<String, PathBuf>>,
}

impl RuntimeHostAgentExecutor {
    pub fn new(driver: Arc<dyn HostRuntimeDriver>) -> Self {
        Self {
            driver,
            forbid_home: true,
            run_roots: Mutex::default(),
        }
    }

    /// Local-computer Channel 1 executor permitting any canonical existing
    /// local directory on this machine (including `$HOME`).
    pub fn new_local(driver: Arc<dyn HostRuntimeDriver>) -> Self {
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
            SessionPortError::permission_denied("Shared folder root is unavailable on this host.")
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
        ctx: &HostExecutionContext,
    ) -> Result<PathBuf, SessionPortError> {
        let canonical = self.validate_root(ctx.folder_root.as_deref())?;
        self.run_roots
            .lock()
            .unwrap()
            .insert(ctx.run_id.clone(), canonical.clone());
        Ok(canonical)
    }
}

impl HostAgentExecutor for RuntimeHostAgentExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        self.driver.discover_providers().unwrap_or_default()
    }

    fn execute(&self, ctx: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {
        let canonical = self.validate_and_record_root(&ctx)?;
        self.driver.run_turn(&canonical, &ctx)
    }

    fn start_turn(
        &self,
        ctx: HostExecutionContext,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let canonical = self.validate_and_record_root(&ctx)?;
        self.driver.start_turn(&canonical, &ctx, sink)
    }

    fn resolve_approval(
        &self,
        _folder_id: &str,
        run_id: &str,
        call_id: &str,
        allow: bool,
    ) -> Result<Option<HostExecutionOutput>, SessionPortError> {
        let Some(root) = self.run_roots.lock().unwrap().get(run_id).cloned() else {
            return Err(SessionPortError::not_found(
                "Active host run not found for approval resolution.",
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
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let Some(root) = self.run_roots.lock().unwrap().get(run_id).cloned() else {
            return Err(SessionPortError::not_found(
                "Active host run not found for approval resolution.",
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
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let Some(root) = self.run_roots.lock().unwrap().get(run_id).cloned() else {
            return Err(SessionPortError::not_found(
                "Active host run not found for approval resolution.",
            ));
        };
        self.driver
            .start_resolve_approval_with_decision(&root, run_id, call_id, allow, decision, sink)
    }

    fn stop(&self, _folder_id: &str, run_id: &str, sink:HostRunSink) -> Result<(), SessionPortError> {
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
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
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

    fn get_runs(
        &self,
        folder_id: &str,
        folder_root: Option<&Path>,
        session_id: &str,
    ) -> Result<Option<Vec<DurableRun>>, SessionPortError> {
        let canonical = self.validate_root(folder_root)?;
        let runs = self.driver.get_runs(&canonical, folder_id, session_id)?;
        if let Some(runs) = &runs {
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
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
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
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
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

/// Control callbacks used by [`SessionFrameDispatcher`] to acknowledge applied
/// `SessionFrame::Delta` frames and perform ONE-SHOT `ResumeSession` recovery
/// strictly when `ResyncRequired` / revision gaps / malformed frames occur.
pub trait FeedControl: Send + Sync {
    fn acknowledge_feed(&self, ack: FeedAck);
    fn resync_once(
        &self,
        root_path: &str,
        session_id: &str,
    ) -> Result<Box<SessionSnapshot>, SessionPortError>;
}

struct ActiveStreamRun {
    command_id: String,
    awaiting: Option<Delivery>,
    reported: Option<Delivery>,
    projector: IncrementalRunProjector,
    sink: HostRunSink,
}

struct AttachedSessionState {
    root_path: String,
    agent_session_id: String,
    instance_id: Option<String>,
    subscription_id: String,
    stream_id: String,
    revision: i64,
    projection: AgentProjection,
    control:SessionControl,
    pending:HashMap<String,ActiveStreamRun>,
}

/// Event-driven live replica applying `po-agent` `SessionFrame::Delta` patches
/// in-memory via [`AgentProjection::apply`] and projecting exact incremental
/// Channel 1 events straight into [`HostRunSink`] with **zero `ResumeSession`
/// polling** on the normal streaming path.
#[derive(Default)]
pub struct SessionFrameDispatcher {
    subscriptions: Mutex<HashMap<String, AttachedSessionState>>,
    bindings:Mutex<HashMap<String,BoundRun>>,
}

impl SessionFrameDispatcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an attached `po-agent` subscription from its baseline
    /// [`SessionSnapshot`] returned by `AttachSession`.
    pub fn register_subscription(
        &self,
        root_path: String,
        agent_session_id: String,
        instance_id: Option<String>,
        subscription_id: String,
        snapshot: &SessionSnapshot,
    ) -> Result<(), SessionPortError> {
        let projection = AgentProjection::project(&snapshot.display, None).map_err(|err| {
            SessionPortError::unavailable(format!(
                "Host Agent session snapshot failed projection: {err}"
            ))
        })?;
        let state = AttachedSessionState {
            root_path,
            agent_session_id,
            instance_id: snapshot.session.instance_id.clone().or(instance_id),
            subscription_id: subscription_id.clone(),
            stream_id: snapshot.cursor.stream_id.clone(),
            revision: snapshot.cursor.revision,
            projection,
            control:snapshot.control.clone(),
            pending:HashMap::new(),
        };
        self.subscriptions
            .lock()
            .unwrap()
            .insert(subscription_id, state);
        Ok(())
    }

    /// Register by command before starting the RPC. More than one accepted
    /// command can share a subscription. Only Core can assign the native ID.
    pub fn begin_run(
        &self, subscription_id: &str, run_id: String, command_id: String, sink: HostRunSink,
    ) -> Result<(), SessionPortError> {
        let mut subs = self.subscriptions.lock().unwrap();
        let state = subs.get_mut(subscription_id).ok_or_else(||
            SessionPortError::unavailable("Host Agent session feed is not attached."))?;
        state.pending.insert(run_id, ActiveStreamRun {
            command_id, sink, projector: IncrementalRunProjector::new(None),
            awaiting: None, reported:None,
        });
        Ok(())
    }

    fn accept_start(&self, subscription_id: &str, run_id: &str, receipt: &Receipt) {
        let emissions = {
            let mut subs = self.subscriptions.lock().unwrap();
            let Some(state) = subs.get_mut(subscription_id) else { return };
            let Some(active) = state.pending.get_mut(run_id) else {return};
            // A control frame can be newer than the command's RPC response.
            if active.projector.turn_id().is_none() {
                match start_delivery(receipt, &active.command_id) {
                    Delivery::Bound(turn) => active.projector.set_turn_id(turn),
                    delivery => active.awaiting = Some(delivery),
                }
            }
            self.observe(state)
        };
        flush_steps(emissions);
    }

    /// Reusing the same projector preserves the text and tool cursors.
    /// A run opened through history already has a verified native ID.
    pub fn resume_after_approval(
        &self, subscription_id: &str, run_id: &str, turn_id: &str, sink: HostRunSink,
    ) {
        let mut subs = self.subscriptions.lock().unwrap();
        let Some(state) = subs.get_mut(subscription_id) else { return };
        state.pending.entry(run_id.to_owned()).or_insert_with(|| ActiveStreamRun {
            command_id: String::new(), sink,
            projector: IncrementalRunProjector::new(Some(turn_id.to_owned())),
            awaiting: None, reported:None,
        });
    }

    /// A rejected submission has no remaining native work to observe.
    pub fn clear_run(&self, subscription_id: &str, run_id: &str) {
        if let Some(state) = self.subscriptions.lock().unwrap().get_mut(subscription_id) {
            state.pending.remove(run_id);
        }
    }

    fn observe(&self, state: &mut AttachedSessionState) -> Vec<(HostRunSink, IncrementalStep)> {
        let mut emissions = Vec::new();
        state.pending.retain(|id, run| {
            if run.sink.is_terminal() {return false;}
            let mut step = IncrementalStep::default();
            if run.projector.turn_id().is_none() {
                let delivery = state.control.command(&run.command_id)
                    .filter(|c| c.kind == "start")
                    .and_then(command_delivery)
                    .or_else(||run.awaiting.clone());
                match delivery {
                    Some(Delivery::Bound(turn)) => {
                        run.projector.set_turn_id(turn);
                        if run.awaiting.take().is_some() {
                            step.events.push(RunEventKind::StateChanged {
                                state: DurableRunState::Running, error_code: None,
                            });
                        }
                    }
                    Some(Delivery::Rejected) => step.terminal = Some(DurableRunState::Failed),
                    Some(Delivery::Cancelled) => step.terminal = Some(DurableRunState::Stopped),
                    Some(delivery) => {
                        let queued = delivery == Delivery::Queued;
                        let status = if queued {DurableRunState::Queued} else {DurableRunState::Running};
                        let code = (!queued).then(|| "outcome_unknown".to_owned());
                        if run.reported.as_ref() != Some(&delivery) {
                            step.events.push(RunEventKind::StateChanged {state:status, error_code:code});
                            run.reported = Some(delivery.clone());
                        }
                        run.awaiting = Some(delivery);
                    }
                    None => return true,
                }
            }
            if let Some(turn) = run.projector.turn_id().map(str::to_owned) {
                let mut bindings = self.bindings.lock().unwrap();
                bindings.entry(id.clone()).or_insert_with(|| BoundRun {
                    root_path: state.root_path.clone(), agent_session_id:state.agent_session_id.clone(),
                    subscription_id:state.subscription_id.clone(), turn_id:turn.clone(),
                });
                drop(bindings);
                step.events.extend(run.projector.observe(&state.projection).events);
                // Display patches may be partial, late, or from an earlier
                // turn. Only the Core's matching terminal fact can end a run.
                step.terminal = confirmed_outcome(&state.control, &turn);
                if step.terminal.is_none()
                    && state.control.execution.uncertain_turn_id.as_deref() == Some(&turn)
                    && run.reported != Some(Delivery::Unknown) {
                    run.reported = Some(Delivery::Unknown);
                    step.events.push(RunEventKind::StateChanged {
                        state: DurableRunState::Running, error_code:Some("outcome_unknown".into())
                    });
                }
            }
            let keep = step.terminal.is_none();
            if !keep || !step.events.is_empty() {
                emissions.push((run.sink.clone(),step));
            }
            keep
        });
        emissions
    }

    /// Handles one inbound `po-agent` [`SessionFrame`] in strict FIFO order.
    pub fn handle_frame(&self, frame: SessionFrame, control: &dyn FeedControl) {
        match frame {
            SessionFrame::Delta {
                subscription_id,
                stream_id,
                base_revision,
                revision,
                display_patch,
                session,
                control:next_control,
            } => {
                enum DeltaDecision {
                    Ignore,
                    Applied {
                        ack: FeedAck,
                        emission: Vec<(HostRunSink, IncrementalStep)>,
                    },
                    NeedsResync {
                        root_path: String,
                        agent_session_id: String,
                    },
                }

                let decision = {
                    let mut subs = self.subscriptions.lock().unwrap();
                    let Some(state) = subs.get_mut(&subscription_id) else {
                        return;
                    };
                    if stream_id == state.stream_id && revision <= state.revision {
                        DeltaDecision::Ignore
                    } else if stream_id == state.stream_id
                        && base_revision == state.revision
                        && session.id == state.agent_session_id
                        && (state.instance_id.is_none() || session.instance_id.is_none() || session.instance_id == state.instance_id)
                        && (state.control.session_epoch.is_empty() || state.control.session_epoch == next_control.session_epoch)
                    {
                        match state.projection.apply(&display_patch) {
                            Ok(next_projection) => {
                                state.projection = next_projection;
                                state.control = *next_control;
                                state.revision = revision;
                                if let Some(inst) = session.instance_id.clone() {
                                    state.instance_id = Some(inst);
                                }
                                let emission = self.observe(state);
                                let ack = FeedAck {
                                    root_path: state.root_path.clone(),
                                    session_id: state.agent_session_id.clone(),
                                    instance_id: state.instance_id.clone(),
                                    subscription_id: state.subscription_id.clone(),
                                    stream_id: state.stream_id.clone(),
                                    revision: state.revision,
                                };
                                DeltaDecision::Applied { ack, emission }
                            }
                            Err(_) => DeltaDecision::NeedsResync {
                                root_path: state.root_path.clone(),
                                agent_session_id: state.agent_session_id.clone(),
                            },
                        }
                    } else {
                        DeltaDecision::NeedsResync {
                            root_path: state.root_path.clone(),
                            agent_session_id: state.agent_session_id.clone(),
                        }
                    }
                };

                match decision {
                    DeltaDecision::Ignore => {}
                    DeltaDecision::Applied { ack, emission } => {
                        flush_steps(emission);
                        control.acknowledge_feed(ack);
                    }
                    DeltaDecision::NeedsResync {
                        root_path,
                        agent_session_id,
                    } => {
                        self.resync_once(&subscription_id, &root_path, &agent_session_id, control);
                    }
                }
            }
            SessionFrame::ResyncRequired {
                subscription_id, ..
            }
            | SessionFrame::Malformed {
                subscription_id: Some(subscription_id),
                ..
            } => {
                let target = {
                    let subs = self.subscriptions.lock().unwrap();
                    subs.get(&subscription_id)
                        .map(|s| (s.root_path.clone(), s.agent_session_id.clone()))
                };
                if let Some((root_path, agent_session_id)) = target {
                    self.resync_once(&subscription_id, &root_path, &agent_session_id, control);
                }
            }
            SessionFrame::Malformed {
                subscription_id: None,
                ..
            } => {}
        }
    }

    fn resync_once(
        &self,
        subscription_id: &str,
        root_path: &str,
        agent_session_id: &str,
        control: &dyn FeedControl,
    ) {
        let Ok(snapshot) = control.resync_once(root_path, agent_session_id) else {
            return;
        };
        let Ok(next_projection) = AgentProjection::project(&snapshot.display, None) else {
            return;
        };
        let (ack, emission) = {
            let mut subs = self.subscriptions.lock().unwrap();
            let Some(state) = subs.get_mut(subscription_id) else {
                return;
            };
            if snapshot.session.id != state.agent_session_id
                || (state.stream_id == snapshot.cursor.stream_id && snapshot.cursor.revision < state.revision)
                || (!state.control.session_epoch.is_empty() && state.control.session_epoch != snapshot.control.session_epoch)
                || (state.instance_id.is_some() && snapshot.session.instance_id.is_some() && state.instance_id != snapshot.session.instance_id) {
                return;
            }
            state.control = snapshot.control.clone();
            state.stream_id = snapshot.cursor.stream_id.clone();
            state.revision = snapshot.cursor.revision;
            state.projection = next_projection;
            if let Some(inst) = snapshot.session.instance_id.clone() {
                state.instance_id = Some(inst);
            }
            let emission = self.observe(state);
            let ack = FeedAck {
                root_path: state.root_path.clone(),
                session_id: state.agent_session_id.clone(),
                instance_id: state.instance_id.clone(),
                subscription_id: state.subscription_id.clone(),
                stream_id: state.stream_id.clone(),
                revision: state.revision,
            };
            (ack, emission)
        };
        flush_steps(emission);
        control.acknowledge_feed(ack);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Delivery {
    Bound(String), Queued, Unknown, Cancelled, Rejected,
}

fn start_delivery(receipt: &Receipt, command: &str) -> Delivery {
    if receipt.command_id.as_deref().is_some_and(|id| id != command) || receipt.rest.is_true("outcomeUnknown") {
        return Delivery::Unknown;
    }
    let status = receipt.rest.text("deliveryStatus").or(receipt.status.as_deref());
    match status {
        Some("cancelled") => Delivery::Cancelled,
        Some("rejected") => Delivery::Rejected,
        _ if receipt.accepted == Some(false) => Delivery::Rejected,
        _ if receipt.queued == Some(true) || status == Some("queued") => Delivery::Queued,
        Some("accepted") | None => receipt.turn_id.clone().filter(|t| !t.is_empty())
            .map(Delivery::Bound).unwrap_or(Delivery::Unknown),
        _ => Delivery::Unknown,
    }
}

fn command_delivery(command: &ControlCommand) -> Option<Delivery> {
    match command.status.as_str() {
        "accepted" => command.target_turn_id.clone().filter(|id|!id.is_empty()).map(Delivery::Bound),
        "queued" => Some(Delivery::Queued),
        "outcome-unknown" => Some(Delivery::Unknown),
        "cancelled" => Some(Delivery::Cancelled),
        "rejected" => Some(Delivery::Rejected),
        _ => None,
    }
}

fn confirmed_outcome(control: &SessionControl, turn: &str) -> Option<DurableRunState> {
    match control.terminal_outcomes.get(turn)?.as_str() {
        "completed" => Some(DurableRunState::Succeeded),
        "failed" => Some(DurableRunState::Failed),
        "interrupted" => Some(DurableRunState::Stopped),
        _ => None,
    }
}

fn flush_steps(steps: Vec<(HostRunSink, IncrementalStep)>) {
    for (sink,step) in steps {
        flush_step(&sink,step);
    }
}

fn flush_step(sink: &HostRunSink, step: IncrementalStep) {
    for event in step.events {
        sink.emit(event);
    }
    if let Some(final_state) = step.terminal {
        let err_code =
            (final_state == DurableRunState::Failed).then(|| "host_runtime_failed".into());
        sink.finish(final_state, err_code);
    }
}

#[derive(Clone, Debug)]
struct BoundSession {
    root_path: String,
    agent_session_id: String,
    subscription_id: String,
}

#[derive(Clone, Debug)]
struct BoundRun {
    root_path: String,
    agent_session_id: String,
    subscription_id: String,
    turn_id: String,
}

struct HandleFeedControl {
    handle: AgentHostHandle,
    window_id: u64,
}

impl FeedControl for HandleFeedControl {
    fn acknowledge_feed(&self, ack: FeedAck) {
        let _ = runtime().block_on(
            self.handle
                .request(self.window_id, AgentRequest::AcknowledgeFeed(ack)),
        );
    }

    fn resync_once(
        &self,
        root_path: &str,
        session_id: &str,
    ) -> Result<Box<SessionSnapshot>, SessionPortError> {
        let resp = runtime()
            .block_on(self.handle.request(
                self.window_id,
                AgentRequest::ResumeSession(ResumeSession {
                    root_path: root_path.to_owned(),
                    session_id: Some(session_id.to_owned()),
                    ..ResumeSession::default()
                }),
            ))
            .map_err(engine_failure)?;
        match resp {
            AgentResponse::Snapshot(snapshot) => Ok(snapshot),
            _ => Err(SessionPortError::unavailable(
                "Host Agent runtime returned unexpected resync response.",
            )),
        }
    }
}

/// Production [`HostRuntimeDriver`] lazily starting `po-agent`'s real
/// [`AgentHostHandle`] inside `--puppyone-host` and streaming incremental
/// `SessionFrame::Delta` patches directly into [`HostRunSink`] with zero
/// `ResumeSession` polling.
pub struct AgentHostRuntimeDriver {
    user_data_path: PathBuf,
    app_version: String,
    window_id: u64,
    handle: OnceLock<Result<AgentHostHandle, String>>,
    model_connections: Option<Arc<ModelConnectionService>>,
    managed_guest_roots: bool,
    authorized_roots: Mutex<HashSet<String>>,
    sessions: Mutex<HashMap<(String, String), BoundSession>>,
    staged_references: Mutex<HashMap<String, (Option<String>, DraftReference)>>,
    cached_providers: Mutex<Option<(std::time::Instant, Vec<ProviderCapability>)>>,
    discover_lock: Mutex<()>,
    dispatcher: Arc<SessionFrameDispatcher>,
}

impl AgentHostRuntimeDriver {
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
            cached_providers: Mutex::default(),
            discover_lock: Mutex::default(),
            dispatcher: Arc::new(SessionFrameDispatcher::new()),
        }
    }

    /// Creates a driver attached to an existing [`AgentHostHandle`] without
    /// starting a second Agent runtime. Its window is a remote guest limited
    /// to the shared folders the Host's Channel 1 server resolved.
    pub fn with_handle(handle: AgentHostHandle) -> Self {
        Self::with_handle_and_models(handle, None)
    }

    /// Creates a driver attached to an existing [`AgentHostHandle`] and an
    /// optional [`ModelConnectionService`] so Channel 1 v2 clients can read
    /// secret-free model connections & managed compute status.
    pub fn with_handle_and_models(
        handle: AgentHostHandle,
        model_connections: Option<Arc<ModelConnectionService>>,
    ) -> Self {
        Self::with_window_and_models(handle, model_connections, HOST_VIRTUAL_WINDOW_ID, true)
    }

    /// A cloud computer's Channel 1 driver. The computer is its owner's
    /// alone and only the owner reaches it (through the Cloud), so the
    /// folder the Channel 1 server resolved opens as the owner's: no guest
    /// sandbox, the computer itself is the boundary.
    pub fn with_owner_handle_and_models(
        handle: AgentHostHandle,
        model_connections: Option<Arc<ModelConnectionService>>,
    ) -> Self {
        Self::with_window_and_models(handle, model_connections, HOST_VIRTUAL_WINDOW_ID, false)
    }

    /// Local-computer Channel 1 driver running under [`LOCAL_HOST_PRINCIPAL_WINDOW`]
    /// and authorizing canonical local workspace roots directly on `handle`.
    pub fn with_local_handle_and_models(
        handle: AgentHostHandle,
        model_connections: Option<Arc<ModelConnectionService>>,
    ) -> Self {
        Self::with_window_and_models(
            handle,
            model_connections,
            LOCAL_HOST_PRINCIPAL_WINDOW,
            false,
        )
    }

    fn with_window_and_models(
        handle: AgentHostHandle,
        model_connections: Option<Arc<ModelConnectionService>>,
        window_id: u64,
        managed_guest_roots: bool,
    ) -> Self {
        let dispatcher = Arc::new(SessionFrameDispatcher::new());
        Self::attach_virtual_window(&handle, window_id, &dispatcher);
        let cell = OnceLock::new();
        let _ = cell.set(Ok(handle));
        Self {
            user_data_path: PathBuf::new(),
            app_version: String::new(),
            window_id,
            handle: cell,
            model_connections,
            managed_guest_roots,
            authorized_roots: Mutex::default(),
            sessions: Mutex::default(),
            staged_references: Mutex::default(),
            cached_providers: Mutex::default(),
            discover_lock: Mutex::default(),
            dispatcher,
        }
    }

    fn attach_virtual_window(
        handle: &AgentHostHandle,
        window_id: u64,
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
        handle.open_window(
            window_id,
            Box::new(move |event: AgentEvent| {
                let AgentEvent::SessionFrame(frame) = event;
                let _ = tx.send(frame);
            }),
        );
    }

    fn handle(&self) -> Result<AgentHostHandle, SessionPortError> {
        let result = self.handle.get_or_init(|| {
            let options = AgentHostOptions {
                user_data_path: self.user_data_path.clone(),
                app_version: self.app_version.clone(),
                executable_path: std::env::current_exe()
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned()),
                ..AgentHostOptions::default()
            };
            let handle = start_production_host(options).map_err(|e| e.to_string())?;
            Self::attach_virtual_window(&handle, self.window_id, &self.dispatcher);
            Ok(handle)
        });
        match result {
            Ok(handle) => Ok(handle.clone()),
            Err(err) => Err(SessionPortError::unavailable(format!(
                "Unable to start host Agent runtime: {err}"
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
        let reply = runtime().block_on(handle.request_transport(
            self.window_id,
            operation,
            payload,
        ));
        match read_agent_operation_failure(&reply) {
            Ok(Some(failure_val)) => {
                let failure: OperationFailure =
                    serde_json::from_value(failure_val).unwrap_or_else(|_| OperationFailure {
                        code: "OPERATION_FAILED".into(),
                        message: "Host Agent operation failed.".into(),
                        ..Default::default()
                    });
                return Err(engine_failure(failure));
            }
            Err(err) => {
                return Err(SessionPortError::unavailable(format!(
                    "Host Agent operation returned malformed failure: {}",
                    err.0
                )));
            }
            Ok(None) => {}
        }
        Ok(reply)
    }

    /// Opens `root_path` for this driver's window on first use. Remote roots
    /// come from the Host's Channel 1 server, which hands over only the
    /// folder it resolved from an active `folder.agent` grant; a guest window
    /// may use exactly the roots it has been given, sandboxed to them.
    fn ensure_root_authorized(&self, root_path: &Path) -> Result<String, SessionPortError> {
        let root_str = root_path.to_string_lossy().into_owned();
        let handle = self.handle()?;
        let mut set = self.authorized_roots.lock().unwrap();
        if set.insert(root_str.clone()) {
            if self.managed_guest_roots {
                handle.configure_remote_guest(self.window_id, set.iter().cloned());
            } else {
                handle.authorize_roots(self.window_id, set.iter().cloned());
            }
        }
        Ok(root_str)
    }

    fn bind_snapshot(
        &self,
        folder_id: &str,
        host_session_id: &str,
        root_str: &str,
        snapshot: Box<SessionSnapshot>,
    ) -> Result<BoundSession, SessionPortError> {
        let agent_session_id = snapshot.session.id.clone();
        let instance_id = snapshot.session.instance_id.clone();
        let attach_resp = self.request(AgentRequest::AttachSession(SessionTarget {
            root_path: root_str.to_owned(),
            session_id: agent_session_id.clone(),
            instance_id: instance_id.clone(),
        }))?;
        let AgentResponse::FeedReceipt(receipt) = attach_resp else {
            return Err(SessionPortError::unavailable(
                "Host Agent runtime returned unexpected attach-session response.",
            ));
        };
        let baseline = receipt.snapshot.unwrap_or(snapshot);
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
        let _ = self.request(AgentRequest::AcknowledgeFeed(FeedAck {
            root_path: root_str.to_owned(),
            session_id: agent_session_id.clone(),
            instance_id: baseline_instance,
            subscription_id: subscription_id.clone(),
            stream_id: baseline_stream_id,
            revision: baseline_revision,
        }));
        let bound = BoundSession {
            root_path: root_str.to_owned(),
            agent_session_id: agent_session_id.clone(),
            subscription_id,
        };
        let mut sessions = self.sessions.lock().unwrap();
        sessions.insert(
            (folder_id.to_owned(), host_session_id.to_owned()),
            bound.clone(),
        );
        sessions.insert((folder_id.to_owned(), agent_session_id), bound.clone());
        Ok(bound)
    }

    /// The runtime of `session_id` as this computer lists it (recorded
    /// conversations and the archived catalog); opening needs it.
    fn listed_runtime(&self, root_str: &str, session_id: &str) -> Option<String> {
        let Ok(AgentResponse::Sessions(page)) =
            self.request(AgentRequest::ListSessions(ListSessions {
                root_path: root_str.to_owned(),
                include_archived: Some(true),
                ..ListSessions::default()
            }))
        else {
            return None;
        };
        page.sessions
            .into_iter()
            .find(|item| item.id == session_id)
            .and_then(|item| {
                item.runtime_id
                    .filter(|id| !id.trim().is_empty())
                    .or_else(|| (!item.provider.trim().is_empty()).then_some(item.provider))
            })
    }

    fn ensure_session(
        &self,
        folder_id: &str,
        host_session_id: &str,
        root_str: &str,
        ctx: &HostExecutionContext,
    ) -> Result<BoundSession, SessionPortError> {
        let key = (folder_id.to_owned(), host_session_id.to_owned());
        if let Some(existing) = self.sessions.lock().unwrap().get(&key).cloned() {
            return Ok(existing);
        }
        // If `host_session_id` names an existing live or historical session on
        // this machine, attach directly to it instead of spawning a duplicate.
        if !host_session_id.trim().is_empty()
            && !host_session_id.starts_with("host-session-")
            && let Ok(AgentResponse::Snapshot(resumed)) =
                self.request(AgentRequest::ResumeSession(ResumeSession {
                    root_path: root_str.to_owned(),
                    session_id: Some(host_session_id.to_owned()),
                    ..ResumeSession::default()
                }))
        {
            return self.bind_snapshot(folder_id, host_session_id, root_str, resumed);
        }
        let resp = self.request(AgentRequest::CreateSession(CreateSession {
            root_path: root_str.to_owned(),
            runtime_id: ctx.turn.provider_id.clone(),
            model: ctx.turn.model_id.clone(),
            effort: ctx.turn.effort.clone(),
            mode: ctx.turn.mode_id.clone(),
            ..CreateSession::default()
        }))?;
        let AgentResponse::Snapshot(created_snapshot) = resp else {
            return Err(SessionPortError::unavailable(
                "Host Agent runtime returned unexpected create-session response.",
            ));
        };
        self.bind_snapshot(folder_id, host_session_id, root_str, created_snapshot)
    }

    fn collect_turn_references(
        &self,
        root_path: &Path,
        root_str: &str,
        ctx: &HostExecutionContext,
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
                InputPart::Text { .. } | InputPart::Attachment(_) => {}
            }
        }
        if !workspace_paths.is_empty()
            && let Some(resolved) =
                self.resolve_workspace_references(root_path, workspace_paths)?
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
        ctx: &HostExecutionContext,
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

impl HostRuntimeDriver for AgentHostRuntimeDriver {
    fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError> {
        const PROVIDER_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(30);
        let _guard = self.discover_lock.lock().unwrap();
        if let Some((captured_at, cached)) = self.cached_providers.lock().unwrap().as_ref()
            && captured_at.elapsed() < PROVIDER_CACHE_TTL
        {
            return Ok(cached.clone());
        }
        let resp = self.request(AgentRequest::DiscoverRuntimes(RuntimeQuery::default()))?;
        let AgentResponse::Inspection(inspection) = resp else {
            return Ok(Vec::new());
        };
        let selected = inspection
            .selected_runtime_id
            .clone()
            .or_else(|| inspection.runtime.as_ref().map(|rt| rt.id.clone()));
        let other_ids: Vec<String> = inspection
            .runtimes
            .as_ref()
            .map(|catalog| {
                catalog
                    .iter()
                    .filter(|entry| entry.readiness.selectable.unwrap_or(true))
                    .map(|entry| entry.descriptor.id.clone())
                    .filter(|id| selected.as_deref() != Some(id.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        let mut own_inspections: HashMap<String, RuntimeInspection> = HashMap::new();
        if !other_ids.is_empty()
            && let Ok(handle) = self.handle()
        {
            let window_id = self.window_id;
            let fetched = runtime().block_on(async move {
                let mut tasks = Vec::with_capacity(other_ids.len());
                for id in other_ids {
                    let handle = handle.clone();
                    tasks.push(tokio::spawn(async move {
                        let res = handle
                            .request(
                                window_id,
                                AgentRequest::DiscoverRuntimes(RuntimeQuery {
                                    runtime_id: Some(id.clone()),
                                    ..RuntimeQuery::default()
                                }),
                            )
                            .await;
                        (id, res)
                    }));
                }
                let mut map = HashMap::with_capacity(tasks.len());
                for task in tasks {
                    if let Ok((id, Ok(AgentResponse::Inspection(own)))) = task.await {
                        map.insert(id, *own);
                    }
                }
                map
            });
            own_inspections = fetched;
        }
        let providers = providers_from_inspection(&inspection, |id| own_inspections.remove(id));
        *self.cached_providers.lock().unwrap() =
            Some((std::time::Instant::now(), providers.clone()));
        Ok(providers)
    }

    fn run_turn(
        &self,
        _root_path: &Path,
        _ctx: &HostExecutionContext,
    ) -> Result<HostExecutionOutput, SessionPortError> {
        Err(SessionPortError::unsupported(
            "AgentHostRuntimeDriver uses non-blocking start_turn streaming.",
        ))
    }

    fn start_turn(
        &self,
        root_path: &Path,
        ctx: &HostExecutionContext,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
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

        // Attach streaming sink BEFORE sending StartTurn so immediate deltas
        // cannot outrace registration.
        self.dispatcher
            .begin_run(&bound.subscription_id, ctx.run_id.clone(),ctx.turn.request_id.clone(), sink)?;

        let resp = match self.request(AgentRequest::StartTurn(StartTurn {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            command_id: Some(ctx.turn.request_id.clone()),
            prompt,
            model: ctx.turn.model_id.clone(),
            effort: ctx.turn.effort.clone(),
            mode: ctx.turn.mode_id.clone(),
            reference_epoch,
            references,
            ..StartTurn::default()
        })) {
            Ok(resp) => resp,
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
        self.dispatcher.accept_start(&bound.subscription_id, &ctx.run_id, &receipt);
        Ok(HostExecutionMode::Streaming)
    }

    fn resolve_approval(
        &self,
        _root_path: &Path,
        _run_id: &str,
        _call_id: &str,
        _allow: bool,
    ) -> Result<Option<HostExecutionOutput>, SessionPortError> {
        Err(SessionPortError::unsupported(
            "AgentHostRuntimeDriver uses non-blocking start_resolve_approval streaming.",
        ))
    }

    fn start_resolve_approval(
        &self,
        root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        self.start_resolve_approval_with_decision(root_path, run_id, call_id, allow, None, sink)
    }

    fn start_resolve_approval_with_decision(
        &self,
        _root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
        decision: Option<&str>,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let Some(bound) = self.dispatcher.bindings.lock().unwrap().get(run_id).cloned() else {
            return Ok(HostExecutionMode::Completed);
        };
        self.dispatcher
            .resume_after_approval(&bound.subscription_id, run_id, &bound.turn_id, sink);
        let decision = decision.and_then(ApprovalDecision::parse).unwrap_or(if allow {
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
            preconditions: Default::default(),
            decision,
        }))?;
        Ok(HostExecutionMode::Streaming)
    }

    fn stop_run(&self, _root_path: &Path, run_id: &str, sink: HostRunSink) -> Result<(), SessionPortError> {
        let bound = self.dispatcher.bindings.lock().unwrap().get(run_id).cloned()
            .filter(|b|Path::new(&b.root_path) == _root_path)
            .ok_or_else(||SessionPortError::conflict("This command has no confirmed running turn."))?;
        self.dispatcher.resume_after_approval(&bound.subscription_id,run_id,&bound.turn_id,sink);
        let command_id = format!("stop-{run_id}");
        let response = self.request(AgentRequest::InterruptTurn(InterruptTurn {
            root_path: bound.root_path,
            session_id: bound.agent_session_id,
            turn_id: bound.turn_id.clone(),
            command_id: Some(command_id.clone()),
            preconditions: Default::default(),
        }))?;
        let AgentResponse::Receipt(receipt) = response else {
            return Err(SessionPortError::outcome_unknown("Missing interrupt receipt."));
        };
        if receipt.accepted == Some(false) || receipt.rest.text("deliveryStatus")==Some("rejected") {
            return Err(SessionPortError::conflict("The Agent rejected the interrupt."));
        }
        if receipt.turn_id.as_deref() != Some(&bound.turn_id)
            || receipt.command_id.as_deref() != Some(&command_id)
            || !receipt.rest.is_true("interruptRequested")
            || receipt.rest.is_true("outcomeUnknown") {
            return Err(SessionPortError::outcome_unknown("Interrupt not confirmed."));
        }
        Ok(())
    }

    fn steer_turn(
        &self,
        _root_path: &Path,
        run_id: &str,
        prompt: &str,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let Some(bound) = self.dispatcher.bindings.lock().unwrap().get(run_id).cloned() else {
            return Ok(HostExecutionMode::Completed);
        };
        self.dispatcher
            .resume_after_approval(&bound.subscription_id, run_id, &bound.turn_id, sink);
        self.request(AgentRequest::SteerTurn(SteerTurn {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            turn_id: bound.turn_id.clone(),
            command_id: None,
            preconditions: Default::default(),
            message: prompt.to_owned(),
            reference_epoch: None,
            prompt_mentions: None,
            references: None,
        }))?;
        Ok(HostExecutionMode::Streaming)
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
        let resp = self.request(AgentRequest::ListSessions(ListSessions {
            root_path: root_str,
            include_archived: Some(include_archived),
            limit: (limit > 0).then_some(limit as i64),
            ..ListSessions::default()
        }))?;
        let AgentResponse::Sessions(page) = resp else {
            return Ok(Some(Vec::new()));
        };
        let summaries = page
            .sessions
            .into_iter()
            .map(|item| SessionSummary {
                id: item.id,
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
                "Host Agent runtime returned unexpected create-session response.",
            ));
        };
        let real_id = created_snapshot.session.id.clone();
        self.bind_snapshot(folder_id, &real_id, &root_str, created_snapshot)?;
        Ok(Some(real_id))
    }

    fn get_runs(
        &self,
        root_path: &Path,
        folder_id: &str,
        session_id: &str,
    ) -> Result<Option<Vec<DurableRun>>, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        // Reading a conversation never starts its CLI here: open it (a recorded
        // one comes straight from this computer's `chats.sqlite`). Resume only
        // when it cannot be opened, as before records existed.
        let opened = self
            .listed_runtime(&root_str, session_id)
            .map(|runtime_id| {
                self.request(AgentRequest::OpenSession(OpenSession {
                    root_path: root_str.clone(),
                    session_id: session_id.to_owned(),
                    runtime_id,
                    item_id: None,
                }))
            });
        let snapshot = match opened {
            Some(Ok(AgentResponse::Opened(SessionOpenResult::Opened(snapshot)))) => snapshot,
            _ => {
                let resp = self.request(AgentRequest::ResumeSession(ResumeSession {
                    root_path: root_str.clone(),
                    session_id: Some(session_id.to_owned()),
                    ..ResumeSession::default()
                }))?;
                match resp {
                    AgentResponse::Snapshot(snapshot) => snapshot,
                    AgentResponse::NoSnapshot => return Ok(Some(Vec::new())),
                    _ => {
                        return Err(SessionPortError::unavailable(
                            "Host Agent runtime returned unexpected resume-session response.",
                        ));
                    }
                }
            }
        };
        let projection = AgentProjection::project(&snapshot.display, None).map_err(|err| {
            SessionPortError::unavailable(format!(
                "Host Agent session snapshot failed projection: {err}"
            ))
        })?;
        let provider_id = snapshot
            .session
            .runtime_id
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                (!snapshot.session.provider.trim().is_empty())
                    .then(|| snapshot.session.provider.clone())
            });
        let real_session_id = snapshot.session.id.clone();
        let control = snapshot.control.clone();
        let mut runs = project_projection_to_durable_runs(
            &real_session_id,
            provider_id.as_deref(),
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
            Some(existing) => existing,
            None => self.bind_snapshot(folder_id, &real_session_id, &root_str, snapshot)?,
        };
        {
            let mut run_map = self.dispatcher.bindings.lock().unwrap();
            let turn_to_host: HashMap<String, String> = run_map
                .iter()
                .filter(|(_, b)| b.subscription_id == bound.subscription_id)
                .map(|(host_id, b)| (b.turn_id.clone(), host_id.clone()))
                .collect();
            for run in &mut runs {
                if let Some(outcome) = confirmed_outcome(&control, &run.id) {
                    run.state = outcome;
                } else if control.execution.active_turn_id.as_deref() == Some(&run.id) && run.state.is_terminal() {
                    run.state = DurableRunState::Running;
                }
                if let Some(host_id) = turn_to_host.get(&run.id) {
                    run.id = host_id.clone();
                } else if run.state.is_active() {
                    run_map.entry(run.id.clone()).or_insert_with(|| BoundRun {
                        root_path: bound.root_path.clone(),
                        agent_session_id: bound.agent_session_id.clone(),
                        subscription_id: bound.subscription_id.clone(),
                        turn_id: run.id.clone(),
                    });
                }
            }
        }
        Ok(Some(runs))
    }

    fn start_resolve_question(
        &self,
        root_path: &Path,
        run_id: &str,
        request_id: &str,
        answers: Vec<Vec<String>>,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        self.start_resolve_question_with_rejection(
            root_path, run_id, request_id, answers, false, sink,
        )
    }

    fn start_resolve_question_with_rejection(
        &self,
        _root_path: &Path,
        run_id: &str,
        request_id: &str,
        answers: Vec<Vec<String>>,
        rejected: bool,
        sink: HostRunSink,
    ) -> Result<HostExecutionMode, SessionPortError> {
        let Some(bound) = self.dispatcher.bindings.lock().unwrap().get(run_id).cloned() else {
            return Ok(HostExecutionMode::Completed);
        };
        self.dispatcher
            .resume_after_approval(&bound.subscription_id, run_id, &bound.turn_id, sink);
        self.request(AgentRequest::ResolveQuestion(ResolveQuestion {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            turn_id: bound.turn_id.clone(),
            request_id: request_id.to_owned(),
            command_id: None,
            preconditions: Default::default(),
            answers: (!rejected).then_some(answers),
            rejected: Some(rejected),
        }))?;
        Ok(HostExecutionMode::Streaming)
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
                    "Host Agent runtime returned unexpected fork-session response.",
                ));
            }
            Err(err) => {
                return Err(SessionPortError::unavailable(format!(
                    "Host Agent runtime returned unexpected fork-session snapshot: {err}"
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
        self.dispatcher.bindings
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
                "Host Agent runtime returned unexpected stage-references response.",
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
                !tokens.iter().any(|t| {
                    t == id || r.token.as_deref() == Some(t.as_str())
                })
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
                "Host Agent runtime returned unexpected resolve-workspace-references response.",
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
            connections.push(HostModelConnectionInfo {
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
            connections.push(HostModelConnectionInfo {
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
        let managed = HostManagedComputeInfo {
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

/// Projects a full `po-agent` [`AgentProjection`] snapshot (including turns
/// initiated locally on Machine A) into chronological Channel 1 [`DurableRun`]s.
pub fn project_projection_to_durable_runs(
    session_id: &str,
    provider_id: Option<&str>,
    updated_at: &str,
    last_sequence: i64,
    projection: &AgentProjection,
) -> Vec<DurableRun> {
    let mut runs = Vec::with_capacity(projection.turns.len());
    for turn in &projection.turns {
        let turn_id = turn.id.as_str();
        let prompt = projection
            .messages
            .iter()
            .find(|m| m.role == "user" && m.turn_id.as_deref() == Some(turn_id))
            .map(|m| m.text.clone())
            .unwrap_or_default();
        let assistant_text = projection
            .messages
            .iter()
            .rev()
            .find(|m| m.role == "assistant" && m.turn_id.as_deref() == Some(turn_id))
            .map(|m| m.text.clone())
            .unwrap_or_default();
        let mut tools: Vec<DurableToolCall> = projection
            .activities
            .iter()
            .filter(|a| a.turn_id.as_deref() == Some(turn_id))
            .map(|a| DurableToolCall {
                call_id: a.item_id.clone().unwrap_or_else(|| a.id.clone()),
                name: a.label.clone(),
                input: serde_json::to_value(&a.detail).unwrap_or(Value::Null),
                state: match a.status.as_str() {
                    "running" => "executing".into(),
                    "failed" => "failed".into(),
                    "cancelled" => "rejected".into(),
                    _ => "completed".into(),
                },
                output_text: a.output.clone(),
                media: a.media.clone(),
                is_error: a.status == "failed",
            })
            .collect();
        let mut has_pending_approval = false;
        for approval in projection
            .approvals
            .iter()
            .filter(|a| a.turn_id.as_str() == turn_id)
        {
            has_pending_approval = true;
            if let Some(existing) = tools.iter_mut().find(|t| t.call_id == approval.request_id) {
                existing.state = "waiting".into();
            } else {
                tools.push(DurableToolCall {
                    call_id: approval.request_id.clone(),
                    name: approval.title.clone(),
                    input: serde_json::json!({
                        "command": approval.command,
                        "path": approval.grant_root,
                    }),
                    state: "waiting".into(),
                    output_text: String::new(),
                    media: Vec::new(),
                    is_error: false,
                });
            }
        }
        let questions = projection
            .questions
            .iter()
            .filter(|q| q.turn_id.as_str() == turn_id)
            .map(|q| (**q).clone())
            .collect::<Vec<_>>();
        let is_running =
            projection.running_turn_id.as_deref() == Some(turn_id) || turn.status == "running";
        let state = if has_pending_approval {
            DurableRunState::WaitingApproval
        } else if !questions.is_empty() || is_running {
            DurableRunState::Running
        } else {
            match turn.status.as_str() {
                "interrupted" | "cancelled" | "canceled" => DurableRunState::Stopped,
                "failed" => DurableRunState::Failed,
                "outcome-unknown" => DurableRunState::OutcomeUnknown,
                _ => DurableRunState::Succeeded,
            }
        };
        runs.push(DurableRun {
            id: turn.id.clone(),
            session_id: session_id.to_owned(),
            request_id: String::new(),
            provider_id: provider_id.map(str::to_owned),
            prompt,
            state,
            sequence: last_sequence.max(0) as u64,
            assistant_text,
            tools,
            questions,
            created_at: updated_at.to_owned(),
            updated_at: updated_at.to_owned(),
            ..DurableRun::default()
        });
    }
    runs
}

/// An engine failure as Channel 1 says it. An Agent that is not signed in on
/// this computer is `Unauthorized` (not retryable: someone signs it in here
/// first), so the asking computer can offer the sign-in; anything else is a
/// retryable `Unavailable`.
pub fn engine_failure(failure: OperationFailure) -> SessionPortError {
    match failure.code.as_str() {
        "AUTHENTICATION_REQUIRED" | "AUTHENTICATION_EXPIRED" | "AUTH_REQUIRED" | "AUTH_EXPIRED" => {
            SessionPortError::new(SessionPortErrorCode::Unauthorized, failure.message, false)
        }
        _ => SessionPortError::unavailable(failure.message),
    }
}

/// Every runtime the Host can run, each with its own models and modes: the
/// selected one's from `inspection`, any other's from `inspect` (its own
/// inspection). One whose own inspection says it cannot run here (not
/// signed in on this computer, or not runnable) is left out.
pub fn providers_from_inspection(
    inspection: &RuntimeInspection,
    mut inspect: impl FnMut(&str) -> Option<RuntimeInspection>,
) -> Vec<ProviderCapability> {
    let lists = |inspection: &RuntimeInspection| {
        let model_infos: Vec<ProviderModelInfo> = inspection
            .models
            .iter()
            .map(ProviderModelInfo::from_runtime_model)
            .collect();
        let modes: Vec<String> = inspection
            .modes
            .as_ref()
            .map(|list| list.iter().map(|m| m.id.clone()).collect())
            .unwrap_or_default();
        (model_infos, modes)
    };
    let selected = inspection
        .selected_runtime_id
        .clone()
        .or_else(|| inspection.runtime.as_ref().map(|rt| rt.id.clone()));
    if let Some(catalog) = &inspection.runtimes {
        return catalog
            .iter()
            .filter(|entry| entry.readiness.selectable.unwrap_or(true))
            .filter_map(|entry| {
                let id = entry.descriptor.id.clone();
                let (model_infos, modes) = if selected.as_deref() == Some(id.as_str()) {
                    lists(inspection)
                } else {
                    match inspect(&id) {
                        Some(own) if !runnable(&own) => return None,
                        Some(own) => lists(&own),
                        None => (Vec::new(), Vec::new()),
                    }
                };
                Some(ProviderCapability::from_catalog_with_models(
                    id,
                    entry.descriptor.display_name.clone(),
                    entry.descriptor.icon_key.clone(),
                    model_infos,
                    modes,
                ))
            })
            .collect();
    }
    let (model_infos, modes) = lists(inspection);
    inspection
        .runtime
        .as_ref()
        .map(|rt| {
            vec![ProviderCapability::from_catalog_with_models(
                rt.id.clone(),
                rt.display_name.clone(),
                rt.icon_key.clone(),
                model_infos,
                modes,
            )]
        })
        .unwrap_or_default()
}

/// A runtime's own inspection lets it run here: not refused for its
/// sign-in, nor otherwise unselectable.
fn runnable(inspection: &RuntimeInspection) -> bool {
    inspection.readiness.as_ref().is_none_or(|readiness| {
        readiness.selectable != Some(false)
            && !matches!(
                readiness.code.as_str(),
                "AUTHENTICATION_REQUIRED" | "AUTHENTICATION_EXPIRED"
            )
    })
}

/// Projects `po-agent`'s [`AgentProjection`] for a turn into Channel 1's
/// [`HostExecutionOutput`], preserving tool [`ActivityMedia`] and pending approvals.
#[cfg(test)]
pub fn project_to_host_output(
    projection: &AgentProjection,
    turn_id: Option<&str>,
) -> HostExecutionOutput {
    let matches_turn = |tid: Option<&str>| match turn_id {
        Some(expected) => tid == Some(expected),
        None => true,
    };
    let assistant_text = projection
        .messages
        .iter()
        .rev()
        .find(|m| m.role == "assistant" && matches_turn(m.turn_id.as_deref()))
        .map(|m| m.text.clone())
        .unwrap_or_default();
    let mut tools: Vec<DurableToolCall> = projection
        .activities
        .iter()
        .filter(|a| matches_turn(a.turn_id.as_deref()))
        .map(|a| DurableToolCall {
            call_id: a.item_id.clone().unwrap_or_else(|| a.id.clone()),
            name: a.label.clone(),
            input: serde_json::to_value(&a.detail).unwrap_or(Value::Null),
            state: match a.status.as_str() {
                "running" => "executing".into(),
                "failed" => "failed".into(),
                "cancelled" => "rejected".into(),
                _ => "completed".into(),
            },
            output_text: a.output.clone(),
            media: a.media.clone(),
            is_error: a.status == "failed",
        })
        .collect();
    let pending_approval = projection
        .approvals
        .iter()
        .find(|a| matches_turn(Some(a.turn_id.as_str())));
    if let Some(approval) = pending_approval {
        if let Some(existing) = tools.iter_mut().find(|t| t.call_id == approval.request_id) {
            existing.state = "waiting".into();
        } else {
            tools.push(DurableToolCall {
                call_id: approval.request_id.clone(),
                name: approval.title.clone(),
                input: serde_json::json!({
                    "command": approval.command,
                    "path": approval.grant_root,
                }),
                state: "waiting".into(),
                output_text: String::new(),
                media: Vec::new(),
                is_error: false,
            });
        }
    }
    let terminal = projection
        .presentation
        .as_ref()
        .map(|p| p.terminal_state.as_str());
    let state = if pending_approval.is_some() {
        DurableRunState::WaitingApproval
    } else {
        match terminal {
            Some("interrupted") => DurableRunState::Stopped,
            Some("failed") => DurableRunState::Failed,
            _ => DurableRunState::Succeeded,
        }
    };
    HostExecutionOutput {
        assistant_text,
        tools,
        state,
        error_code: (state == DurableRunState::Failed).then(|| "host_runtime_failed".into()),
    }
}

/// Composition-root factory constructing a standalone [`HostAgentExecutor`] for
/// `--puppyone-host` (retained for Phase 3; unused in Phase 1).
#[allow(dead_code)]
pub fn build_runtime_host_agent_executor(
    user_data_path: PathBuf,
    app_version: String,
) -> Arc<dyn HostAgentExecutor> {
    let driver = Arc::new(AgentHostRuntimeDriver::new(user_data_path, app_version));
    Arc::new(RuntimeHostAgentExecutor::new(driver))
}

/// Phase 1 Window-process factory constructing a [`HostAgentExecutor`] backed
/// by the Window process's single shared [`AgentHostHandle`].
pub fn build_window_host_agent_executor(handle: AgentHostHandle) -> Arc<dyn HostAgentExecutor> {
    build_window_host_agent_executor_with_models(handle, None)
}

/// Host-process factory constructing a [`HostAgentExecutor`] backed by the
/// shared [`AgentHostHandle`] and [`ModelConnectionService`].
pub fn build_window_host_agent_executor_with_models(
    handle: AgentHostHandle,
    model_connections: Option<Arc<ModelConnectionService>>,
) -> Arc<dyn HostAgentExecutor> {
    build_remote_host_agent_executor_with_models(handle, model_connections, RemoteTurns::Guest)
}

/// Who turns arriving over Channel 1 (from another computer or the Cloud)
/// run as on this Host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteTurns {
    /// A person's computer: another computer is a guest, sandboxed to the
    /// shared folder (the in-process Built-in Agent refuses it).
    Guest,
    /// A cloud computer: only its owner reaches it, so turns run as the
    /// owner's, Built-in Agent included.
    Owner,
}

/// Channel 1 executor backed by the shared [`AgentHostHandle`] and
/// [`ModelConnectionService`], running remote turns as `turns` says.
pub fn build_remote_host_agent_executor_with_models(
    handle: AgentHostHandle,
    model_connections: Option<Arc<ModelConnectionService>>,
    turns: RemoteTurns,
) -> Arc<dyn HostAgentExecutor> {
    let driver = Arc::new(match turns {
        RemoteTurns::Guest => {
            AgentHostRuntimeDriver::with_handle_and_models(handle, model_connections)
        }
        RemoteTurns::Owner => {
            AgentHostRuntimeDriver::with_owner_handle_and_models(handle, model_connections)
        }
    });
    Arc::new(RuntimeHostAgentExecutor::new(driver))
}

/// Local-computer Channel 1 executor backed by the shared [`AgentHostHandle`]
/// and [`ModelConnectionService`], running under [`LOCAL_HOST_PRINCIPAL_WINDOW`]
/// and permitting any canonical existing local directory.
pub fn build_local_host_agent_executor_with_models(
    handle: AgentHostHandle,
    model_connections: Option<Arc<ModelConnectionService>>,
) -> Arc<dyn HostAgentExecutor> {
    let driver = Arc::new(AgentHostRuntimeDriver::with_local_handle_and_models(
        handle,
        model_connections,
    ));
    Arc::new(RuntimeHostAgentExecutor::new_local(driver))
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::agent::contract::display_types::AgentDisplay;
    use crate::agent::contract::dto::ActivityMedia;
    use crate::agent::contract::session_port::{
        AgentSessionPort, AttachmentKind, InlineAttachment, InputPart, RunSource,
        SessionControlAction, SessionPortErrorCode, SubmitTurn,
    };
    use crate::workspace::hosts::remote::Hosts;
    use crate::workspace::hosts::testing::{FOLDER, fake_with_agent_executor};
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct MockDriver {
        seen_roots: Mutex<Vec<PathBuf>>,
        seen_images: Mutex<Vec<usize>>,
        require_approval: AtomicBool,
        stopped_runs: Mutex<Vec<String>>,
    }

    impl MockDriver {
        fn new(require_approval: bool) -> Self {
            Self {
                seen_roots: Mutex::default(),
                seen_images: Mutex::default(),
                require_approval: AtomicBool::new(require_approval),
                stopped_runs: Mutex::default(),
            }
        }
    }

    impl HostRuntimeDriver for MockDriver {
        fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError> {
            Ok(vec![
                ProviderCapability {
                    id: "puppyone-agent".into(),
                    display_name: "PuppyOne Agent".into(),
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
            ])
        }

        fn run_turn(
            &self,
            root_path: &Path,
            ctx: &HostExecutionContext,
        ) -> Result<HostExecutionOutput, SessionPortError> {
            self.seen_roots
                .lock()
                .unwrap()
                .push(root_path.to_path_buf());
            let imgs = ctx.turn.image_attachments().len();
            self.seen_images.lock().unwrap().push(imgs);
            if self.require_approval.load(Ordering::SeqCst) {
                return Ok(HostExecutionOutput {
                    assistant_text: String::new(),
                    tools: vec![DurableToolCall {
                        call_id: "call-approve-1".into(),
                        name: "bash".into(),
                        input: json!({ "command": "cargo check" }),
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
                assistant_text: format!(
                    "host-driver:{} (root={}, imgs={imgs})",
                    ctx.turn.prompt_text(),
                    root_path.file_name().unwrap().to_string_lossy()
                ),
                tools: vec![DurableToolCall {
                    call_id: "call-view-1".into(),
                    name: "view_image".into(),
                    input: json!({ "path": "diagram.png" }),
                    state: "completed".into(),
                    output_text: "Loaded diagram.png".into(),
                    media: vec![ActivityMedia {
                        mime_type: "image/png".into(),
                        data_base64: "iVBORw0KGgo=".into(),
                        alt: Some("Diagram".into()),
                    }],
                    is_error: false,
                }],
                state: DurableRunState::Succeeded,
                error_code: None,
            })
        }

        fn resolve_approval(
            &self,
            _root_path: &Path,
            _run_id: &str,
            call_id: &str,
            allow: bool,
        ) -> Result<Option<HostExecutionOutput>, SessionPortError> {
            Ok(Some(HostExecutionOutput {
                assistant_text: if allow {
                    "Approved and finished.".into()
                } else {
                    "Declined.".into()
                },
                tools: vec![DurableToolCall {
                    call_id: call_id.to_owned(),
                    name: "bash".into(),
                    input: json!({ "command": "cargo check" }),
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

        fn stop_run(&self, _root_path: &Path, run_id: &str, sink: HostRunSink) -> Result<(), SessionPortError> {
            self.stopped_runs.lock().unwrap().push(run_id.to_owned());
            sink.finish(DurableRunState::Stopped, None);
            Ok(())
        }
    }

    /// Each CLI the Host can run is offered with its own models (not the
    /// selected one's); one not signed in on this computer is not offered.
    #[test]
    fn each_runtime_is_offered_with_its_own_models() {
        let inspection = |value: serde_json::Value| -> RuntimeInspection {
            serde_json::from_value(value).unwrap()
        };
        let catalog = inspection(json!({
            "selectedRuntimeId": "codex",
            "runtimes": [
                {"descriptor": {"id": "codex", "displayName": "Codex"},
                 "readiness": {"provider": "codex", "status": "ready", "code": "READY", "message": ""}},
                {"descriptor": {"id": "claude", "displayName": "Claude Code"},
                 "readiness": {"provider": "claude", "status": "ready", "code": "READY", "message": ""}},
                {"descriptor": {"id": "github-copilot", "displayName": "GitHub Copilot"},
                 "readiness": {"provider": "github-copilot", "status": "ready", "code": "READY", "message": ""}},
                {"descriptor": {"id": "cursor", "displayName": "Cursor"},
                 "readiness": {"provider": "cursor", "status": "not-installed", "code": "RUNTIME_NOT_INSTALLED",
                               "message": "", "selectable": false}},
            ],
            "models": [{"id": "gpt-5.4", "model": "gpt-5.4"}],
        }));
        let mut asked = Vec::new();
        let offered = providers_from_inspection(&catalog, |id| {
            asked.push(id.to_owned());
            match id {
                "claude" => Some(inspection(json!({
                    "models": [{"id": "sonnet", "model": "sonnet"}, {"id": "opus", "model": "opus"}],
                }))),
                "github-copilot" => Some(inspection(json!({
                    "readiness": {"provider": "github-copilot", "status": "installed-not-authenticated",
                                  "code": "AUTHENTICATION_REQUIRED", "message": "", "selectable": false},
                }))),
                _ => None,
            }
        });
        assert_eq!(asked, ["claude", "github-copilot"]);
        let ids: Vec<&str> = offered.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["codex", "claude"]);
        assert_eq!(offered[0].models, ["gpt-5.4"]);
        assert_eq!(offered[1].models, ["sonnet", "opus"]);
    }

    #[test]
    fn an_agent_not_signed_in_here_is_unauthorized() {
        let failure = |code: &str| OperationFailure {
            code: code.into(),
            message: "Sign in to Codex, then try again.".into(),
            retryable: true,
            ..OperationFailure::default()
        };
        for code in [
            "AUTHENTICATION_REQUIRED",
            "AUTHENTICATION_EXPIRED",
            "AUTH_REQUIRED",
            "AUTH_EXPIRED",
        ] {
            let error = engine_failure(failure(code));
            assert_eq!(error.code, SessionPortErrorCode::Unauthorized, "{code}");
            assert!(!error.retryable, "{code}: someone signs in first");
            assert_eq!(error.message, "Sign in to Codex, then try again.");
        }
        let other = engine_failure(failure("RUNTIME_UNAVAILABLE"));
        assert_eq!(other.code, SessionPortErrorCode::Unavailable);
        assert!(other.retryable);
    }

    #[test]
    fn denies_execution_when_folder_root_is_missing_or_not_a_directory() {
        let driver = Arc::new(MockDriver::new(false));
        let executor = RuntimeHostAgentExecutor::new(driver.clone());
        let turn = SubmitTurn {
            request_id: "req-ungranted".into(),
            parts: vec![InputPart::Text {
                text: "hello".into(),
            }],
            ..SubmitTurn::default()
        };

        let missing = executor
            .execute(HostExecutionContext {
                folder_id: "f-1".into(),
                folder_root: None,
                run_id: "run-1".into(),
                session_id: "sess-1".into(),
                turn: turn.clone(),
            })
            .unwrap_err();
        assert_eq!(missing.code, SessionPortErrorCode::PermissionDenied);

        let file_temp = tempfile::NamedTempFile::new().unwrap();
        let not_dir = executor
            .execute(HostExecutionContext {
                folder_id: "f-1".into(),
                folder_root: Some(file_temp.path().to_path_buf()),
                run_id: "run-2".into(),
                session_id: "sess-1".into(),
                turn,
            })
            .unwrap_err();
        assert_eq!(not_dir.code, SessionPortErrorCode::PermissionDenied);
        assert!(driver.seen_roots.lock().unwrap().is_empty());
    }

    #[test]
    fn discovers_providers_and_executes_multimodal_turn_over_russh_with_host_resolved_root() {
        let temp = tempfile::tempdir().unwrap();
        let shared_root = temp.path().join("granted-repo");
        std::fs::create_dir_all(&shared_root).unwrap();
        let canonical = crate::platform::paths::canonical_user_path(&shared_root).unwrap();

        let driver = Arc::new(MockDriver::new(false));
        let executor = Arc::new(RuntimeHostAgentExecutor::new(driver.clone()));
        let cloud = fake_with_agent_executor(canonical.clone(), executor);
        let hosts = Hosts::new(cloud);
        let port = runtime()
            .block_on(hosts.agent_session(FOLDER))
            .map(po_client::features::session_ports::RemoteAgentSessionPort::new)
            .expect("Channel 1 port over real russh");

        let caps = port.capabilities();
        assert_eq!(caps.providers.len(), 2);
        assert_eq!(caps.providers[0].id, "puppyone-agent");

        let run = port
            .submit(SubmitTurn {
                request_id: "req-host-1".into(),
                provider_id: Some("puppyone-agent".into()),
                parts: vec![
                    InputPart::Text {
                        text: "Inspect diagram".into(),
                    },
                    InputPart::Attachment(InlineAttachment {
                        kind: AttachmentKind::Image,
                        name: "diagram.png".into(),
                        mime_type: "image/png".into(),
                        data_base64: "iVBORw0KGgo=".into(),
                    }),
                ],
                ..SubmitTurn::default()
            })
            .expect("multimodal turn over russh");

        assert_eq!(run.state, DurableRunState::Succeeded);
        assert!(run.assistant_text.contains("host-driver:Inspect diagram"));
        assert!(run.assistant_text.contains("root=granted-repo"));
        assert!(run.assistant_text.contains("imgs=1"));
        assert_eq!(run.tools.len(), 1);
        assert_eq!(run.tools[0].media.len(), 1);
        assert_eq!(driver.seen_roots.lock().unwrap().as_slice(), &[canonical]);
        assert_eq!(driver.seen_images.lock().unwrap().as_slice(), &[1]);
    }

    #[test]
    fn forwards_approval_resolution_and_stop_to_runtime_driver_over_russh() {
        let temp = tempfile::tempdir().unwrap();
        let canonical = crate::platform::paths::canonical_user_path(temp.path()).unwrap();

        let driver = Arc::new(MockDriver::new(true));
        let executor = Arc::new(RuntimeHostAgentExecutor::new(driver.clone()));
        let cloud = fake_with_agent_executor(canonical, executor);
        let hosts = Hosts::new(cloud);
        let port = runtime()
            .block_on(hosts.agent_session(FOLDER))
            .map(po_client::features::session_ports::RemoteAgentSessionPort::new)
            .expect("Channel 1 port over real russh");

        let waiting = port
            .submit(SubmitTurn {
                request_id: "req-approve-1".into(),
                parts: vec![InputPart::Text {
                    text: "Run cargo check".into(),
                }],
                ..SubmitTurn::default()
            })
            .expect("waiting approval run");
        assert_eq!(waiting.state, DurableRunState::WaitingApproval);

        let resumed = port
            .control(
                &waiting.id,
                SessionControlAction::ResolveApproval {
                    call_id: "call-approve-1".into(),
                    decision_id: "dec-1".into(),
                    allow: true,
                    decision: None,
                },
            )
            .expect("approval forwarded to runtime driver");
        assert_eq!(resumed.state, DurableRunState::Succeeded);
        assert_eq!(resumed.assistant_text, "Approved and finished.");

        let waiting2 = port
            .submit(SubmitTurn {
                request_id: "req-stop-1".into(),
                parts: vec![InputPart::Text {
                    text: "Another command".into(),
                }],
                ..SubmitTurn::default()
            })
            .expect("second waiting run");
        let stopped = port
            .control(&waiting2.id, SessionControlAction::Stop)
            .expect("stop forwarded");
        assert_eq!(stopped.state, DurableRunState::Stopped);
        assert_eq!(
            driver.stopped_runs.lock().unwrap().as_slice(),
            &[waiting2.id]
        );
    }

    #[test]
    fn maps_agent_projection_to_host_execution_output_preserving_media_and_approvals() {
        let display = AgentDisplay::from_value(&json!({
            "schemaVersion": 1,
            "sessionState": "active",
            "lastSequence": 5,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false },
            "missingRanges": [],
            "messages": [
                {
                    "id": "m-1",
                    "turnId": "t-1",
                    "itemId": null,
                    "role": "assistant",
                    "text": "Checked the screenshot.",
                    "streaming": false,
                    "terminalState": "completed",
                    "sequence": 4,
                    "updatedSequence": 4
                }
            ],
            "activities": [
                {
                    "id": "a-1",
                    "turnId": "t-1",
                    "itemId": "call-shot",
                    "kind": "tool",
                    "label": "browser_screenshot",
                    "status": "completed",
                    "detail": { "path": "out.png" },
                    "output": "Captured",
                    "media": [{ "mimeType": "image/png", "dataBase64": "iVBORw0KGgo=", "alt": "Shot" }],
                    "sequence": 2,
                    "updatedSequence": 2
                }
            ],
            "approvals": [],
            "questions": [],
            "turns": [],
            "parts": [],
            "rows": [],
            "connectionStatus": null,
            "runningTurnId": null,
            "terminalState": "completed",
            "usage": null,
            "presentation": {
                "phase": "ready",
                "terminalState": "completed",
                "pendingPrompt": null,
                "submitting": false,
                "stopping": false
            }
        }))
        .unwrap();
        let proj = AgentProjection::project(&display, None).unwrap();
        let out = project_to_host_output(&proj, Some("t-1"));
        assert_eq!(out.state, DurableRunState::Succeeded);
        assert_eq!(out.assistant_text, "Checked the screenshot.");
        assert_eq!(out.tools.len(), 1);
        assert_eq!(out.tools[0].call_id, "call-shot");
        assert_eq!(out.tools[0].media.len(), 1);
        assert_eq!(out.tools[0].media[0].mime_type, "image/png");
    }

    fn make_display(value: Value) -> AgentDisplay {
        AgentDisplay::from_value(&value).expect("valid test display")
    }

    fn make_snapshot(
        session_id: &str,
        stream_id: &str,
        revision: i64,
        display: AgentDisplay,
    ) -> SessionSnapshot {
        use crate::agent::contract::dto::{SessionControl, SessionCursor, SessionMetadata};
        SessionSnapshot {
            display,
            session: SessionMetadata {
                id: session_id.into(),
                instance_id: Some("inst-1".into()),
                ..Default::default()
            },
            runtime: None,
            account: None,
            providers: None,
            models: Vec::new(),
            modes: None,
            commands: None,
            capabilities: None,
            partial: false,
            first_available_sequence: 0,
            last_sequence: revision,
            cursor: SessionCursor {
                stream_id: stream_id.into(),
                revision,
            },
            control: SessionControl::default(),
            events: Vec::new(),
        }
    }


    #[test]
    fn lifecycle_queued_command_and_resync_keep_independent_sinks_and_core_outcomes() {
        use crate::agent::contract::display_state::create_empty_agent_display;
        use crate::workspace::hosts::agent_session::{HostAgentSessionService, protocol::{AgentSessionRequest as Request, AgentSessionResponse as Response}};
        struct Queued(Arc<SessionFrameDispatcher>);
        impl HostAgentExecutor for Queued {
            fn providers(&self) -> Vec<ProviderCapability> {vec![]}
            fn execute(&self, _: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {unreachable!()}
            fn start_turn(&self, ctx: HostExecutionContext, sink: HostRunSink) -> Result<HostExecutionMode, SessionPortError> {
                self.0.begin_run("sub", ctx.run_id.clone(),ctx.turn.request_id.clone(), sink)?;
                let receipt: Receipt = serde_json::from_value(match ctx.turn.request_id.as_str() {
                    "first" => json!({"commandId":"first","turnId":"a"}),
                    "second" => json!({"commandId":"second","turnId":"a","queued":true}),
                    _ => json!({"commandId":"uncertain","outcomeUnknown":true}),
                }).unwrap();
                self.0.accept_start("sub",&ctx.run_id,&receipt);
                if ctx.turn.request_id != "first" {
                    assert!(!self.0.bindings.lock().unwrap().contains_key(&ctx.run_id));
                }
                Ok(HostExecutionMode::Streaming)
            }
        }
        let dispatcher = Arc::new(SessionFrameDispatcher::new());
        let empty = create_empty_agent_display();
        let initial = make_snapshot("s","stream",0,empty.clone());
        dispatcher.register_subscription("r".into(),"s".into(),None,"sub".into(),&initial).unwrap();
        let service = HostAgentSessionService::new(Arc::new(Queued(dispatcher.clone())));
        for id in ["first","second","uncertain"] {
            service.handle("folder",Request::Submit {turn: SubmitTurn {
                request_id: id.into(),session_id:Some("s".into()),parts:vec![InputPart::Text{text:id.into()}],..Default::default()
            }}).unwrap();
        }
        let state = |id: &str| {
            let Response::Receipt {run:Some(run)} = service.handle("folder",Request::Receipt {request_id:id.into()}).unwrap() else {panic!()};
            run.state
        };
        let resync = |revision,commands:Value,results:Value| {
            let mut snap = make_snapshot("s","stream",revision,empty.clone());
            snap.control = serde_json::from_value(json!({
                "schemaVersion":1,"commands":commands,"terminalOutcomes":results,
                "terminalTurns":results.as_object().unwrap().keys().collect::<Vec<_>>()
            })).unwrap();
            dispatcher.resync_once("sub","r","s",&RecordingFeedControl::new(vec![snap]));
        };
        resync(1,json!([
            {"kind":"start","commandId":"second","status":"queued","targetTurnId":"a"},
            {"kind":"start","commandId":"uncertain","status":"outcome-unknown"}
        ]),json!({"a":"interrupted"}));
        assert_eq!(state("first"),DurableRunState::Stopped);
        assert_eq!(state("second"),DurableRunState::Queued);
        assert_eq!(state("uncertain"),DurableRunState::Running);
        resync(2,json!([{"kind":"start","commandId":"second","status":"accepted","targetTurnId":"b","wasQueued":true}]),json!({"a":"interrupted","b":"completed"}));
        assert_eq!(state("second"),DurableRunState::Succeeded);
        resync(3,json!([{"kind":"start","commandId":"uncertain","status":"accepted","targetTurnId":"c"}]),json!({"c":"failed"}));
        assert_eq!(state("uncertain"),DurableRunState::Failed);
        assert_eq!(state("first"),DurableRunState::Stopped);
    }

    struct RecordingFeedControl {
        acks: Mutex<Vec<FeedAck>>,
        resync_calls: Mutex<usize>,
        resync_queue: Mutex<std::collections::VecDeque<SessionSnapshot>>,
    }

    impl RecordingFeedControl {
        fn new(snapshots: Vec<SessionSnapshot>) -> Self {
            Self {
                acks: Mutex::default(),
                resync_calls: Mutex::new(0),
                resync_queue: Mutex::new(snapshots.into()),
            }
        }
    }

    impl FeedControl for RecordingFeedControl {
        fn acknowledge_feed(&self, ack: FeedAck) {
            self.acks.lock().unwrap().push(ack);
        }

        fn resync_once(
            &self,
            _root_path: &str,
            _session_id: &str,
        ) -> Result<Box<SessionSnapshot>, SessionPortError> {
            *self.resync_calls.lock().unwrap() += 1;
            self.resync_queue
                .lock()
                .unwrap()
                .pop_front()
                .map(Box::new)
                .ok_or_else(|| SessionPortError::unavailable("no queued resync snapshot"))
        }
    }

    struct DispatcherAttachExecutor {
        dispatcher: Arc<SessionFrameDispatcher>,
        subscription_id: String,
    }

    impl HostAgentExecutor for DispatcherAttachExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![ProviderCapability {
                id: "puppyone-agent".into(),
                display_name: "PuppyOne Agent".into(),
                ..Default::default()
            }]
        }

        fn execute(
            &self,
            _: HostExecutionContext,
        ) -> Result<HostExecutionOutput, SessionPortError> {
            unreachable!("uses start_turn")
        }

        fn start_turn(
            &self,
            ctx: HostExecutionContext,
            sink: HostRunSink,
        ) -> Result<HostExecutionMode, SessionPortError> {
            self.dispatcher
                .begin_run(&self.subscription_id, ctx.run_id.clone(),ctx.turn.request_id.clone(), sink)?;
            self.dispatcher
                .accept_start(&self.subscription_id, &ctx.run_id, &Receipt{turn_id:Some("turn-1".into()),..Default::default()});
            Ok(HostExecutionMode::Streaming)
        }

        fn start_resolve_approval(
            &self,
            _folder_id: &str,
            run_id: &str,
            _call_id: &str,
            _allow: bool,
            sink: HostRunSink,
        ) -> Result<HostExecutionMode, SessionPortError> {
            self.dispatcher
                .resume_after_approval(&self.subscription_id, run_id, "turn-1", sink);
            Ok(HostExecutionMode::Streaming)
        }
    }

    #[test]
    fn session_frame_dispatcher_streams_delta_patches_with_zero_resume_calls_and_acks_every_frame()
    {
        use crate::agent::contract::display_state::{
            create_agent_display_patch, create_empty_agent_display,
        };
        use crate::agent::contract::dto::{DisplayPatch, SessionControl, SessionMetadata};
        use crate::agent::contract::session_port::RunEventKind;
        use crate::workspace::hosts::agent_session::HostAgentSessionService;
        use crate::workspace::hosts::agent_session::protocol::{
            AgentSessionRequest, AgentSessionResponse,
        };

        let dispatcher = Arc::new(SessionFrameDispatcher::new());
        let d0 = create_empty_agent_display();
        let baseline = make_snapshot("agent-sess-1", "stream-A", 0, d0.clone());
        dispatcher
            .register_subscription(
                "/tmp/repo".into(),
                "agent-sess-1".into(),
                Some("inst-1".into()),
                "sub-1".into(),
                &baseline,
            )
            .expect("register baseline");

        let service = HostAgentSessionService::new(Arc::new(DispatcherAttachExecutor {
            dispatcher: dispatcher.clone(),
            subscription_id: "sub-1".into(),
        }));
        let AgentSessionResponse::Run { run } = service
            .handle(
                "folder-1",
                AgentSessionRequest::Submit {
                    turn: SubmitTurn {
                        request_id: "req-delta-1".into(),
                        provider_id: Some("puppyone-agent".into()),
                        parts: vec![InputPart::Text {
                            text: "Check build".into(),
                        }],
                        ..Default::default()
                    },
                },
            )
            .expect("non-blocking submit")
        else {
            panic!("expected Run");
        };
        assert_eq!(run.state, DurableRunState::Running);
        assert_eq!(run.sequence, 0);

        let control = RecordingFeedControl::new(Vec::new());
        let session_meta = || {
            Box::new(SessionMetadata {
                id: "agent-sess-1".into(),
                instance_id: Some("inst-1".into()),
                ..Default::default()
            })
        };

        // Delta 1 (rev 0 -> 1): streaming assistant prefix "Checking "
        let d1 = make_display(json!({
            "schemaVersion": 1, "sessionState": "active", "lastSequence": 1,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false }, "missingRanges": [],
            "messages": [{
                "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
                "text": "Checking ", "streaming": true, "terminalState": null,
                "sequence": 1, "updatedSequence": 1
            }],
            "activities": [], "approvals": [], "questions": [],
            "turns": [{ "id": "turn-1", "status": "running", "startedAtSequence": 1, "completedAtSequence": null, "partIds": ["m-1"] }],
            "parts": [], "rows": [], "connectionStatus": null,
            "runningTurnId": "turn-1", "terminalState": null, "usage": null,
            "presentation": { "phase": "running", "terminalState": "running", "pendingPrompt": null, "submitting": false, "stopping": false }
        }));
        dispatcher.handle_frame(
            SessionFrame::Delta {
                subscription_id: "sub-1".into(),
                stream_id: "stream-A".into(),
                base_revision: 0,
                revision: 1,
                control: Box::new(SessionControl::default()),
                display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(
                    &d0, &d1,
                )),
                session: session_meta(),
            },
            &control,
        );

        // Delta 2 (rev 1 -> 2): tool started + screenshot ActivityMedia + pending approval
        let d2 = make_display(json!({
            "schemaVersion": 1, "sessionState": "active", "lastSequence": 2,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false }, "missingRanges": [],
            "messages": [{
                "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
                "text": "Checking layout...", "streaming": true, "terminalState": null,
                "sequence": 1, "updatedSequence": 2
            }],
            "activities": [{
                "id": "a-1", "turnId": "turn-1", "itemId": "call-shot", "kind": "tool",
                "label": "browser_screenshot", "status": "running",
                "detail": { "path": "shot.png" }, "output": "",
                "media": [{ "mimeType": "image/png", "dataBase64": "iVBORw0KGgo=", "alt": "Preview" }],
                "sequence": 2, "updatedSequence": 2
            }],
            "approvals": [{
                "requestId": "call-shot", "turnId": "turn-1", "itemId": "call-shot",
                "kind": "command", "title": "browser_screenshot", "command": null,
                "cwd": null, "commandActions": [], "networkApprovalContext": null,
                "grantRoot": "shot.png", "policyChangeRequested": false, "reason": null,
                "availableDecisions": ["accept", "decline"], "sequence": 2
            }],
            "questions": [],
            "turns": [{ "id": "turn-1", "status": "running", "startedAtSequence": 1, "completedAtSequence": null, "partIds": ["m-1", "a-1"] }],
            "parts": [], "rows": [], "connectionStatus": null,
            "runningTurnId": "turn-1", "terminalState": null, "usage": null,
            "presentation": { "phase": "waiting", "terminalState": "running", "pendingPrompt": null, "submitting": false, "stopping": false }
        }));
        dispatcher.handle_frame(
            SessionFrame::Delta {
                subscription_id: "sub-1".into(),
                stream_id: "stream-A".into(),
                base_revision: 1,
                revision: 2,
                control: Box::new(SessionControl::default()),
                display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(
                    &d1, &d2,
                )),
                session: session_meta(),
            },
            &control,
        );

        let AgentSessionResponse::Events { events: mid_events } = service
            .handle(
                "folder-1",
                AgentSessionRequest::PollEvents {
                    run_id: run.id.clone(),
                    after_seq: 0,
                },
            )
            .expect("mid-stream events")
        else {
            panic!("expected Events");
        };
        assert!(
            mid_events.iter().any(
                |e| matches!(&e.kind, RunEventKind::TextDelta { delta } if delta == "Checking ")
            )
        );
        assert!(
            mid_events.iter().any(
                |e| matches!(&e.kind, RunEventKind::TextDelta { delta } if delta == "layout...")
            )
        );
        assert!(mid_events.iter().any(|e| matches!(
            &e.kind,
            RunEventKind::StateChanged {
                state: DurableRunState::WaitingApproval,
                ..
            }
        )));
        let mid_cursor = mid_events.last().unwrap().seq;

        // Approve & resume streaming (non-blocking).
        let AgentSessionResponse::Run { run: resumed_run } = service
            .handle(
                "folder-1",
                AgentSessionRequest::Control {
                    run_id: run.id.clone(),
                    action: SessionControlAction::ResolveApproval {
                        call_id: "call-shot".into(),
                        decision_id: "dec-1".into(),
                        allow: true,
                        decision: None,
                    },
                },
            )
            .expect("resolve approval")
        else {
            panic!("expected Run");
        };
        assert_eq!(resumed_run.state, DurableRunState::Running);

        // Delta 3 (rev 2 -> 3): approval cleared, tool completed with media, final text + completion.
        let d3 = make_display(json!({
            "schemaVersion": 1, "sessionState": "active", "lastSequence": 3,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false }, "missingRanges": [],
            "messages": [{
                "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
                "text": "Checking layout... Done!", "streaming": false, "terminalState": "completed",
                "sequence": 1, "updatedSequence": 3
            }],
            "activities": [{
                "id": "a-1", "turnId": "turn-1", "itemId": "call-shot", "kind": "tool",
                "label": "browser_screenshot", "status": "completed",
                "detail": { "path": "shot.png" }, "output": "Captured",
                "media": [{ "mimeType": "image/png", "dataBase64": "iVBORw0KGgo=", "alt": "Preview" }],
                "sequence": 2, "updatedSequence": 3
            }],
            "approvals": [], "questions": [],
            "turns": [{ "id": "turn-1", "status": "completed", "startedAtSequence": 1, "completedAtSequence": 3, "partIds": ["m-1", "a-1"] }],
            "parts": [], "rows": [], "connectionStatus": null,
            "runningTurnId": null, "terminalState": "completed", "usage": null,
            "presentation": { "phase": "ready", "terminalState": "completed", "pendingPrompt": null, "submitting": false, "stopping": false }
        }));
        dispatcher.handle_frame(
            SessionFrame::Delta {
                subscription_id: "sub-1".into(),
                stream_id: "stream-A".into(),
                base_revision: 2,
                revision: 3,
                control: Box::new(SessionControl {
                    terminal_outcomes: [("turn-1".into(), "completed".into())].into(),
                    ..Default::default()
                }),
                display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(
                    &d2, &d3,
                )),
                session: session_meta(),
            },
            &control,
        );

        let AgentSessionResponse::Events {
            events: tail_events,
        } = service
            .handle(
                "folder-1",
                AgentSessionRequest::PollEvents {
                    run_id: run.id.clone(),
                    after_seq: mid_cursor,
                },
            )
            .expect("tail events")
        else {
            panic!("expected Events");
        };
        assert!(tail_events.iter().any(|e| matches!(
            &e.kind,
            RunEventKind::ToolCompleted { tool } if tool.media.len() == 1 && tool.media[0].mime_type == "image/png"
        )));
        assert!(
            tail_events
                .iter()
                .any(|e| matches!(&e.kind, RunEventKind::TextDelta { delta } if delta == " Done!"))
        );
        assert!(matches!(
            tail_events.last().map(|e| &e.kind),
            Some(RunEventKind::Terminal { run }) if run.state == DurableRunState::Succeeded && run.assistant_text == "Checking layout... Done!"
        ));

        // CRITICAL INVARIANT: ZERO ResumeSession calls on the hot path, and every Delta acknowledged!
        assert_eq!(*control.resync_calls.lock().unwrap(), 0);
        let ack_revs: Vec<i64> = control
            .acks
            .lock()
            .unwrap()
            .iter()
            .map(|a| a.revision)
            .collect();
        assert_eq!(ack_revs, vec![1, 2, 3]);
    }

    #[test]
    fn session_frame_dispatcher_recovers_with_one_shot_resync_on_gap_or_resync_required() {
        use crate::agent::contract::display_state::{
            create_agent_display_patch, create_empty_agent_display,
        };
        use crate::agent::contract::dto::{DisplayPatch, SessionControl, SessionMetadata};
        use crate::agent::contract::session_port::RunEventKind;
        use crate::workspace::hosts::agent_session::HostAgentSessionService;
        use crate::workspace::hosts::agent_session::protocol::{
            AgentSessionRequest, AgentSessionResponse,
        };

        let dispatcher = Arc::new(SessionFrameDispatcher::new());
        let d0 = create_empty_agent_display();
        dispatcher
            .register_subscription(
                "/tmp/repo".into(),
                "agent-sess-gap".into(),
                Some("inst-1".into()),
                "sub-gap".into(),
                &make_snapshot("agent-sess-gap", "stream-1", 0, d0.clone()),
            )
            .expect("register baseline");

        let service = HostAgentSessionService::new(Arc::new(DispatcherAttachExecutor {
            dispatcher: dispatcher.clone(),
            subscription_id: "sub-gap".into(),
        }));
        let AgentSessionResponse::Run { run } = service
            .handle(
                "folder-1",
                AgentSessionRequest::Submit {
                    turn: SubmitTurn {
                        request_id: "req-gap-1".into(),
                        provider_id: Some("puppyone-agent".into()),
                        parts: vec![InputPart::Text { text: "Go".into() }],
                        ..Default::default()
                    },
                },
            )
            .expect("submit")
        else {
            panic!("expected Run");
        };

        let d_resync1 = make_display(json!({
            "schemaVersion": 1, "sessionState": "active", "lastSequence": 5,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false }, "missingRanges": [],
            "messages": [{
                "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
                "text": "Recovered ", "streaming": true, "terminalState": null,
                "sequence": 1, "updatedSequence": 5
            }],
            "activities": [], "approvals": [], "questions": [],
            "turns": [{ "id": "turn-1", "status": "running", "startedAtSequence": 1, "completedAtSequence": null, "partIds": ["m-1"] }],
            "parts": [], "rows": [], "connectionStatus": null,
            "runningTurnId": "turn-1", "terminalState": null, "usage": null,
            "presentation": { "phase": "running", "terminalState": "running", "pendingPrompt": null, "submitting": false, "stopping": false }
        }));
        let d_cont = make_display(json!({
            "schemaVersion": 1, "sessionState": "active", "lastSequence": 6,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false }, "missingRanges": [],
            "messages": [{
                "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
                "text": "Recovered seamlessly", "streaming": true, "terminalState": null,
                "sequence": 1, "updatedSequence": 6
            }],
            "activities": [], "approvals": [], "questions": [],
            "turns": [{ "id": "turn-1", "status": "running", "startedAtSequence": 1, "completedAtSequence": null, "partIds": ["m-1"] }],
            "parts": [], "rows": [], "connectionStatus": null,
            "runningTurnId": "turn-1", "terminalState": null, "usage": null,
            "presentation": { "phase": "running", "terminalState": "running", "pendingPrompt": null, "submitting": false, "stopping": false }
        }));
        let d_final = make_display(json!({
            "schemaVersion": 1, "sessionState": "active", "lastSequence": 8,
            "history": { "coverage": "complete", "reason": null },
            "displayWindow": { "truncated": false }, "missingRanges": [],
            "messages": [{
                "id": "m-1", "turnId": "turn-1", "itemId": null, "role": "assistant",
                "text": "Recovered seamlessly!", "streaming": false, "terminalState": "completed",
                "sequence": 1, "updatedSequence": 8
            }],
            "activities": [], "approvals": [], "questions": [],
            "turns": [{ "id": "turn-1", "status": "completed", "startedAtSequence": 1, "completedAtSequence": 8, "partIds": ["m-1"] }],
            "parts": [], "rows": [], "connectionStatus": null,
            "runningTurnId": null, "terminalState": "completed", "usage": null,
            "presentation": { "phase": "ready", "terminalState": "completed", "pendingPrompt": null, "submitting": false, "stopping": false }
        }));

        let control = RecordingFeedControl::new(vec![
            make_snapshot("agent-sess-gap", "stream-1", 5, d_resync1.clone()),
            {
                let mut final_snapshot = make_snapshot("agent-sess-gap", "stream-2", 8, d_final.clone());
                final_snapshot.control.terminal_outcomes.insert("turn-1".into(),"completed".into());
                final_snapshot
            },
        ]);

        // 1. Revision gap (`base_revision: 4 != 0`) triggers ONE-SHOT resync to rev 5.
        dispatcher.handle_frame(
            SessionFrame::Delta {
                subscription_id: "sub-gap".into(),
                stream_id: "stream-1".into(),
                base_revision: 4,
                revision: 5,
                control: Box::new(SessionControl::default()),
                display_patch: DisplayPatch::from_validated_value(json!({})),
                session: Box::new(SessionMetadata {
                    id: "agent-sess-gap".into(),
                    ..Default::default()
                }),
            },
            &control,
        );
        assert_eq!(*control.resync_calls.lock().unwrap(), 1);

        // 2. Subsequent contiguous Delta (rev 5 -> 6) applies in-memory with ZERO extra resync!
        dispatcher.handle_frame(
            SessionFrame::Delta {
                subscription_id: "sub-gap".into(),
                stream_id: "stream-1".into(),
                base_revision: 5,
                revision: 6,
                control: Box::new(SessionControl::default()),
                display_patch: DisplayPatch::from_validated_value(create_agent_display_patch(
                    &d_resync1, &d_cont,
                )),
                session: Box::new(SessionMetadata {
                    id: "agent-sess-gap".into(),
                    ..Default::default()
                }),
            },
            &control,
        );
        assert_eq!(*control.resync_calls.lock().unwrap(), 1);

        // 3. Explicit `ResyncRequired` triggers ONE-SHOT resync to rev 8 (terminal).
        dispatcher.handle_frame(
            SessionFrame::ResyncRequired {
                subscription_id: "sub-gap".into(),
                stream_id: "stream-2".into(),
                revision: 8,
            },
            &control,
        );
        assert_eq!(*control.resync_calls.lock().unwrap(), 2);

        let AgentSessionResponse::Events { events } = service
            .handle(
                "folder-1",
                AgentSessionRequest::PollEvents {
                    run_id: run.id.clone(),
                    after_seq: 0,
                },
            )
            .expect("events")
        else {
            panic!("expected Events");
        };
        let deltas: Vec<&str> = events
            .iter()
            .filter_map(|e| match &e.kind {
                RunEventKind::TextDelta { delta } => Some(delta.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(deltas, vec!["Recovered ", "seamlessly", "!"]);
        assert!(matches!(
            events.last().map(|e| &e.kind),
            Some(RunEventKind::Terminal { run }) if run.state == DurableRunState::Succeeded && run.assistant_text == "Recovered seamlessly!"
        ));
    }

    #[test]
    fn runtime_host_agent_executor_streams_incremental_deltas_over_real_russh() {
        use crate::agent::contract::session_port::{RunEventKind, apply_run_event};

        struct StreamingDriver {
            seen_roots: Mutex<Vec<PathBuf>>,
        }

        impl HostRuntimeDriver for StreamingDriver {
            fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError> {
                Ok(vec![ProviderCapability {
                    id: "puppyone-agent".into(),
                    display_name: "PuppyOne Agent".into(),
                    ..Default::default()
                }])
            }

            fn run_turn(
                &self,
                _: &Path,
                _: &HostExecutionContext,
            ) -> Result<HostExecutionOutput, SessionPortError> {
                unreachable!("uses start_turn")
            }

            fn resolve_approval(
                &self,
                _: &Path,
                _: &str,
                _: &str,
                _: bool,
            ) -> Result<Option<HostExecutionOutput>, SessionPortError> {
                Ok(None)
            }

            fn start_turn(
                &self,
                root_path: &Path,
                _ctx: &HostExecutionContext,
                sink: HostRunSink,
            ) -> Result<HostExecutionMode, SessionPortError> {
                self.seen_roots
                    .lock()
                    .unwrap()
                    .push(root_path.to_path_buf());
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    sink.emit(RunEventKind::TextDelta {
                        delta: "Stream ".into(),
                    });
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    sink.emit(RunEventKind::TextDelta {
                        delta: "ready!".into(),
                    });
                    sink.finish(DurableRunState::Succeeded, None);
                });
                Ok(HostExecutionMode::Streaming)
            }

            fn stop_run(&self, _: &Path, _: &str, _: HostRunSink) -> Result<(), SessionPortError> {
                Ok(())
            }
        }

        let temp = tempfile::tempdir().unwrap();
        let canonical = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
        let driver = Arc::new(StreamingDriver {
            seen_roots: Mutex::default(),
        });
        let executor = Arc::new(RuntimeHostAgentExecutor::new(driver.clone()));
        let cloud = fake_with_agent_executor(canonical.clone(), executor);
        let hosts = Hosts::new(cloud);
        let port = runtime()
            .block_on(hosts.agent_session(FOLDER))
            .map(po_client::features::session_ports::RemoteAgentSessionPort::new)
            .expect("Channel 1 port");

        let mut replica = port
            .submit(SubmitTurn {
                request_id: "req-stream-russh-1".into(),
                provider_id: Some("puppyone-agent".into()),
                parts: vec![InputPart::Text {
                    text: "Stream test".into(),
                }],
                ..Default::default()
            })
            .expect("immediate submit");
        assert_eq!(replica.state, DurableRunState::Running);
        assert_eq!(replica.sequence, 0);

        let mut observed_chunks = Vec::new();
        while !replica.state.is_terminal() {
            let batch = port
                .poll_events(&replica.id, replica.sequence)
                .expect("long-poll events");
            for ev in &batch {
                if let RunEventKind::TextDelta { delta } = &ev.kind {
                    observed_chunks.push(delta.clone());
                }
                apply_run_event(&mut replica, ev);
            }
        }
        assert_eq!(observed_chunks, vec!["Stream ", "ready!"]);
        assert_eq!(replica.assistant_text, "Stream ready!");
        assert_eq!(replica.state, DurableRunState::Succeeded);
        assert_eq!(driver.seen_roots.lock().unwrap().as_slice(), &[canonical]);
    }

    /// Sends one turn over real russh to a Host whose Channel 1 executor is
    /// `turns`, with no window or root set up beforehand, until it ends.
    /// Answers how it ended, the shared folder, and the sandbox of the Agent
    /// that took the turn (the last one the engine started).
    fn remote_turn(turns: RemoteTurns) -> (DurableRunState, PathBuf, Option<PathBuf>) {
        use crate::agent::contract::session_port::apply_run_event;
        let temp = tempfile::tempdir().unwrap();
        let shared_root = temp.path().join("granted-repo");
        std::fs::create_dir_all(&shared_root).unwrap();
        let root = shared_root.canonicalize().unwrap();
        let sandboxes = Sandboxes::default();
        let host = start_observed_host(
            temp.path().join("records/chats.sqlite"),
            false,
            sandboxes.clone(),
        );
        let executor = build_remote_host_agent_executor_with_models(host.clone(), None, turns);
        let cloud = fake_with_agent_executor(root.clone(), executor);
        let hosts = Hosts::new(cloud);
        let port = runtime()
            .block_on(hosts.agent_session(FOLDER))
            .map(po_client::features::session_ports::RemoteAgentSessionPort::new)
            .expect("Channel 1 port over real russh");

        let mut run = port
            .submit(SubmitTurn {
                request_id: "req-remote-turn-1".into(),
                provider_id: Some("codex".into()),
                parts: vec![InputPart::Text {
                    text: "Hello from another computer".into(),
                }],
                ..SubmitTurn::default()
            })
            .expect("the turn is accepted");
        while !run.state.is_terminal() {
            for event in port.poll_events(&run.id, run.sequence).expect("events") {
                apply_run_event(&mut run, &event);
            }
        }
        runtime().block_on(host.shutdown());
        let sandbox = sandboxes
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("an Agent started");
        (run.state, root, sandbox)
    }

    /// Nothing besides the Host opens the shared folder for its engine: the
    /// folder the Host resolved from the active grant is enough for another
    /// computer's turn, which runs sandboxed to that folder.
    #[test]
    fn another_computers_turn_runs_sandboxed_in_the_shared_folder_with_no_window_open() {
        let (state, root, sandbox) = remote_turn(RemoteTurns::Guest);
        assert_eq!(state, DurableRunState::Succeeded);
        assert_eq!(sandbox, Some(root));
    }

    /// A cloud computer is its owner's alone: a turn the Cloud sends runs
    /// with the owner's access (no guest sandbox), so the in-process Built-in
    /// Agent may take it.
    #[test]
    fn a_cloud_computers_turn_runs_as_its_owner() {
        let (state, _root, sandbox) = remote_turn(RemoteTurns::Owner);
        assert_eq!(state, DurableRunState::Succeeded);
        assert_eq!(sandbox, None);
    }

    /// A host whose Agent service records conversations into `db_path`. With
    /// `resume_fails`, every native resume fails, so only the record can
    /// answer a read.
    fn start_recording_host(db_path: PathBuf, resume_fails: bool) -> AgentHostHandle {
        start_observed_host(db_path, resume_fails, Arc::default())
    }

    /// Each Agent the engine starts, by the folder it is sandboxed to (none
    /// when it runs with its owner's access).
    type Sandboxes = Arc<Mutex<Vec<Option<PathBuf>>>>;

    /// [`start_recording_host`] that also notes each Agent's sandbox in `sandboxes`.
    fn start_observed_host(
        db_path: PathBuf,
        resume_fails: bool,
        sandboxes: Sandboxes,
    ) -> AgentHostHandle {
        use crate::agent::application::agent_requests::AgentRequests;
        use crate::agent::application::tests::harness::{HarnessOptions, create_service_harness};
        use crate::agent::domain::agent_error::AgentError;
        use crate::agent::host::agent_host::{AgentHostServices, window_root_authorizer};
        use crate::agent::storage::chat_record_store::ChatRecordStore;
        AgentHostHandle::start(Box::new(move |roots| {
            let harness = create_service_harness(HarnessOptions {
                answer_turns: true,
                chat_records: Some(std::rc::Rc::new(ChatRecordStore::open(db_path))),
                resume_session_error: resume_fails
                    .then(|| AgentError::new("The native conversation is gone.")),
                on_adapter: Some(std::rc::Rc::new(move |adapter| {
                    sandboxes
                        .lock()
                        .unwrap()
                        .push(adapter.options.sandbox_folder_root.clone());
                })),
                ..HarnessOptions::default()
            });
            Ok(AgentHostServices {
                requests: AgentRequests {
                    agent_service: std::rc::Rc::new(harness.service.clone()),
                    local_agent_inventory: None,
                    authorize_workspace_root: window_root_authorizer(roots),
                    resolve_workspace_resource: None,
                    attachment_store: None,
                    pick_workspace_paths: None,
                },
                service: harness.service,
                attachment_store: None,
            })
        }))
        .expect("host")
    }

    /// Phase 3 of chat records (ADR-026): another computer reads a conversation
    /// from this computer's own `chats.sqlite`. The read starts no CLI here
    /// (every native resume fails on the restarted host), and the reading
    /// computer keeps no copy.
    #[test]
    fn another_computer_reads_a_conversation_from_this_computers_records_without_its_cli() {
        let temp = tempfile::tempdir().unwrap();
        let shared_root = temp.path().join("granted-repo");
        std::fs::create_dir_all(&shared_root).unwrap();
        let root = crate::platform::paths::canonical_user_path(&shared_root).unwrap();
        let root_str = root.to_string_lossy().into_owned();
        let db_path = temp.path().join("machine-a/agent-runtime/chats.sqlite");

        // On this computer (A), its own window records a conversation.
        let host = start_recording_host(db_path.clone(), false);
        host.open_window(1, Box::new(|_event: AgentEvent| {}));
        host.authorize_roots(1, [root_str.clone()]);
        let created = runtime()
            .block_on(host.request(
                1,
                AgentRequest::CreateSession(CreateSession {
                    root_path: root_str.clone(),
                    runtime_id: Some("codex".into()),
                    ..CreateSession::default()
                }),
            ))
            .expect("create");
        let AgentResponse::Snapshot(created) = created else {
            panic!("expected a snapshot");
        };
        let session_id = created.session.id.clone();
        runtime()
            .block_on(host.request(
                1,
                AgentRequest::StartTurn(StartTurn {
                    root_path: root_str.clone(),
                    session_id: session_id.clone(),
                    prompt: "Summarize the shared notes".into(),
                    ..StartTurn::default()
                }),
            ))
            .expect("turn");
        runtime().block_on(host.shutdown());

        // A restarts; its CLI can no longer resume anything. B connects.
        let host = start_recording_host(db_path.clone(), true);
        host.configure_remote_guest(HOST_VIRTUAL_WINDOW_ID, [root_str.clone()]);
        let executor = build_window_host_agent_executor(host.clone());
        let cloud = fake_with_agent_executor(root.clone(), executor);
        let hosts = Hosts::new(cloud);
        let port = runtime()
            .block_on(hosts.agent_session(FOLDER))
            .map(po_client::features::session_ports::RemoteAgentSessionPort::new)
            .expect("Channel 1 port over real russh");

        let listed = port.list_sessions(10).expect("list");
        assert!(
            listed
                .iter()
                .any(|s| s.id == session_id && s.title.is_some()),
            "B lists A's recorded conversation: {listed:?}"
        );
        let runs = port.get_runs(&session_id).expect("B reads the record");
        assert_eq!(runs.len(), 1, "one recorded turn: {runs:?}");
        assert!(runs[0].prompt.contains("Summarize the shared notes"));
        assert!(
            !runs[0].assistant_text.is_empty(),
            "the recorded answer comes back"
        );
        runtime().block_on(host.shutdown());

        // Only A keeps the record.
        let copies: Vec<PathBuf> = walk_files(temp.path())
            .into_iter()
            .filter(|p| p.file_name().is_some_and(|n| n == "chats.sqlite"))
            .collect();
        assert_eq!(copies, vec![db_path]);
    }

    fn walk_files(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk_files(&path));
            } else {
                out.push(path);
            }
        }
        out
    }

    #[test]
    fn providers_from_inspection_populates_per_model_reasoning_efforts_and_defaults() {
        let inspection = |value: serde_json::Value| -> RuntimeInspection {
            serde_json::from_value(value).unwrap()
        };
        let catalog = inspection(json!({
            "selectedRuntimeId": "codex",
            "runtimes": [
                {"descriptor": {"id": "codex", "displayName": "Codex"},
                 "readiness": {"provider": "codex", "status": "ready", "code": "READY", "message": ""}},
                {"descriptor": {"id": "claude", "displayName": "Claude Code"},
                 "readiness": {"provider": "claude", "status": "ready", "code": "READY", "message": ""}},
            ],
            "models": [
                {
                    "id": "gpt-5.4",
                    "model": "gpt-5.4",
                    "displayName": "GPT-5.4",
                    "isDefault": true,
                    "variants": ["low", "medium", "high"],
                    "defaultVariant": "medium"
                }
            ],
        }));
        let offered = providers_from_inspection(&catalog, |id| match id {
            "claude" => Some(inspection(json!({
                "models": [
                    {
                        "id": "opus",
                        "model": "opus",
                        "displayName": "Claude Opus",
                        "variants": ["low", "high"],
                        "defaultVariant": "high"
                    }
                ]
            }))),
            _ => None,
        });
        assert_eq!(offered.len(), 2);
        assert_eq!(offered[0].models, vec!["gpt-5.4"]);
        assert_eq!(offered[0].model_infos.len(), 1);
        assert_eq!(
            offered[0].efforts_for_model("gpt-5.4"),
            vec!["low", "medium", "high"]
        );
        assert_eq!(
            offered[0].default_effort_for_model("gpt-5.4").as_deref(),
            Some("medium")
        );
        assert_eq!(offered[1].efforts_for_model("opus"), vec!["low", "high"]);
        assert_eq!(
            offered[1].default_effort_for_model("opus").as_deref(),
            Some("high")
        );
    }

    #[test]
    fn runtime_host_agent_executor_v2_ops_enforce_folder_root_and_delegate_to_driver() {
        use crate::agent::contract::session_port::{
            BackgroundProcessInfo, BackgroundProcessOutput, BackgroundProcessState,
            ModelConnectionsRead, ProviderAccountStatus, StageReferenceInput,
        };

        let temp = tempfile::tempdir().unwrap();
        let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
        let driver = Arc::new(MockDriver::new(false));
        let executor = RuntimeHostAgentExecutor::new(driver);

        // Missing folder_root must be refused with PermissionDenied on folder-scoped v2 ops.
        assert_eq!(
            executor
                .fork_session(FOLDER, None, "s-1", None)
                .unwrap_err()
                .code,
            SessionPortErrorCode::PermissionDenied
        );
        assert_eq!(
            executor
                .archive_session(FOLDER, None, "s-1", true, false)
                .unwrap_err()
                .code,
            SessionPortErrorCode::PermissionDenied
        );
        assert_eq!(
            executor
                .delete_session(FOLDER, None, "s-1", false)
                .unwrap_err()
                .code,
            SessionPortErrorCode::PermissionDenied
        );
        assert_eq!(
            executor
                .compact_session(FOLDER, None, "s-1")
                .unwrap_err()
                .code,
            SessionPortErrorCode::PermissionDenied
        );
        assert_eq!(
            executor
                .stage_references(FOLDER, None, "ep-1", vec![StageReferenceInput::default()])
                .unwrap_err()
                .code,
            SessionPortErrorCode::PermissionDenied
        );
        assert_eq!(
            executor
                .resolve_workspace_references(FOLDER, None, vec!["README.md".into()])
                .unwrap_err()
                .code,
            SessionPortErrorCode::PermissionDenied
        );
        assert_eq!(
            executor
                .list_background_processes(FOLDER, None, None)
                .unwrap_err()
                .code,
            SessionPortErrorCode::PermissionDenied
        );

        // Valid folder root passes validation and delegates cleanly to default Ok(None).
        assert!(
            executor
                .fork_session(FOLDER, Some(&root), "s-1", None)
                .unwrap()
                .is_none()
        );
        assert!(
            executor
                .list_model_connections(FOLDER, Some(&root), false)
                .unwrap()
                .is_none()
        );
        assert!(
            executor
                .read_account(FOLDER, Some(&root), Some("codex"), false)
                .unwrap()
                .is_none()
        );
        let _: Option<Vec<BackgroundProcessInfo>> = executor
            .list_background_processes(FOLDER, Some(&root), None)
            .unwrap();
        let _: Option<BackgroundProcessOutput> = executor
            .read_background_process_output(FOLDER, Some(&root), "p-1", 0, 1024)
            .unwrap();
        let _: Option<BackgroundProcessInfo> = executor
            .stop_background_process(FOLDER, Some(&root), "p-1", false)
            .unwrap();
        let _ = (
            BackgroundProcessState::Running,
            ModelConnectionsRead::default(),
            ProviderAccountStatus::default(),
        );
    }

    #[test]
    fn agent_host_runtime_driver_v2_ops_work_end_to_end_over_channel1() {
        use crate::agent::contract::session_port::CHANNEL1_PROTOCOL_VERSION;
        use crate::platform::host_budget::{Budget, Exceeded, Role};
        use std::sync::atomic::AtomicBool;

        let temp = tempfile::tempdir().unwrap();
        let shared_root = temp.path().join("granted-repo");
        let other_root = temp.path().join("other-repo");
        std::fs::create_dir_all(&shared_root).unwrap();
        std::fs::create_dir_all(&other_root).unwrap();
        let root = crate::platform::paths::canonical_user_path(&shared_root).unwrap();
        let other_root = crate::platform::paths::canonical_user_path(&other_root).unwrap();
        let root_str = root.to_string_lossy().into_owned();
        let other_str = other_root.to_string_lossy().into_owned();
        let db_path = temp.path().join("host-data/chats.sqlite");

        // Create and record a session on the engine first.
        let host = start_recording_host(db_path.clone(), false);
        host.open_window(1, Box::new(|_event: AgentEvent| {}));
        host.authorize_roots(1, [root_str.clone()]);
        let created = runtime()
            .block_on(host.request(
                1,
                AgentRequest::CreateSession(CreateSession {
                    root_path: root_str.clone(),
                    runtime_id: Some("codex".into()),
                    ..CreateSession::default()
                }),
            ))
            .expect("create");
        let AgentResponse::Snapshot(created) = created else {
            panic!("expected snapshot");
        };
        let session_id = created.session.id.clone();
        runtime()
            .block_on(host.request(
                1,
                AgentRequest::StartTurn(StartTurn {
                    root_path: root_str.clone(),
                    session_id: session_id.clone(),
                    prompt: "Persist this session for archive/unarchive/delete".into(),
                    ..StartTurn::default()
                }),
            ))
            .expect("turn");
        runtime().block_on(host.shutdown());

        // Restart host with real ModelConnectionService wired into executor.
        let host = start_recording_host(db_path, true);
        host.configure_remote_guest(HOST_VIRTUAL_WINDOW_ID, [root_str.clone()]);
        let models = ModelConnectionService::new(temp.path().join("host-models"), None);
        let executor = build_window_host_agent_executor_with_models(host.clone(), Some(models));
        let cloud = fake_with_agent_executor(root.clone(), executor);
        let hosts = Hosts::new(cloud);
        let client = runtime()
            .block_on(hosts.agent_session(FOLDER))
            .expect("open Channel 1 client");

        // 1. Capabilities advertise protocol v2.
        let caps = runtime().block_on(client.capabilities()).expect("caps");
        assert_eq!(caps.protocol_version, CHANNEL1_PROTOCOL_VERSION);

        // 2. Archive -> hidden by default -> visible when include_archived=true -> Unarchive -> Delete.
        let archived = runtime()
            .block_on(client.archive_session(session_id.clone(), true, false))
            .expect("archive");
        assert!(archived);
        let active = runtime().block_on(client.list_sessions(20)).expect("active");
        assert!(!active.iter().any(|s| s.id == session_id));
        let all = runtime()
            .block_on(client.list_sessions_with_options(20, true))
            .expect("all");
        assert!(all.iter().any(|s| s.id == session_id && s.archived));

        let unarchived = runtime()
            .block_on(client.archive_session(session_id.clone(), false, false))
            .expect("unarchive");
        assert!(!unarchived);
        let restored = runtime()
            .block_on(client.list_sessions(20))
            .expect("restored");
        assert!(restored.iter().any(|s| s.id == session_id && !s.archived));

        let (deleted, _) = runtime()
            .block_on(client.delete_session(session_id.clone(), false))
            .expect("delete");
        assert!(deleted);
        let after_del = runtime()
            .block_on(client.list_sessions_with_options(20, true))
            .expect("after del");
        assert!(!after_del.iter().any(|s| s.id == session_id));

        // 3. Model connections read from real ModelConnectionService.
        let conn_read = runtime()
            .block_on(client.list_model_connections(false))
            .expect("model connections");
        assert!(!conn_read.managed.payments_enabled);

        // 4. Background process listing & stop strictly scoped to folder_root!
        let own_key = format!("test-own-{}", uuid::Uuid::new_v4());
        let other_key = format!("test-other-{}", uuid::Uuid::new_v4());
        let terminated = Arc::new(AtomicBool::new(false));
        let own_lease = Budget::global()
            .reserve(&own_key, "win-1", &root_str, "agent")
            .expect("reserve own");
        let term_flag = terminated.clone();
        own_lease.bind_process(std::process::id(), Role::Utility, move |reason| {
            if reason == Exceeded::Terminated {
                term_flag.store(true, Ordering::SeqCst);
            }
        });
        let _other_lease = Budget::global()
            .reserve(&other_key, "win-1", &other_str, "agent")
            .expect("reserve other");

        let procs = runtime()
            .block_on(client.list_background_processes(None))
            .expect("list bg procs");
        assert!(procs.iter().any(|p| p.id == own_key));
        assert!(
            !procs.iter().any(|p| p.id == other_key),
            "other folder's processes must NEVER leak across folder boundaries"
        );

        let err = runtime()
            .block_on(client.stop_background_process(other_key.clone(), false))
            .expect_err("cannot stop another folder's process");
        assert_eq!(err.code, SessionPortErrorCode::NotFound);

        let stopped = runtime()
            .block_on(client.stop_background_process(own_key.clone(), false))
            .expect("stop own process");
        assert_eq!(stopped.state, BackgroundProcessState::Stopping);
        assert!(terminated.load(Ordering::SeqCst));

        drop(own_lease);
        runtime().block_on(host.shutdown());
    }
}
