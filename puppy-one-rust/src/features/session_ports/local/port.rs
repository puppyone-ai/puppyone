//! [`LocalHostSessionPort`]: the engine's session behind
//! [`AgentSessionPort`].
//!
//! The engine ([`AgentSessionController`]) belongs to the window's thread.
//! A call made on that thread reaches the engine at once, in process, the way
//! the chat calls it. A call from another thread queues as a job the window
//! thread runs, and one that needs the engine's answer waits for its job.
//! The window thread copies the engine's state into the port whenever it
//! changes.
use super::capabilities::derive_local_machine_capabilities;
use super::runs::RunLog;
use super::snapshot::{durable_runs, session_status, session_summary};
use super::{
    AgentFile, AgentFileSource, AgentSessionController, UiRuntime, create_agent_file_visual_preview,
};
use crate::agent::contract::dto::PromptMention;
use crate::agent::contract::protocol::{ApprovalDecision, StageFile};
use crate::agent::contract::session_port::{
    AgentSessionPort, CommandReply, DisplayRead, DraftOverride, DurableRun, DurableRunState,
    MachineCapabilities, RunEvent, SessionCommand, SessionCommandOutcome, SessionControlAction,
    SessionPortError, SessionStatus, SessionSummary, SnapshotDisplayFeed, SubmitTurn,
};
use crate::features::chat_session::QuestionResolution;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::thread::ThreadId;

/// One piece of work for the engine, run on the window's thread.
type Job = Box<dyn FnOnce(&Rc<Engine>) + Send>;
type Listener = Arc<dyn Fn() + Send + Sync>;
type Outcome = Result<SessionCommandOutcome, SessionPortError>;

thread_local! {
    /// The engines living on this thread, by their port's [`Shared`].
    static ENGINES: RefCell<HashMap<usize, std::rc::Weak<Engine>>> = RefCell::default();
}

/// The chat's session on this computer's Agent engine.
#[derive(Clone)]
pub struct LocalHostSessionPort {
    shared: Arc<Shared>,
}

/// What the port and the window thread share.
struct Shared {
    jobs: async_channel::Sender<Job>,
    engine_thread: ThreadId,
    workspace_root: String,
    latest: Mutex<Latest>,
    listeners: Mutex<Vec<(u64, Listener)>>,
    next_listener: AtomicU64,
    /// Turns sent through [`AgentSessionPort::submit`], as runs with their
    /// events.
    runs: Mutex<RunLog>,
    /// The engine's display, revision by revision.
    display: SnapshotDisplayFeed,
}

/// The engine's state at its last change.
#[derive(Default)]
struct Latest {
    status: SessionStatus,
    capabilities: MachineCapabilities,
    runs: Vec<DurableRun>,
    sessions: Vec<SessionSummary>,
}

/// The engine and what the window thread remembers about its draft.
struct Engine {
    controller: AgentSessionController,
    runtime: Rc<dyn UiRuntime>,
    shared: Weak<Shared>,
    /// The draft the chat sent last: an engine draft equal to it is the
    /// chat's own.
    sent_draft: RefCell<(String, Vec<PromptMention>)>,
    /// The engine's draft at the last change.
    seen_draft: RefCell<(String, Vec<PromptMention>)>,
    draft_override: RefCell<Option<DraftOverride>>,
    draft_revision: Cell<u64>,
    /// Object-URL previews as `data:` URLs, by object URL.
    previews: RefCell<HashMap<String, String>>,
    unsubscribe: RefCell<Option<Box<dyn FnOnce()>>>,
    /// The port's key in [`ENGINES`].
    key: usize,
}

impl Drop for Engine {
    fn drop(&mut self) {
        if let Some(unsubscribe) = self.unsubscribe.get_mut().take() {
            unsubscribe();
        }
        let key = self.key;
        let _ = ENGINES.try_with(|engines| engines.borrow_mut().remove(&key));
    }
}

