//! What the chat keeps beside its session and the work it drives for it:
//! the person's routing and PuppyOne compute, a launcher prompt waiting to
//! go out, and, for a machine that reports its Agent state
//! (`MachineCapabilities::reports_session_state`), runtime discovery and a
//! session prepared ahead of the first prompt. Everything reads the session
//! through its client and acts through it.
use super::UnifiedChatConversation;
use crate::agent::contract::session_port::{
    AgentControllerPhase, AgentControllerState, AgentSessionPreparation, ReplicaStatus,
    SessionCommand,
};
use crate::features::chat_session::{
    AgentChatRuntime, AgentRouting, ChatPolicy, SeededSubmission, derive_agent_chat_runtime,
    pending_preferences,
};
use crate::features::chat_session::{ComputeSnapshot, ManagedCompute};
use gpui::{Context, SharedString, Task, Window};
use std::path::PathBuf;

/// What the chat keeps beside its session: the person's preferences for it,
/// PuppyOne compute, and the chat's own one-shot work.
#[derive(Default)]
pub(in crate::features::chat_session) struct ChatSetup {
    /// The chat is the window's command target (it starts discovery and
    /// prepares a session).
    pub command_target: bool,
    pub hidden_runtime_ids: Vec<String>,
    pub recovery_details_open: bool,
    /// A model the person picked that needs a new session; waits for their
    /// confirmation.
    pub pending_connection_model: Option<String>,
    pub compute: Option<ComputeSnapshot>,
    pub compute_revision: Option<String>,
    pub compute_access_prompt: bool,
    pub wallet: Option<ManagedCompute>,
    pub compute_poll: Option<Task<()>>,
    /// What the chat last said about the draft's references, read out.
    pub announcement: Option<SharedString>,
    pub payments: bool,
    pub routing: AgentRouting,
    /// A launcher handoff with attachments, staged and sent once the session
    /// settles.
    pub pending_seeded_submission: Option<SeededSubmission>,
    pub staging_seeded_submission: bool,
    /// The draft is a launcher prompt sent once the session settles; editing
    /// it disarms that.
    pub seed_armed: bool,
    /// Discovery was asked for and the machine has not answered yet.
    pub discovery_sent: bool,
    /// A prepared session was asked for and the machine has not answered yet.
    pub prepare_sent: bool,
    /// The route last asked for (model, effort, mode), so a preference is
    /// asked for once rather than on every change.
    pub sent_route: (Option<String>, Option<String>, Option<String>),
    pub media_source_root: Option<PathBuf>,
    #[cfg(feature = "dev-capture")]
    pub lab: Option<crate::features::chat_session::fixture::LabState>,
}

impl UnifiedChatConversation {
    /// Watches PuppyOne compute and the model connections, which the models
    /// of a machine that reports its Agent state depend on.
    pub(in crate::features::chat_session) fn start_setup_watchers(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.watch_local_wallet(cx);
        self.watch_local_model_connections(cx);
    }

    /// Dev captures: sends `text` as the next prompt.
    #[cfg(feature = "dev-capture")]
    pub fn send_prompt(&self, text: &str) {
        self.session.set_draft(text.to_owned());
        let _ = self.session.submit_draft();
    }

    /// The chat's machine reports its Agent state and takes session
    /// commands.
    pub fn reports_agent_state(&self) -> bool {
        self.session.capabilities().reports_session_state
    }

    /// The Agent state the machine reports (with the chat's draft), when it
    /// reports one.
    pub fn agent_state(&self) -> Option<AgentControllerState> {
        self.session.snapshot().agent.map(|state| *state)
    }

    /// Sends `command` to the session without waiting for it.
    pub(in crate::features::chat_session) fn send_command(&self, command: SessionCommand) {
        drop(self.session.command(command));
    }

    /// A launcher prompt waits to be sent once the session settles.
    pub fn has_pending_seeded_prompt(&self) -> bool {
        self.setup.seed_armed && !crate::text::trim(&self.session.snapshot().draft).is_empty()
    }

