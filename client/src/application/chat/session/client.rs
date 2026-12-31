//! [`UnifiedSessionController`]: the chat's one session client, the same for
//! every machine (this computer, another computer, the Cloud's Agent, a
//! personal Agent on a cloud computer).
//!
//! It reaches the machine only through its [`AgentSessionPort`] and reads
//! two things from it: the session's status ([`AgentSessionPort::status`])
//! and the session's display, followed by revision (`display.rs`). What the
//! person is doing (the draft and its references, the controls they picked,
//! a turn going out, a stop asked for) is the client's own.
use crate::agent::contract::dto::{AgentProjection, PromptMention};
use crate::agent::contract::session_port::{
    AgentSessionPort, CommandReply, FollowedDisplay, MachineCapabilities, SessionCommand,
    SessionCommandOutcome, SessionControlAction, SessionPortError, SessionStatus,
    SessionVisibility,
};
use crate::wake::Wake;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use super::references::InlineReferences;
use super::state::UnifiedSessionState;

pub(super) struct ControllerCore {
    port: Mutex<Arc<dyn AgentSessionPort>>,
    /// The last machine-written draft revision this client adopted.
    adopted_draft: Mutex<u64>,
    wake_subscription: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// The port wakes the client when its session changes.
    pub(super) pushes: AtomicBool,
    /// The port woke the client since its display was last read.
    pub(super) display_stale: AtomicBool,
    /// What the client owns: the draft, the person's choices, what is
    /// going out; the machine's status is laid over it when read.
    pub(super) state: Mutex<UnifiedSessionState>,
    /// The draft's references, for machines that take them inline.
    pub(super) references: Mutex<InlineReferences>,
    pub(super) controls: Mutex<super::controls::ControlFeedback>,
    pub(super) saved_computer: Mutex<super::computer::SavedComputer>,
    pub(super) computer: Mutex<Option<super::computer::ComputerTurn>>,
    /// The session's display as last read.
    pub(super) display: Mutex<FollowedDisplay>,
    /// A worker follows the display of a port that does not wake the client.
    pub(super) following: AtomicBool,
    /// The display should be read again once the worker is done.
    pub(super) follow_wanted: AtomicBool,
    /// Interrupt the slow wait for an answer when this client acts or closes.
    pub(super) waiting_reader: Mutex<Option<std::thread::Thread>>,
    pub(super) wake: Wake,
    pub(super) closed: AtomicBool,
}

impl ControllerCore {
    pub(super) fn current_port(&self) -> Arc<dyn AgentSessionPort> {
        self.port.lock().unwrap().clone()
    }

    fn attach_wake_subscription(self: &Arc<Self>, port: &Arc<dyn AgentSessionPort>) {
        if let Some(unsub) = self.wake_subscription.lock().unwrap().take() {
            unsub();
        }
        let core = Arc::downgrade(self);
        let next = port.subscribe_wake(Arc::new(move || {
            if let Some(core) = core.upgrade() {
                core.display_stale.store(true, Ordering::SeqCst);
                core.wake.notify();
            }
        }));
        self.pushes.store(next.is_some(), Ordering::SeqCst);
        self.display_stale.store(true, Ordering::SeqCst);
        *self.wake_subscription.lock().unwrap() = next;
    }

    pub(super) fn patch(&self, edit: impl FnOnce(&mut UnifiedSessionState)) {
        edit(&mut self.state.lock().unwrap());
        self.wake.notify();
    }

    /// Adopts a draft the machine wrote itself, once per revision.
    fn adopt_draft_override(&self, status: &SessionStatus) {
        let Some(over) = status.draft_override.as_ref() else {
            return;
        };
        let mut adopted = self.adopted_draft.lock().unwrap();
        if over.revision <= *adopted {
            return;
        }
        *adopted = over.revision;
        let mut state = self.state.lock().unwrap();
        state.draft = over.text.clone();
        state.draft_mentions = over.mentions.clone();
    }
}