impl Engine {
    /// Copies the engine's state into the port and wakes its listeners.
    fn publish(&self) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let state = self.controller.get_snapshot();
        let runs = {
            let mut log = shared.runs.lock().unwrap();
            log.observe(&state.projection, state.session_id());
            log.merge(durable_runs(&state), state.session_id())
        };
        let draft = (state.draft.clone(), state.draft_mentions.clone());
        if draft != *self.seen_draft.borrow() {
            if draft != *self.sent_draft.borrow() {
                let revision = self.draft_revision.get() + 1;
                self.draft_revision.set(revision);
                *self.draft_override.borrow_mut() = Some(DraftOverride {
                    revision,
                    text: draft.0.clone(),
                    mentions: draft.1.clone(),
                });
                *self.sent_draft.borrow_mut() = draft.clone();
            }
            *self.seen_draft.borrow_mut() = draft;
        }
        let previews = state
            .references
            .iter()
            .filter_map(|r| {
                let url = self.controller.get_reference_preview_url(&r.id)?;
                Some((r.id.clone(), self.portable_preview(url, r.mime.as_deref())))
            })
            .collect();
        shared.display.publish(&state.projection);
        let latest = Latest {
            capabilities: derive_local_machine_capabilities(&state),
            runs,
            sessions: session_summary(&state).into_iter().collect(),
            status: session_status(state, self.draft_override.borrow().clone(), previews),
        };
        *shared.latest.lock().unwrap() = latest;
        let listeners: Vec<Listener> = shared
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

    /// A preview the chat can load anywhere: an in-memory object URL of
    /// this window becomes a `data:` URL (once per URL); file paths stay.
    fn portable_preview(&self, url: String, mime: Option<&str>) -> String {
        if !url.starts_with("blob:") {
            return url;
        }
        if let Some(data) = self.previews.borrow().get(&url) {
            return data.clone();
        }
        let Some(bytes) = super::object_url_bytes(&url) else {
            return url;
        };
        use base64::Engine as _;
        let data = format!(
            "data:{};base64,{}",
            mime.unwrap_or("image/png"),
            base64::engine::general_purpose::STANDARD.encode(bytes.as_slice())
        );
        self.previews.borrow_mut().insert(url, data.clone());
        data
    }

    /// Writes the chat's draft into the engine.
    fn set_draft(&self, text: &str, mentions: &[PromptMention]) {
        *self.sent_draft.borrow_mut() = (text.to_owned(), mentions.to_vec());
        self.controller.set_draft_document(text, mentions);
    }

    /// Runs `future` on the window thread and hands its outcome to `reply`.
    fn answer(&self, reply: CommandReply, future: impl Future<Output = Outcome> + 'static) {
        self.runtime
            .spawn(Box::pin(async move { reply(future.await) }));
    }

    /// Carries out `command` and answers through `reply`.
    fn command(&self, command: SessionCommand, reply: CommandReply) {
        use SessionCommandOutcome::{Accepted, Added, Done};
        let failed =
            |e: crate::agent::agent_error::AgentError| SessionPortError::unavailable(e.message);
        let engine = &self.controller;
        match command {
            SessionCommand::Discover { refresh } => {
                let task = engine.retry_or_refresh(refresh);
                self.answer(
                    reply,
                    async move { task.await.map(|_| Done).map_err(failed) },
                );
            }
            SessionCommand::Prepare => {
                let task = engine.prepare_session();
                self.answer(reply, async move { Ok(Accepted(task.await)) });
            }
            SessionCommand::RefreshModelConnections => {
                let task = engine.refresh_model_connections();
                self.answer(reply, async move {
                    task.await;
                    Ok(Done)
                });
            }
            SessionCommand::StartModelConnection { model } => {
                let task = engine.start_new_model_connection(&model);
                self.answer(reply, async move {
                    task.await;
                    Ok(Done)
                });
            }
            SessionCommand::StageFiles { files } => {
                let task = engine.stage_external_files(files.into_iter().map(agent_file).collect());
                self.answer(reply, async move { task.await.map(Added).map_err(failed) });
            }
            SessionCommand::AddWorkspacePaths { paths } => {
                let previews = workspace_previews(&paths);
                let task = engine.add_workspace_paths(paths, previews);
                self.answer(reply, async move { task.await.map(Added).map_err(failed) });
            }
            SessionCommand::AddPathText { text } => {
                let task = engine.add_path_text_or_draft(&text);
                self.answer(
                    reply,
                    async move { task.await.map(Accepted).map_err(failed) },
                );
            }
            SessionCommand::RemoveReference { id } => {
                engine.remove_reference(&id);
                reply(Ok(Done));
            }
            SessionCommand::RetryReference { id } => {
                engine.retry_reference(&id);
                reply(Ok(Done));
            }
            SessionCommand::RetryDisplay => {
                let task = engine.retry_display_recovery();
                self.answer(reply, async move {
                    task.await;
                    Ok(Done)
                });
            }
            SessionCommand::PauseDisplay => {
                engine.pause_display_recovery();
                reply(Ok(Done));
            }
            SessionCommand::ContinueFromRecovery { turn_id, prompt } => {
                let task = engine.continue_from_recovery(&turn_id, &prompt);
                self.answer(
                    reply,
                    async move { task.await.map(Accepted).map_err(failed) },
                );
            }
            SessionCommand::ManageExecutions => match engine.manage_executions() {
                Some(task) => {
                    self.answer(
                        reply,
                        async move { task.await.map(|_| Done).map_err(failed) },
                    )
                }
                None => reply(Err(SessionPortError::unsupported(
                    "This computer's Agent host cannot manage executions.",
                ))),
            },
        }
    }
}

