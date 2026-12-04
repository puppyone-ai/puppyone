//! Composition-root implementation of `po-workspace`'s [`HostAgentExecutor`]
//! backed by `po-agent`'s real [`AgentHostHandle`].
//!
//! Keeps the crate DAG strictly downward (`po-app` composes `po-agent` and
//! `po-workspace`; `po-workspace` never depends on `po-agent`).
//!
//! Security boundary:
//! - Every turn execution requires an authoritative `folder_root` resolved by
//!   `HostSsh` from the host's local `Folders` registry after checking
//!   `Capability::Agent`. Missing or non-directory roots are refused with
//!   `PermissionDenied`.
//! - Only canonicalized granted folder roots are authorized on the host's
//!   internal `AgentHostHandle`.
use crate::agent::contract::dto::{AgentProjection, DraftReference, RuntimeInspection};
use crate::agent::contract::protocol::{
    AgentEvent, AgentRequest, AgentResponse, ApprovalDecision, CreateSession, InterruptTurn,
    ResolveApproval, ResumeSession, RuntimeQuery, SessionTarget, StageFile, StageReferences,
    StartTurn,
};
use crate::agent::contract::session_port::{
    DurableRunState, DurableToolCall, ProviderCapability, SessionPortError,
};
use crate::agent::host::agent_host::{AgentHostHandle, AgentHostOptions};
use crate::workspace::hosts::agent_session::{
    HostAgentExecutor, HostExecutionContext, HostExecutionOutput,
};
use crate::workspace::hosts::remote::runtime;
use base64::Engine as _;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const HOST_VIRTUAL_WINDOW_ID: u64 = 0x504f_484f_5354;
const TURN_SETTLE_TIMEOUT: Duration = Duration::from_secs(300);
const POLL_WAIT_STEP: Duration = Duration::from_millis(80);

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
    fn stop_run(&self, root_path: &Path, run_id: &str) -> Result<(), SessionPortError>;
}

/// Host-side Channel 1 [`HostAgentExecutor`] wired at the composition root.
///
/// Enforces that every turn carries a host-resolved `folder_root` backed by an
/// existing directory before invoking [`HostRuntimeDriver`].
pub struct RuntimeHostAgentExecutor {
    driver: Arc<dyn HostRuntimeDriver>,
    run_roots: Mutex<HashMap<String, PathBuf>>,
}

impl RuntimeHostAgentExecutor {
    pub fn new(driver: Arc<dyn HostRuntimeDriver>) -> Self {
        Self {
            driver,
            run_roots: Mutex::default(),
        }
    }
}

impl HostAgentExecutor for RuntimeHostAgentExecutor {
    fn providers(&self) -> Vec<ProviderCapability> {
        self.driver.discover_providers().unwrap_or_default()
    }