    /// Takes the armed launcher prompt (the draft), once.
    fn consume_seeded_prompt(&mut self, state: &AgentControllerState) -> Option<String> {
        if !std::mem::take(&mut self.setup.seed_armed) {
            return None;
        }
        let trimmed = crate::text::trim(&state.draft);
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    pub(crate) fn set_launcher_submission(
        &mut self,
        submission: super::computers::LauncherSubmission,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.computer = submission.computer;
        if let Some(mode) = submission.mode {
            self.choose_turn_mode(mode);
        }
        if submission.prompt.attachments.is_empty() {
            self.computer.trim_leading(&submission.prompt.text);
        }
        self.set_seeded_submission(submission.prompt, window, cx);
    }

    /// Arms a one-shot launcher handoff (text + optional staged attachments)
    /// that stages references once the runtime settles and auto-submits.
    pub fn set_seeded_submission(
        &mut self,
        submission: SeededSubmission,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if submission.attachments.is_empty() {
            let trimmed = crate::text::trim(&submission.text);
            if trimmed.is_empty() {
                return;
            }
            self.session.set_draft(trimmed.to_owned());
            self.setup.seed_armed = true;
        } else {
            self.setup.pending_seeded_submission = Some(submission);
        }
        self.on_state_change(window, cx);
    }

    /// `usePaymentsExperience()`: whether PuppyOne compute is a route.
    pub fn set_payments(&mut self, payments: bool, cx: &mut Context<Self>) {
        if self.setup.payments != payments {
            self.setup.payments = payments;
            self.refresh_views();
            cx.notify();
        }
    }

    /// `hiddenRuntimeIds`.
    pub fn set_hidden_runtime_ids(&mut self, hidden: Vec<String>, cx: &mut Context<Self>) {
        self.setup.hidden_runtime_ids = hidden;
        self.refresh_views();
        cx.notify();
    }

    /// `preferredRuntimeId`, `preferredRoute` from the Workbench item.
    pub fn set_routing(&mut self, mut routing: AgentRouting, cx: &mut Context<Self>) {
        if routing.preferred_route.mode.is_some()
            && self.session.snapshot().selected_mode_id.is_some()
        {
            routing.preferred_route.mode = None;
        }
        if self.setup.routing == routing {
            return;
        }
        self.setup.routing = routing;
        self.refresh_views();
        self.apply_routing_preferences(cx);
        cx.notify();
    }

    /// Syncs the composer and views again on the loop's next turn.
    pub(in crate::features::chat_session) fn refresh_views(&self) {
        let _ = self.refresh.send(());
    }

    /// The channel [`Self::refresh_views`] asks through: each request syncs
    /// the composer and views on the loop's next turn.
    pub(in crate::features::chat_session) fn refresh_loop(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> tokio::sync::mpsc::UnboundedSender<()> {
        let (refresh, mut refreshes) = tokio::sync::mpsc::unbounded_channel::<()>();
        cx.spawn_in(window, async move |this, cx| {
            while refreshes.recv().await.is_some() {
                while refreshes.try_recv().is_ok() {}
                let synced = this.update_in(cx, |s, window, cx| {
                    let chat = s.read_chat(Some(cx));
                    s.sync_views(&chat, window, cx);
                });
                if synced.is_err() {
                    break;
                }
            }
        })
        .detach();
        refresh
    }

    /// The runtimes the person may use, and the one the session runs.
    pub(in crate::features::chat_session) fn runtime_view(
        &self,
        state: &AgentControllerState,
    ) -> AgentChatRuntime {
        derive_agent_chat_runtime(state, &self.setup.hidden_runtime_ids)
    }

    /// The person's preferences and PuppyOne compute, as the view model
    /// takes them.
    pub(in crate::features::chat_session) fn chat_policy(&self) -> ChatPolicy<'_> {
        let setup = &self.setup;
        ChatPolicy {
            hidden_runtime_ids: &setup.hidden_runtime_ids,
            presented: self.presented,
            pending_connection_model: setup.pending_connection_model.clone(),
            compute: setup.compute.as_ref(),
            payments: setup.payments,
            compute_access_prompt: setup.compute_access_prompt,
            routing: &setup.routing,
        }
    }

    /// The work the session's state asks of the chat: discovery, the
    /// person's routing and a prepared session on a machine that reports its
    /// Agent state; a launcher prompt waiting for the session to settle on
    /// any.
    pub(in crate::features::chat_session) fn drive_setup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let drives_runtimes = self.reports_agent_state();
        if drives_runtimes {
            let chat = self.read_chat(None);
            let state = &chat.agent;
            if state.initialized || state.phase != AgentControllerPhase::Idle {
                self.setup.discovery_sent = false;
            } else if self.setup.command_target && !self.setup.discovery_sent {
                self.setup.discovery_sent = true;
                self.until_answered(
                    SessionCommand::Discover { refresh: false },
                    |s| &mut s.discovery_sent,
                    cx,
                );
            }
            self.apply_routing_preferences(cx);
        }
        let chat = self.read_chat(None);
        let (state, view) = (&chat.agent, &chat.view);
        let settling = matches!(
            state.replica_status,
            ReplicaStatus::Stale | ReplicaStatus::Subscribing
        );
        let preferences_ready =
            pending_preferences(state, &view.runtime.runtime_models, &self.setup.routing).ready();
        let seeded_ready = self.setup.pending_seeded_submission.is_some()
            && !self.setup.staging_seeded_submission
            && !settling
            && state.initialized
            && !view.loading
            && preferences_ready
            && view.routing_ready
            && state.phase == AgentControllerPhase::Ready
            && !view.unavailable;
        if seeded_ready && let Some(submission) = self.setup.pending_seeded_submission.take() {
            self.stage_and_submit_seeded(submission, window, cx);
        }
        // The seeded prompt is armed once only: once discovery and routing
        // preferences settle, consume the one-shot flag regardless of whether
        // the runtime is ready; if not ready, it remains as a draft and never
        // fires unexpectedly later.
        let seed_settled = self.setup.seed_armed
            && !crate::text::trim(&state.draft).is_empty()
            && !settling
            && state.initialized
            && !view.loading
            && preferences_ready;
        let consumed_prompt = seed_settled
            .then(|| self.consume_seeded_prompt(state))
            .flatten();
        // The armed prompt is the draft, which goes out as the turn.
        if consumed_prompt.is_some()
            && view.routing_ready
            && state.phase == AgentControllerPhase::Ready
            && !view.unavailable
        {
            self.setup.compute_access_prompt = false;
            self.transcript.update(cx, |t, _| t.follow_latest());
            self.send_user_draft(window, cx);
        }
        if !drives_runtimes {
            return;
        }
        if state.session.is_some() || state.session_preparation != AgentSessionPreparation::Idle {
            self.setup.prepare_sent = false;
        } else if self.setup.command_target
            && !self.setup.prepare_sent
            && !self.has_pending_seeded_prompt()
            && self.setup.pending_seeded_submission.is_none()
            && !self.setup.staging_seeded_submission
            && view.routing_ready
            && state.initialized
            && state.phase == AgentControllerPhase::Ready
        {
            self.setup.prepare_sent = true;
            self.until_answered(SessionCommand::Prepare, |s| &mut s.prepare_sent, cx);
        }
    }

    /// Sends `command` and keeps `flag` up until the machine answers, so the
    /// chat asks once at a time and asks again on a later change when the
    /// machine did not take it up (the engine declines to prepare a session
    /// until it can).
    fn until_answered(
        &mut self,
        command: SessionCommand,
        flag: fn(&mut ChatSetup) -> &mut bool,
        cx: &mut Context<Self>,
    ) {
        let answer = self.session.command(command);
        cx.spawn(async move |this, cx| {
            let _ = answer.recv().await;
            let _ = this.update(cx, |s, _| *flag(&mut s.setup) = false);
        })
        .detach();
    }
}