impl LocalHostSessionPort {
    /// Puts `controller`'s session behind a port. Call on the window's
    /// thread; `runtime` runs the engine's jobs there.
    pub fn new(controller: AgentSessionController, runtime: Rc<dyn UiRuntime>) -> Self {
        let (jobs, queue) = async_channel::unbounded::<Job>();
        let workspace_root = controller.workspace_root().to_owned();
        let shared = Arc::new(Shared {
            jobs,
            engine_thread: std::thread::current().id(),
            workspace_root,
            latest: Mutex::default(),
            listeners: Mutex::default(),
            next_listener: AtomicU64::new(1),
            runs: Mutex::default(),
            display: SnapshotDisplayFeed::default(),
        });
        let engine = Rc::new(Engine {
            controller: controller.clone(),
            runtime: runtime.clone(),
            shared: Arc::downgrade(&shared),
            sent_draft: RefCell::default(),
            seen_draft: RefCell::default(),
            draft_override: RefCell::default(),
            draft_revision: Cell::new(0),
            previews: RefCell::default(),
            unsubscribe: RefCell::default(),
            key: Arc::as_ptr(&shared) as usize,
        });
        ENGINES.with(|engines| {
            engines
                .borrow_mut()
                .insert(Arc::as_ptr(&shared) as usize, Rc::downgrade(&engine))
        });
        let state = controller.get_snapshot();
        *engine.sent_draft.borrow_mut() = (state.draft.clone(), state.draft_mentions.clone());
        *engine.seen_draft.borrow_mut() = (state.draft, state.draft_mentions);
        let watched = Rc::downgrade(&engine);
        let unsubscribe = controller.subscribe(Rc::new(move || {
            if let Some(engine) = watched.upgrade() {
                engine.publish();
            }
        }));
        *engine.unsubscribe.borrow_mut() = Some(Box::new(unsubscribe));
        engine.publish();
        // The engine lives as long as someone can still send it work.
        runtime.spawn(Box::pin(async move {
            while let Ok(job) = queue.recv().await {
                job(&engine);
            }
        }));
        Self { shared }
    }

    /// The engine, when this call runs on its thread and nothing queued
    /// from elsewhere waits before it.
    fn engine_here(&self) -> Option<Rc<Engine>> {
        if std::thread::current().id() != self.shared.engine_thread || !self.shared.jobs.is_empty()
        {
            return None;
        }
        let key = Arc::as_ptr(&self.shared) as usize;
        ENGINES.with(|engines| engines.borrow().get(&key)?.upgrade())
    }

    fn run(&self, job: impl FnOnce(&Rc<Engine>) + Send + 'static) -> Result<(), SessionPortError> {
        if let Some(engine) = self.engine_here() {
            job(&engine);
            return Ok(());
        }
        self.shared
            .jobs
            .try_send(Box::new(job))
            .map_err(|_| SessionPortError::unavailable("This computer's Agent has closed."))
    }