    fn execute(&self, ctx: HostExecutionContext) -> Result<HostExecutionOutput, SessionPortError> {
        let Some(root) = ctx.folder_root.clone() else {
            return Err(SessionPortError::permission_denied(
                "Folder is not shared or lacks folder.agent capability.",
            ));
        };
        let canonical = std::fs::canonicalize(&root).map_err(|_| {
            SessionPortError::permission_denied("Shared folder root is unavailable on this host.")
        })?;
        if !canonical.is_dir() {
            return Err(SessionPortError::permission_denied(
                "Shared folder root is not a directory.",
            ));
        }
        self.run_roots
            .lock()
            .unwrap()
            .insert(ctx.run_id.clone(), canonical.clone());
        self.driver.run_turn(&canonical, &ctx)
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

    fn stop(&self, _folder_id: &str, run_id: &str) -> Result<(), SessionPortError> {
        let Some(root) = self.run_roots.lock().unwrap().get(run_id).cloned() else {
            return Ok(());
        };
        self.driver.stop_run(&root, run_id)
    }
}

#[derive(Clone, Debug)]
struct BoundSession {
    root_path: String,
    agent_session_id: String,
    instance_id: Option<String>,
}

#[derive(Clone, Debug)]
struct BoundRun {
    root_path: String,
    agent_session_id: String,
    turn_id: String,
}

/// Production [`HostRuntimeDriver`] lazily starting `po-agent`'s real
/// [`AgentHostHandle`] inside `--puppyone-host`.
pub struct AgentHostRuntimeDriver {
    user_data_path: PathBuf,
    app_version: String,
    handle: OnceLock<Result<AgentHostHandle, String>>,
    authorized_roots: Mutex<HashSet<String>>,
    sessions: Mutex<HashMap<(String, String), BoundSession>>,
    runs: Mutex<HashMap<String, BoundRun>>,
    frame_signal: Arc<(Mutex<u64>, Condvar)>,
}

impl AgentHostRuntimeDriver {
    pub fn new(user_data_path: PathBuf, app_version: String) -> Self {
        Self {
            user_data_path,
            app_version,
            handle: OnceLock::new(),
            authorized_roots: Mutex::default(),
            sessions: Mutex::default(),
            runs: Mutex::default(),
            frame_signal: Arc::new((Mutex::new(0), Condvar::new())),
        }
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
            let handle = AgentHostHandle::start_production(options).map_err(|e| e.to_string())?;
            let signal = self.frame_signal.clone();
            handle.open_window(
                HOST_VIRTUAL_WINDOW_ID,
                Box::new(move |event: AgentEvent| {
                    let AgentEvent::SessionFrame(_) = event;
                    let (lock, cvar) = &*signal;
                    let mut seq = lock.lock().unwrap();
                    *seq = seq.wrapping_add(1);
                    cvar.notify_all();
                }),
            );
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
        let reply = runtime().block_on(handle.request(HOST_VIRTUAL_WINDOW_ID, req));
        reply.map_err(|failure| SessionPortError::unavailable(failure.message))
    }

    fn ensure_root_authorized(&self, root_path: &Path) -> Result<String, SessionPortError> {
        let root_str = root_path.to_string_lossy().into_owned();
        let handle = self.handle()?;
        let mut set = self.authorized_roots.lock().unwrap();
        if set.insert(root_str.clone()) {
            handle.authorize_roots(HOST_VIRTUAL_WINDOW_ID, set.iter().cloned());
        }
        Ok(root_str)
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
        let resp = self.request(AgentRequest::CreateSession(CreateSession {
            root_path: root_str.to_owned(),
            runtime_id: ctx.turn.provider_id.clone(),
            model: ctx.turn.model_id.clone(),
            mode: ctx.turn.mode_id.clone(),
            ..CreateSession::default()
        }))?;
        let AgentResponse::Snapshot(snapshot) = resp else {
            return Err(SessionPortError::unavailable(
                "Host Agent runtime returned unexpected create-session response.",
            ));
        };
        let bound = BoundSession {
            root_path: root_str.to_owned(),
            agent_session_id: snapshot.session.id.clone(),
            instance_id: snapshot.session.instance_id.clone(),
        };
        let _ = self.request(AgentRequest::AttachSession(SessionTarget {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            instance_id: bound.instance_id.clone(),
        }));
        self.sessions.lock().unwrap().insert(key, bound.clone());
        Ok(bound)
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

    fn wait_for_turn_outcome(
        &self,
        root_str: &str,
        agent_session_id: &str,
        turn_id: Option<&str>,
    ) -> Result<HostExecutionOutput, SessionPortError> {
        let deadline = Instant::now() + TURN_SETTLE_TIMEOUT;
        loop {
            let resp = self.request(AgentRequest::ResumeSession(ResumeSession {
                root_path: root_str.to_owned(),
                session_id: Some(agent_session_id.to_owned()),
                ..ResumeSession::default()
            }))?;
            if let AgentResponse::Snapshot(snapshot) = resp
                && let Ok(projection) = AgentProjection::project(&snapshot.display, None)
            {
                let has_pending_approval = !projection.approvals.is_empty();
                let still_running = projection.running_turn_id.is_some();
                if has_pending_approval || !still_running {
                    return Ok(project_to_host_output(&projection, turn_id));
                }
            }
            if Instant::now() >= deadline {
                return Err(SessionPortError::outcome_unknown(
                    "Timed out waiting for host Agent turn to settle.",
                ));
            }
            let (lock, cvar) = &*self.frame_signal;
            let guard = lock.lock().unwrap();
            let _ = cvar.wait_timeout(guard, POLL_WAIT_STEP).unwrap();
        }
    }
}

impl HostRuntimeDriver for AgentHostRuntimeDriver {
    fn discover_providers(&self) -> Result<Vec<ProviderCapability>, SessionPortError> {
        let resp = self.request(AgentRequest::DiscoverRuntimes(RuntimeQuery::default()))?;
        let AgentResponse::Inspection(inspection) = resp else {
            return Ok(Vec::new());
        };
        Ok(providers_from_inspection(&inspection))
    }