/// The client's own state with the machine's `status` and `display` laid
/// over it. `pushes`: the port reports its status as it changes, so it knows
/// who sees the session even before the session exists.
fn merge(
    base: UnifiedSessionState,
    status: SessionStatus,
    display: &AgentProjection,
    pushes: bool,
) -> UnifiedSessionState {
    use crate::application::chat::domain::session_activity::SessionActivity;
    let mut merged = base;
    let activity = SessionActivity::resolve(&status, display);
    merged.is_running = activity.running;
    merged.active_run_id = activity.run_id.map(str::to_owned);
    merged.is_waiting_approval = activity.approval;
    merged.is_waiting_question = activity.question;
    let machine_knows_team = pushes || status.session_id.is_some();
    if status.session_id.is_some() {
        merged.session_id = status.session_id;
    }
    if machine_knows_team {
        merged.shared = status.team.is_shared();
        merged.team = status.team;
    } else {
        // Before the session exists, the person's choice of who sees it
        // stands; it goes out with the first turn.
        merged.team.visibility = if merged.shared {
            SessionVisibility::Project
        } else {
            SessionVisibility::Private
        };
    }
    merged.owner_user_id = merged.team.owner_user_id.clone();
    merged.owner_name = merged.team.owner_name.clone();
    merged.record_title = status.record_title;
    if status.binding_mode.is_locked() {
        merged.selected_provider_id = status.binding_mode.runtime_id().map(str::to_owned);
    } else if status.runtime_id.is_some() {
        merged.selected_provider_id = status.runtime_id;
    }
    merged.runtime_label_override = status.runtime_label;
    merged.runtime_icon_override = status.runtime_icon_key;
    merged.binding_mode = status.binding_mode;
    merged.runs_empty =
        status.runs_empty && display.turns.is_empty() && display.messages.is_empty();
    merged.loading |= status.loading;
    merged.submitting |= status.submitting;
    merged.stopping |= status.stopping;
    merged.resolving |= status.resolving;
    merged.taking_over |= status.taking_over;
    merged.reconnecting = status.reconnecting;
    merged.wake_state = status.wake_state;
    merged.can_release = status.can_release && !merged.submitting;
    // A local request owns its preview until its receipt. Some ports
    // also report pending submissions of their own.
    if merged.pending_request_id.is_none() {
        merged.pending_request_id = status.pending_request_id;
        merged.pending_prompt = status
            .pending_prompt
            .or_else(|| status.agent.as_ref().and_then(|a| a.pending_prompt.clone()));
    }
    merged.diagnostic = status.diagnostic;
    merged.exceptional_state = status.exceptional_state;
    merged.exceptional_code = status.exceptional_code;
    merged.exceptional_message = status.exceptional_message;
    merged.controls = status.controls;
    merged.commands = status.commands;
    merged.agent = status.agent.map(|mut agent| {
        agent.draft = merged.draft.clone();
        agent.draft_mentions = merged.draft_mentions.clone();
        agent.submitting |= merged.submitting;
        agent.projection = display.clone();
        agent
    });
    merged.reference_previews = status.reference_previews;
    merged
}

/// The chat's session client, the same for every machine.
#[derive(Clone)]
pub struct UnifiedSessionController {
    pub(super) core: Arc<ControllerCore>,
}

impl UnifiedSessionController {
    /// A client for the session `session_id` (a new one when `None`) on the
    /// machine behind `port`, read by `current_user_id`; `wake` is called
    /// whenever what it shows changes.
    pub fn new(
        port: Arc<dyn AgentSessionPort>,
        session_id: Option<String>,
        current_user_id: Option<String>,
        wake: Wake,
    ) -> Self {
        let capabilities = port.capabilities();
        let opens_saved = session_id.is_some();
        let selected_provider_id = capabilities
            .providers
            .first()
            .filter(|_| !opens_saved)
            .map(|p| p.id.clone());
        let state = UnifiedSessionState {
            capabilities,
            session_id,
            selected_provider_id,
            current_user_id,
            runs_empty: true,
            can_release: true,
            ..UnifiedSessionState::default()
        };
        let core = Arc::new(ControllerCore {
            port: Mutex::new(port.clone()),
            adopted_draft: Mutex::new(0),
            wake_subscription: Mutex::default(),
            pushes: AtomicBool::new(false),
            display_stale: AtomicBool::new(true),
            state: Mutex::new(state),
            references: Mutex::default(),
            controls: Mutex::default(),
            saved_computer: Mutex::default(),
            computer: Mutex::default(),
            display: Mutex::default(),
            following: AtomicBool::new(false),
            follow_wanted: AtomicBool::new(false),
            waiting_reader: Mutex::default(),
            wake,
            closed: AtomicBool::new(false),
        });
        core.attach_wake_subscription(&port);
        if opens_saved && !core.pushes.load(Ordering::SeqCst) {
            // The saved conversation shows once its display is first read.
            core.state.lock().unwrap().loading = true;
            core.follow();
        }
        Self { core }
    }