    /// Runs `job` and waits for the answer it sends.
    fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&Rc<Engine>, mpsc::Sender<T>) + Send + 'static,
    ) -> Result<T, SessionPortError> {
        if std::thread::current().id() == self.shared.engine_thread {
            return Err(SessionPortError::unsupported(
                "The local Agent answers only calls from another thread.",
            ));
        }
        let (reply, answer) = mpsc::channel();
        self.run(move |engine| job(engine, reply))?;
        answer
            .recv()
            .map_err(|_| SessionPortError::unavailable("This computer's Agent has closed."))
    }

    fn latest<R>(&self, read: impl FnOnce(&Latest) -> R) -> R {
        read(&self.shared.latest.lock().unwrap())
    }
}

/// A run for a turn the engine took but has not answered yet.
fn accepted_run(session_id: Option<String>, request_id: String) -> DurableRun {
    DurableRun {
        id: request_id.clone(),
        session_id: session_id.unwrap_or_default(),
        request_id,
        state: DurableRunState::Queued,
        ..DurableRun::default()
    }
}

fn agent_file(file: StageFile) -> AgentFile {
    AgentFile {
        name: file.name,
        mime: file.mime,
        size: file.size,
        source: match (file.path, file.bytes) {
            (Some(path), _) => AgentFileSource::Path(path),
            (None, bytes) => {
                AgentFileSource::Bytes(Rc::new(bytes.map(|b| (*b).clone()).unwrap_or_default()))
            }
        },
    }
}

/// Image previews for workspace files about to be added, as the composer
/// shows them before the engine has read the files.
fn workspace_previews(paths: &[String]) -> Vec<(String, super::AgentReferenceVisualPreview)> {
    paths
        .iter()
        .filter_map(|path| {
            let name = Path::new(path).file_name()?.to_string_lossy().into_owned();
            let file = AgentFile {
                mime: crate::features::chat_session::mime_for(&name).into(),
                name,
                size: 0.,
                source: AgentFileSource::Path(path.clone()),
            };
            Some((path.clone(), create_agent_file_visual_preview(&file)?))
        })
        .collect()
}

impl AgentSessionPort for LocalHostSessionPort {
    fn capabilities(&self) -> MachineCapabilities {
        self.latest(|l| l.capabilities.clone())
    }

    fn list_sessions(&self, limit: usize) -> Result<Vec<SessionSummary>, SessionPortError> {
        let mut sessions = self.latest(|l| l.sessions.clone());
        if limit > 0 {
            sessions.truncate(limit);
        }
        Ok(sessions)
    }

    fn get_runs(&self, session_id: &str) -> Result<Vec<DurableRun>, SessionPortError> {
        Ok(self.latest(|l| {
            l.runs
                .iter()
                .filter(|r| r.session_id == session_id)
                .cloned()
                .collect()
        }))
    }

    fn submit(&self, turn: SubmitTurn) -> Result<DurableRun, SessionPortError> {
        if let Some(run) = self.receipt(&turn.request_id)? {
            return Ok(run);
        }
        let text = turn.prompt_text();
        let session_id = self.latest(|l| l.status.session_id.clone());
        let baseline = self.shared.display.current();
        let mut run = accepted_run(session_id, turn.request_id.clone());
        run.prompt = text.clone();
        run.provider_id = turn.provider_id.clone();
        self.shared
            .runs
            .lock()
            .unwrap()
            .start(run.clone(), &baseline);
        let mentions = turn.mentions;
        let request_id = turn.request_id;
        self.run(move |engine| {
            engine.set_draft(&text, &mentions);
            let sending = engine.controller.submit(&text);
            let shared = engine.shared.clone();
            engine.runtime.spawn(Box::pin(async move {
                // The engine turned the turn down (busy, references not
                // ready): it ends without running.
                if !matches!(sending.await, Ok(true))
                    && let Some(shared) = shared.upgrade()
                {
                    shared.runs.lock().unwrap().refuse(&request_id);
                }
            }));
        })?;
        Ok(run)
    }

    fn receipt(&self, request_id: &str) -> Result<Option<DurableRun>, SessionPortError> {
        Ok(self.shared.runs.lock().unwrap().receipt(request_id))
    }

    /// The run's events, read from the engine's display. The chat itself
    /// follows the display feed ([`AgentSessionPort::read_display`]).
    fn poll_events(&self, run_id: &str, after_seq: u64) -> Result<Vec<RunEvent>, SessionPortError> {
        self.shared
            .runs
            .lock()
            .unwrap()
            .events(run_id, after_seq)
            .ok_or_else(|| SessionPortError::not_found("No such run on this computer."))
    }