    fn run_turn(
        &self,
        root_path: &Path,
        ctx: &HostExecutionContext,
    ) -> Result<HostExecutionOutput, SessionPortError> {
        let root_str = self.ensure_root_authorized(root_path)?;
        let bound = self.ensure_session(&ctx.folder_id, &ctx.session_id, &root_str, ctx)?;
        let (reference_epoch, references) = self.stage_inline_images(&root_str, ctx)?;
        let prompt = ctx.turn.prompt_text();
        let prompt = if prompt.trim().is_empty() && references.is_some() {
            "Inspect the attached image(s).".into()
        } else {
            prompt
        };
        let resp = self.request(AgentRequest::StartTurn(StartTurn {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            command_id: Some(ctx.turn.request_id.clone()),
            prompt,
            model: ctx.turn.model_id.clone(),
            mode: ctx.turn.mode_id.clone(),
            reference_epoch,
            references,
            ..StartTurn::default()
        }))?;
        let turn_id = match resp {
            AgentResponse::Receipt(receipt) => receipt.turn_id,
            _ => None,
        };
        if let Some(tid) = turn_id.clone() {
            self.runs.lock().unwrap().insert(
                ctx.run_id.clone(),
                BoundRun {
                    root_path: bound.root_path.clone(),
                    agent_session_id: bound.agent_session_id.clone(),
                    turn_id: tid,
                },
            );
        }
        self.wait_for_turn_outcome(&bound.root_path, &bound.agent_session_id, turn_id.as_deref())
    }

    fn resolve_approval(
        &self,
        _root_path: &Path,
        run_id: &str,
        call_id: &str,
        allow: bool,
    ) -> Result<Option<HostExecutionOutput>, SessionPortError> {
        let Some(bound) = self.runs.lock().unwrap().get(run_id).cloned() else {
            return Ok(None);
        };
        let decision = if allow {
            ApprovalDecision::Accept
        } else {
            ApprovalDecision::Decline
        };
        self.request(AgentRequest::ResolveApproval(ResolveApproval {
            root_path: bound.root_path.clone(),
            session_id: bound.agent_session_id.clone(),
            turn_id: bound.turn_id.clone(),
            request_id: call_id.to_owned(),
            command_id: None,
            preconditions: Default::default(),
            decision,
        }))?;
        let out = self.wait_for_turn_outcome(
            &bound.root_path,
            &bound.agent_session_id,
            Some(&bound.turn_id),
        )?;
        Ok(Some(out))
    }