    /// Moves an unstarted chat to another machine's port (a personal Agent
    /// picked on a blank Cloud draft): its capabilities, status and display
    /// are read from the new port from now on.
    pub fn switch_port(&self, next_port: Arc<dyn AgentSessionPort>) {
        if self.snapshot().session_id.is_some() {
            return;
        }
        self.core.revoke_computer();
        self.core.invalidate_computer();
        let next_caps = next_port.capabilities();
        let next_provider = next_caps.providers.first().map(|p| p.id.clone());
        *self.core.port.lock().unwrap() = next_port.clone();
        self.core.attach_wake_subscription(&next_port);
        *self.core.display.lock().unwrap() = FollowedDisplay::default();
        *self.core.adopted_draft.lock().unwrap() = 0;
        *self.core.controls.lock().unwrap() = Default::default();
        self.core.patch(|s| {
            s.capabilities = next_caps;
            s.selected_provider_id = next_provider;
            s.selected_mode_id = None;
            s.error = None;
            s.diagnostic = None;
            s.submitting = false;
            s.failed_submission = None;
            s.last_progress_at = None;
            s.clear_submission();
        });
    }

    pub fn capabilities(&self) -> MachineCapabilities {
        self.core.current_port().capabilities()
    }

    /// Resume a settled reader after its data source was invalidated. The
    /// existing single-flight worker keeps its display revision and cursor.
    pub fn refresh_display(&self) {
        self.core.follow();
    }

    pub fn has_live_compute(&self) -> bool {
        self.core.current_port().has_live_compute()
    }

    pub fn project_id(&self) -> Option<String> {
        self.core.current_port().project_id()
    }

    /// What the chat shows now: the client's own state with the machine's
    /// status and display laid over it.
    pub fn snapshot(&self) -> UnifiedSessionState {
        self.snapshot_with_display().0
    }

    /// The exact display used to derive this snapshot. Never pair a tab's
    /// status with a second, possibly newer, read for its transcript.
    pub fn snapshot_with_display(&self) -> (UnifiedSessionState, AgentProjection) {
        let port = self.core.current_port();
        let (display, status) = self.core.session_frame(&port);
        self.core.adopt_draft_override(&status);
        let mut base = self.core.state.lock().unwrap().clone();
        base.capabilities = port.capabilities();
        // A lazy port can report providers after new() or switch_port().
        // Give the draft the same initial selection as an already warm port.
        // The bound runtime from status still takes precedence in merge().
        if base.selected_provider_id.is_none()
            && base.session_id.is_none()
            && status.session_id.is_none()
            && !status.binding_mode.is_locked()
        {
            base.selected_provider_id = base.capabilities.providers.first().map(|p| p.id.clone());
        }
        let pushes = self.core.pushes.load(Ordering::SeqCst);
        let mut state = merge(base, status, &display, pushes);
        self.core.reconcile_computer(&state);
        self.restore_computer(&mut state, port);
        // Reconcile on the snapshot. An early push must not clear the
        // private request id that the in-flight receipt still needs.
        let shown = state.reconcile_submission(&display);
        // A push can prove delivery after a lost receipt. Remove only the
        // matching failure, including from the private copy for future frames.
        if let Some(failed) = state.failed_submission.as_ref()
            && crate::application::chat::domain::transcript_rows::shows_submission(
                &display, &failed.id, None,
            )
        {
            let id = failed.id.clone();
            state.clear_failure(&id);
            self.core.state.lock().unwrap().clear_failure(&id);
        }
        self.core
            .controls
            .lock()
            .unwrap()
            .apply(&mut state, &display);
        if let Some(shown) = shown {
            // The display shows the sent turn now: it no longer goes out
            // (unless another turn went out since).
            let mut own = self.core.state.lock().unwrap();
            if own.pending_run_id.as_deref() == Some(shown.as_str()) {
                own.clear_submission();
            }
        }
        match state.agent.as_ref() {
            // A machine that stages references reports them with its state.
            Some(agent) => state.references = agent.references.clone(),
            None => {
                let inline = self.core.references.lock().unwrap();
                state.references = inline.list.clone();
                state.reference_previews = inline
                    .previews
                    .iter()
                    .map(|(id, url)| (id.clone(), url.clone()))
                    .collect();
            }
        }
        (state, display)
    }

    /// The conversation: the session's display as last read.
    pub fn projection(&self) -> AgentProjection {
        self.core.current_display(&self.core.current_port())
    }

    /// Makes the session look quiet for `quiet` already: the chat last saw
    /// it move that long ago.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_quiet_for(&self, quiet: std::time::Duration) {
        self.core.state.lock().unwrap().last_progress_at =
            std::time::Instant::now().checked_sub(quiet);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn can_release(&self) -> bool {
        self.snapshot().can_release
    }