    fn control(
        &self,
        _run_id: &str,
        action: SessionControlAction,
    ) -> Result<DurableRun, SessionPortError> {
        match action {
            SessionControlAction::Stop => {
                self.shared.runs.lock().unwrap().stop_requested();
                self.run(|engine| drop(engine.controller.stop()))?
            }
            SessionControlAction::ResolveApproval {
                allow, decision, ..
            } => {
                let decision = decision
                    .as_deref()
                    .and_then(ApprovalDecision::parse)
                    .unwrap_or(if allow {
                        ApprovalDecision::Accept
                    } else {
                        ApprovalDecision::Decline
                    });
                self.run(move |engine| drop(engine.controller.resolve_approval(decision)))?;
            }
            SessionControlAction::ResolveQuestion {
                answers, rejected, ..
            } => {
                let resolution = QuestionResolution {
                    answers: (!rejected).then(|| answers.into_iter().map(|a| a.answers).collect()),
                    rejected: rejected.then_some(true),
                };
                self.run(move |engine| drop(engine.controller.resolve_question(resolution)))?;
            }
            SessionControlAction::SetControls {
                model,
                effort,
                mode,
            } => self.run(move |engine| {
                if let Some(model) = model.as_deref() {
                    engine.controller.select_model(Some(model));
                }
                if let Some(effort) = effort.as_deref() {
                    engine.controller.select_effort(Some(effort));
                }
                if let Some(mode) = mode.as_deref() {
                    engine.controller.select_mode(Some(mode));
                }
            })?,
            SessionControlAction::Retry => {
                self.run(|engine| drop(engine.controller.retry_or_refresh(false)))?
            }
            _ => {
                return Err(SessionPortError::unsupported(
                    "This computer's Agent does not take this action.",
                ));
            }
        }
        Ok(DurableRun::default())
    }

    fn status(&self, _session_id: Option<&str>) -> SessionStatus {
        self.latest(|l| l.status.clone())
    }

    fn read_display(
        &self,
        _session_id: Option<&str>,
        after_revision: u64,
    ) -> Result<DisplayRead, SessionPortError> {
        Ok(self.shared.display.read(after_revision))
    }

    fn subscribe_wake(&self, wake: Listener) -> Option<Box<dyn FnOnce() + Send>> {
        let id = self.shared.next_listener.fetch_add(1, Ordering::SeqCst);
        self.shared.listeners.lock().unwrap().push((id, wake));
        let shared = Arc::downgrade(&self.shared);
        Some(Box::new(move || {
            if let Some(shared) = shared.upgrade() {
                shared.listeners.lock().unwrap().retain(|(k, _)| *k != id);
            }
        }))
    }

    fn sync_draft(&self, draft: &str, mentions: &[PromptMention]) {
        let (text, mentions) = (draft.to_owned(), mentions.to_vec());
        let _ = self.run(move |engine| engine.set_draft(&text, &mentions));
    }

    fn command(&self, command: SessionCommand) -> Result<SessionCommandOutcome, SessionPortError> {
        self.ask(move |engine, answer| {
            engine.command(
                command,
                Box::new(move |outcome| {
                    let _ = answer.send(outcome);
                }),
            )
        })?
    }

    fn send_command(&self, command: SessionCommand, reply: CommandReply) {
        let reply = Arc::new(Mutex::new(Some(reply)));
        let unsent = reply.clone();
        let queued = self.run(move |engine| {
            if let Some(reply) = reply.lock().unwrap().take() {
                engine.command(command, reply);
            }
        });
        if let Err(error) = queued
            && let Some(reply) = unsent.lock().unwrap().take()
        {
            reply(Err(error));
        }
    }

    fn calls_return_at_once(&self) -> bool {
        true
    }

    fn workspace_root(&self) -> Option<String> {
        Some(self.shared.workspace_root.clone()).filter(|root| !root.is_empty())
    }

    fn retry(&self) -> Result<(), SessionPortError> {
        self.run(|engine| drop(engine.controller.retry_or_refresh(false)))
    }
}