    fn stop_run(&self, _root_path: &Path, run_id: &str) -> Result<(), SessionPortError> {
        let Some(bound) = self.runs.lock().unwrap().get(run_id).cloned() else {
            return Ok(());
        };
        let _ = self.request(AgentRequest::InterruptTurn(InterruptTurn {
            root_path: bound.root_path,
            session_id: bound.agent_session_id,
            turn_id: bound.turn_id,
            command_id: None,
            preconditions: Default::default(),
        }))?;
        Ok(())
    }
}

/// Converts a `po-agent` [`RuntimeInspection`] into Channel 1 [`ProviderCapability`] entries.
pub fn providers_from_inspection(inspection: &RuntimeInspection) -> Vec<ProviderCapability> {
    let models: Vec<String> = inspection.models.iter().map(|m| m.id.clone()).collect();
    let modes: Vec<String> = inspection
        .modes
        .as_ref()
        .map(|list| list.iter().map(|m| m.id.clone()).collect())
        .unwrap_or_default();
    if let Some(catalog) = &inspection.runtimes {
        return catalog
            .iter()
            .filter(|entry| entry.readiness.selectable.unwrap_or(true))
            .map(|entry| ProviderCapability {
                id: entry.descriptor.id.clone(),
                display_name: entry.descriptor.display_name.clone(),
                icon_key: entry.descriptor.icon_key.clone(),
                models: models.clone(),
                modes: modes.clone(),
            })
            .collect();
    }
    inspection
        .runtime
        .as_ref()
        .map(|rt| {
            vec![ProviderCapability {
                id: rt.id.clone(),
                display_name: rt.display_name.clone(),
                icon_key: rt.icon_key.clone(),
                models,
                modes,
            }]
        })
        .unwrap_or_default()
}

/// Projects `po-agent`'s [`AgentProjection`] for a turn into Channel 1's
/// [`HostExecutionOutput`], preserving tool [`ActivityMedia`] and pending approvals.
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

/// Composition-root factory constructing the real [`HostAgentExecutor`] for
/// `--puppyone-host`.
pub fn build_runtime_host_agent_executor(
    user_data_path: PathBuf,
    app_version: String,
) -> Arc<dyn HostAgentExecutor> {
    let driver = Arc::new(AgentHostRuntimeDriver::new(user_data_path, app_version));
    Arc::new(RuntimeHostAgentExecutor::new(driver))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::contract::display_types::AgentDisplay;
    use crate::agent::contract::dto::ActivityMedia;
    use crate::agent::contract::session_port::{
        AgentSessionPort, AttachmentKind, InlineAttachment, InputPart, SessionControlAction,
        SessionPortErrorCode, SubmitTurn,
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
                },
                ProviderCapability {
                    id: "codex".into(),
                    display_name: "Codex".into(),
                    icon_key: Some("codex".into()),
                    models: vec!["o3".into()],
                    modes: vec!["agent".into()],
                },
            ])
        }

        fn run_turn(
            &self,
            root_path: &Path,
            ctx: &HostExecutionContext,
        ) -> Result<HostExecutionOutput, SessionPortError> {
            self.seen_roots.lock().unwrap().push(root_path.to_path_buf());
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

        fn stop_run(&self, _root_path: &Path, run_id: &str) -> Result<(), SessionPortError> {
            self.stopped_runs.lock().unwrap().push(run_id.to_owned());
            Ok(())
        }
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
        let canonical = shared_root.canonicalize().unwrap();

        let driver = Arc::new(MockDriver::new(false));
        let executor = Arc::new(RuntimeHostAgentExecutor::new(driver.clone()));
        let cloud = fake_with_agent_executor(canonical.clone(), executor);
        let hosts = Hosts::new(cloud);
        let port = runtime()
            .block_on(hosts.agent_session_port(FOLDER))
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
        let canonical = temp.path().canonicalize().unwrap();

        let driver = Arc::new(MockDriver::new(true));
        let executor = Arc::new(RuntimeHostAgentExecutor::new(driver.clone()));
        let cloud = fake_with_agent_executor(canonical, executor);
        let hosts = Hosts::new(cloud);
        let port = runtime()
            .block_on(hosts.agent_session_port(FOLDER))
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
}