    pub fn set_draft(&self, draft: String) {
        self.set_draft_document(draft, Vec::new());
    }

    /// Sets the draft with its reference spans (`mentions`).
    pub fn set_draft_document(&self, draft: String, mentions: Vec<PromptMention>) {
        let port = self.core.current_port();
        port.sync_draft(&draft, &mentions);
        if crate::text::trim(&draft).is_empty() {
            self.core.references.lock().unwrap().keep_images_only();
        }
        self.core.patch(|s| {
            s.draft = draft;
            s.draft_mentions = mentions;
        });
    }

    /// The folder on the machine the session works in, when readable here.
    pub fn workspace_root(&self) -> Option<String> {
        self.core.current_port().workspace_root()
    }

    /// Runs a session-level command on the machine; its outcome arrives on
    /// the returned channel.
    pub fn command(
        &self,
        command: SessionCommand,
    ) -> async_channel::Receiver<Result<SessionCommandOutcome, SessionPortError>> {
        self.command_then(command, |outcome| outcome)
    }

    /// [`Self::command`], its outcome read by `read`.
    pub(super) fn command_then<T: Send + 'static>(
        &self,
        command: SessionCommand,
        read: impl FnOnce(Result<SessionCommandOutcome, SessionPortError>) -> T + Send + 'static,
    ) -> async_channel::Receiver<T> {
        let (reply, outcome) = async_channel::bounded(1);
        let port = self.core.current_port();
        // The answer goes to the caller only: what the command changed
        // reaches the chat as the machine's own state change.
        let answer: CommandReply = Box::new(move |result| {
            let _ = reply.try_send(read(result));
        });
        if port.calls_return_at_once() {
            port.send_command(command, answer);
        } else {
            std::thread::spawn(move || port.send_command(command, answer));
        }
        outcome
    }

    /// Runs `work` (which calls the port) on this thread when the port only
    /// queues work, otherwise on a worker thread.
    pub(super) fn dispatch(&self, work: impl FnOnce() + Send + 'static) {
        if self.core.current_port().calls_return_at_once() {
            work();
        } else {
            std::thread::spawn(work);
        }
    }

    /// A composer choice belongs to the next submit, not to a running turn.
    /// Capture it synchronously so an immediate Send (including a queued send)
    /// never races a control RPC or answers a pending request.
    pub fn set_turn_mode(&self, mode: String) {
        self.core.patch(|s| s.selected_mode_id = Some(mode));
    }

    pub fn set_controls(
        &self,
        model: Option<String>,
        effort: Option<String>,
        mode: Option<String>,
    ) {
        self.core.patch(|s| {
            if model.is_some() {
                s.selected_model_id = model.clone();
            }
            if effort.is_some() {
                s.selected_effort = effort.clone();
            }
            if mode.is_some() {
                s.selected_mode_id = mode.clone();
            }
        });
        let port = self.core.current_port();
        let target = self.snapshot().session_id.unwrap_or_default();
        let core = self.core.clone();
        self.dispatch(move || {
            let _ = port.control(
                &target,
                SessionControlAction::SetControls {
                    model,
                    effort,
                    mode,
                },
            );
            core.wake.notify();
        });
    }

    /// Who sees the session: only its owner, or the whole project.
    pub fn set_shared(&self, shared: bool) {
        let snap = self.snapshot();
        if !snap.capabilities.collaboration.team_visibility {
            return;
        }
        self.core.patch(|s| s.shared = shared);
        let visibility = if shared {
            SessionVisibility::Project
        } else {
            SessionVisibility::Private
        };
        let port = self.core.current_port();
        let session_id = snap.session_id.unwrap_or_default();
        // A port that reports its status takes the choice before the
        // session exists; any other gets it with the first turn.
        if session_id.is_empty() && !self.core.pushes.load(Ordering::SeqCst) {
            return;
        }
        let core = self.core.clone();
        self.dispatch(move || {
            if let Err(err) = port.control(
                &session_id,
                SessionControlAction::SetVisibility { visibility },
            ) {
                core.patch(|s| s.error = Some(err));
            }
        });
    }

    pub fn close(&self) {
        self.core.closed.store(true, Ordering::SeqCst);
        self.core.revoke_computer();
        self.core.wake_waiting_reader();
        if let Some(unsub) = self.core.wake_subscription.lock().unwrap().take() {
            unsub();
        }
        self.core.current_port().close_session();
    }
}

impl Drop for UnifiedSessionController {
    fn drop(&mut self) {
        if Arc::strong_count(&self.core) <= 1 {
            self.close();
        }
    }
}
