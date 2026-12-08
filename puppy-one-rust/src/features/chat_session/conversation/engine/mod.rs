//! The chat for sessions whose machine reports its whole state
//! (`MachineCapabilities::reports_session_state`; this computer's Agent
//! engine today): runtime readiness, routing preferences, a session prepared
//! ahead of the first prompt, seeded prompts, staged references and the
//! engine's status cards. Everything reads that state and acts through
//! [`EngineLink`].
mod link;
mod routing;
mod staging;
mod status;

pub use link::legacy_local_chat;
pub(in crate::features::chat_session) use link::EngineLink;

use super::{ConversationBackend, UnifiedChatConversation, UnifiedChatEvent};
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::agent::contract::dto::PromptMention;
use crate::agent::contract::session_port::{AgentControllerState, SessionCommand};
use crate::features::chat_session::compute_dock::{ComputeSnapshot, ManagedCompute};
use crate::features::chat_session::presentation::AgentChatTabPresentation;
use crate::features::chat_session::{
    AgentChatRuntime, AgentChatViewModel, AgentRouting, ChatPolicy,
    ComposerEvent, ComposerInput, DockEvent, DocksInput, QuestionResolution, SeededSubmission,
    TranscriptInput, WorkspaceMediaSource, can_submit, chat_view_model, derive_agent_chat_runtime,
    pending_preferences,
};
use crate::features::desktop_agent::{
    AgentControllerPhase, AgentSessionController, AgentSessionPreparation, ReplicaStatus,
};
use gpui::{Context, SharedString, Task, Window};
use std::path::PathBuf;
use std::rc::Rc;

/// What the chat keeps beside an engine session: the person's preferences
/// for it, PuppyOne compute, and the chat's own one-shot work.
#[derive(Default)]
pub(in crate::features::chat_session) struct EngineChat {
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

/// Legacy: the chat drives this computer's engine directly
/// (`PUPPYONE_LEGACY_LOCAL_CHAT=1`).
pub(in crate::features::chat_session) struct LocalHostState {
    pub(in crate::features::chat_session) controller: AgentSessionController,
    pub(in crate::features::chat_session) _store: Box<dyn FnOnce()>,
}

impl UnifiedChatConversation {
    /// Legacy: a chat driving `controller` (this computer's engine) directly.
    pub fn new_local(
        controller: AgentSessionController,
        hidden_runtime_ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (notify, mut changes) = tokio::sync::mpsc::unbounded_channel::<()>();
        let unsubscribe = controller.subscribe(Rc::new(move || {
            let _ = notify.send(());
        }));
        cx.spawn_in(window, async move |this, cx| {
            while changes.recv().await.is_some() {
                while changes.try_recv().is_ok() {}
                if this
                    .update_in(cx, |s, window, cx| s.on_engine_state_change(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let local = LocalHostState {
            controller,
            _store: Box::new(unsubscribe),
        };
        let mut view =
            Self::with_backend(ConversationBackend::Local(Box::new(local)), None, window, cx);
        view.engine.hidden_runtime_ids = hidden_runtime_ids;
        view.start_engine_watchers(cx);
        view.on_engine_state_change(window, cx);
        view
    }

    /// Watches PuppyOne compute and the model connections, which an engine
    /// session's models depend on.
    pub(in crate::features::chat_session) fn start_engine_watchers(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.watch_local_wallet(cx);
        self.watch_local_model_connections(cx);
    }

    /// The way to the chat's engine session, when its machine reports one.
    pub(in crate::features::chat_session) fn engine_link(&self) -> Option<EngineLink> {
        match &self.backend {
            ConversationBackend::Local(local) => {
                Some(EngineLink::Direct(local.controller.clone()))
            }
            ConversationBackend::Port(client) => client
                .capabilities()
                .reports_session_state
                .then(|| EngineLink::Port(client.clone())),
        }
    }

    /// Dev captures: sends `text` as the next prompt.
    #[cfg(feature = "dev-capture")]
    pub fn send_prompt(&self, text: &str) {
        if let Some(link) = self.engine_link() {
            link.submit(text);
        }
    }

    /// The chat's session reports its whole state.
    pub fn has_engine(&self) -> bool {
        self.engine_link().is_some()
    }

    /// The engine session's whole state (with the chat's draft).
    pub fn engine_state(&self) -> Option<AgentControllerState> {
        self.engine_link()?.state()
    }

    /// Legacy: the engine this chat drives directly.
    pub fn local_controller(&self) -> Option<&AgentSessionController> {
        match &self.backend {
            ConversationBackend::Local(local) => Some(&local.controller),
            ConversationBackend::Port(_) => None,
        }
    }

    /// A launcher prompt waits to be sent once the session settles.
    pub fn has_pending_seeded_prompt(&self) -> bool {
        self.engine.seed_armed
            && self
                .engine_state()
                .is_some_and(|state| !crate::text::trim(&state.draft).is_empty())
    }

    /// Takes the armed launcher prompt (the draft), once.
    fn consume_seeded_prompt(&mut self, state: &AgentControllerState) -> Option<String> {
        if !std::mem::take(&mut self.engine.seed_armed) {
            return None;
        }
        let trimmed = crate::text::trim(&state.draft);
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    /// Arms a one-shot launcher handoff (text + optional staged attachments)
    /// that stages references once the runtime settles and auto-submits.
    pub fn set_seeded_submission(
        &mut self,
        submission: SeededSubmission,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.engine_link() else {
            return;
        };
        if submission.attachments.is_empty() {
            let trimmed = crate::text::trim(&submission.text);
            if trimmed.is_empty() {
                return;
            }
            link.set_draft(trimmed, &[]);
            self.engine.seed_armed = true;
        } else {
            self.engine.pending_seeded_submission = Some(submission);
        }
        self.on_engine_state_change(window, cx);
    }

    /// `usePaymentsExperience()`: whether PuppyOne compute is a route.
    pub fn set_payments(&mut self, payments: bool, cx: &mut Context<Self>) {
        if self.engine.payments != payments {
            self.engine.payments = payments;
            self.refresh_engine_views();
            cx.notify();
        }
    }

    /// `hiddenRuntimeIds`.
    pub fn set_hidden_runtime_ids(&mut self, hidden: Vec<String>, cx: &mut Context<Self>) {
        self.engine.hidden_runtime_ids = hidden;
        self.refresh_engine_views();
        cx.notify();
    }

    /// `preferredRuntimeId`, `preferredRoute` from the Workbench item.
    pub fn set_routing(&mut self, routing: AgentRouting, cx: &mut Context<Self>) {
        if self.engine.routing == routing {
            return;
        }
        self.engine.routing = routing;
        self.refresh_engine_views();
        self.apply_engine_routing_preferences(cx);
        cx.notify();
    }

    pub(in crate::features::chat_session) fn refresh_engine_views(&self) {
        let _ = self.refresh.send(());
    }

    /// The channel [`Self::refresh_engine_views`] asks through: each request
    /// syncs the composer and views on the loop's next turn.
    pub(in crate::features::chat_session) fn engine_refresh_loop(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> tokio::sync::mpsc::UnboundedSender<()> {
        let (refresh, mut refreshes) = tokio::sync::mpsc::unbounded_channel::<()>();
        cx.spawn_in(window, async move |this, cx| {
            while refreshes.recv().await.is_some() {
                while refreshes.try_recv().is_ok() {}
                let synced = this.update_in(cx, |s, window, cx| {
                    if let Some((state, view)) = s.read_engine_state() {
                        s.sync_engine_composer(&state, &view, window, cx);
                        s.sync_engine_views(&state, &view, cx);
                    }
                });
                if synced.is_err() {
                    break;
                }
            }
        })
        .detach();
        refresh
    }

    pub(in crate::features::chat_session) fn engine_runtime_view(
        &self,
        state: &AgentControllerState,
    ) -> AgentChatRuntime {
        derive_agent_chat_runtime(state, &self.engine.hidden_runtime_ids)
    }

    pub(in crate::features::chat_session) fn read_engine_state(
        &self,
    ) -> Option<(AgentControllerState, AgentChatViewModel)> {
        let link = self.engine_link()?;
        let state = link.state()?;
        let view = self.engine_view_model(&state, link.binding_locked());
        Some((state, view))
    }

    pub(in crate::features::chat_session) fn engine_view_model(
        &self,
        state: &AgentControllerState,
        runtime_locked: bool,
    ) -> AgentChatViewModel {
        let engine = &self.engine;
        chat_view_model(
            state,
            &ChatPolicy {
                hidden_runtime_ids: &engine.hidden_runtime_ids,
                presented: self.presented,
                pending_connection_model: engine.pending_connection_model.clone(),
                compute: engine.compute.as_ref(),
                payments: engine.payments,
                compute_access_prompt: engine.compute_access_prompt,
                routing: &engine.routing,
                runtime_locked,
            },
        )
    }

    pub(in crate::features::chat_session) fn engine_retained_info(
        &self,
    ) -> Option<(Option<String>, Runtime, Option<String>, String)> {
        let state = self.engine_state()?;
        let presentation = self.presentation().cloned();
        let runtime_id = state
            .session
            .as_ref()
            .and_then(|s| s.runtime_id.clone())
            .or(state.selected_runtime_id);
        let runtime = presentation
            .as_ref()
            .and_then(|p| p.runtime_icon_key.as_deref())
            .and_then(Runtime::from_icon_key)
            .unwrap_or(Runtime::PuppyOne);
        let thread = presentation.as_ref().and_then(|p| p.session_id.clone());
        let title = presentation.map(|p| p.title).unwrap_or_default();
        Some((runtime_id, runtime, thread, title))
    }

    pub(in crate::features::chat_session) fn on_engine_state_change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.engine_link() else {
            return;
        };
        let Some((state, view)) = self.read_engine_state() else {
            return;
        };
        self.sync_engine_composer(&state, &view, window, cx);
        if state.initialized || state.phase != AgentControllerPhase::Idle {
            self.engine.discovery_sent = false;
        } else if self.engine.command_target && !self.engine.discovery_sent {
            self.engine.discovery_sent = true;
            self.until_answered(&link, SessionCommand::Discover { refresh: false }, |e| {
                &mut e.discovery_sent
            }, cx);
        }
        self.apply_engine_routing_preferences(cx);
        let Some((state, view)) = self.read_engine_state() else {
            return;
        };
        let settling = matches!(
            state.replica_status,
            ReplicaStatus::Stale | ReplicaStatus::Subscribing
        );
        let preferences_ready =
            pending_preferences(&state, &view.runtime.runtime_models, &self.engine.routing)
                .ready();
        let seeded_ready = self.engine.pending_seeded_submission.is_some()
            && !self.engine.staging_seeded_submission
            && !settling
            && state.initialized
            && !view.loading
            && preferences_ready
            && view.routing_ready
            && state.phase == AgentControllerPhase::Ready
            && !view.unavailable;
        if seeded_ready && let Some(submission) = self.engine.pending_seeded_submission.take() {
            self.stage_and_submit_seeded(submission, window, cx);
        }
        // The seeded prompt is armed once only: once discovery and routing
        // preferences settle, consume the one-shot flag regardless of whether
        // the runtime is ready; if not ready, it remains as a draft and never
        // fires unexpectedly later.
        let seed_settled = self.engine.seed_armed
            && !crate::text::trim(&state.draft).is_empty()
            && !settling
            && state.initialized
            && !view.loading
            && preferences_ready;
        let consumed_prompt = seed_settled
            .then(|| self.consume_seeded_prompt(&state))
            .flatten();
        if let Some(prompt) = consumed_prompt
            && view.routing_ready
            && state.phase == AgentControllerPhase::Ready
            && !view.unavailable
        {
            self.engine.compute_access_prompt = false;
            self.transcript.update(cx, |t, _| t.follow_latest());
            link.submit(&prompt);
        }
        if state.session.is_some() || state.session_preparation != AgentSessionPreparation::Idle {
            self.engine.prepare_sent = false;
        } else if self.engine.command_target
            && !self.engine.prepare_sent
            && !self.has_pending_seeded_prompt()
            && self.engine.pending_seeded_submission.is_none()
            && !self.engine.staging_seeded_submission
            && view.routing_ready
            && state.initialized
            && state.phase == AgentControllerPhase::Ready
        {
            self.engine.prepare_sent = true;
            self.until_answered(&link, SessionCommand::Prepare, |e| &mut e.prepare_sent, cx);
        }
        let presentation = AgentChatTabPresentation {
            title: view.presentation.title.clone(),
            runtime_label: view.presentation.runtime_label.clone(),
            runtime_icon_key: view.presentation.runtime_icon_key.clone(),
            session_id: view.presentation.session_id.clone(),
            status_code: view.presentation.status_code.clone(),
            running: view.presentation.running,
            waiting: state.control.as_ref().is_some_and(|c| {
                !c.interaction.approvals.is_empty() || !c.interaction.questions.is_empty()
            }),
        };
        if self.last_presentation.as_ref() != Some(&presentation) {
            self.last_presentation = Some(presentation);
            cx.emit(UnifiedChatEvent::Presentation);
        }
        self.sync_engine_views(&state, &view, cx);
        #[cfg(feature = "dev-capture")]
        self.apply_lab_state(cx);
        cx.notify();
    }

    /// Sends `command` and keeps `flag` up until the machine answers, so the
    /// chat asks once at a time and asks again on a later change when the
    /// machine did not take it up (the engine declines to prepare a session
    /// until it can).
    fn until_answered(
        &mut self,
        link: &EngineLink,
        command: SessionCommand,
        flag: fn(&mut EngineChat) -> &mut bool,
        cx: &mut Context<Self>,
    ) {
        let answer = link.command(command);
        cx.spawn(async move |this, cx| {
            let _ = answer.await;
            let _ = this.update(cx, |s, _| *flag(&mut s.engine) = false);
        })
        .detach();
    }

    pub(in crate::features::chat_session) fn sync_engine_composer(
        &mut self,
        state: &AgentControllerState,
        view: &AgentChatViewModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.engine_link() else {
            return;
        };
        let input = ComposerInput::of(state, view, |id| link.reference_preview(id));
        self.composer
            .update(cx, |c, cx| c.set_input(input, window, cx));
    }

    pub(in crate::features::chat_session) fn sync_engine_views(
        &mut self,
        state: &AgentControllerState,
        view: &AgentChatViewModel,
        cx: &mut Context<Self>,
    ) {
        let mut transcript = TranscriptInput::of(state, view);
        let root = self
            .engine_link()
            .map(|link| link.workspace_root())
            .unwrap_or_default();
        if !root.is_empty() {
            let root_path = PathBuf::from(&root);
            let needs_open = self.media_source.is_none()
                || self.engine.media_source_root.as_ref() != Some(&root_path);
            let allow_open =
                self.engine.media_source_root.is_some() || self.media_source.is_none();
            if needs_open && allow_open {
                self.media_source = crate::workspace::Workspace::open_with(&root_path, false)
                    .ok()
                    .map(WorkspaceMediaSource::from_workspace);
                self.engine.media_source_root = Some(root_path.clone());
            }
            transcript.workspace_root = Some(root_path);
        }
        transcript.media_source = self.media_source.clone();
        self.transcript
            .update(cx, |t, cx| t.set_input(transcript, cx));
        let docks = DocksInput::of(state, view);
        self.docks.update(cx, |d, cx| d.set_input(docks, cx));
        let (icon, label) = (
            view.runtime.runtime_icon_key.clone(),
            view.runtime.runtime_label.clone(),
        );
        self.empty_state
            .update(cx, |e, cx| e.set_runtime(icon, label, cx));
        self.notices
            .update(cx, |n, cx| n.set_projection(&state.projection, cx));
    }

    pub(in crate::features::chat_session) fn engine_submit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .composer
            .update(cx, |input, cx| input.composing(window, cx))
        {
            return;
        }
        let (Some(link), Some((state, view))) = (self.engine_link(), self.read_engine_state())
        else {
            return;
        };
        if !view.routing_ready && view.can_request_compute_access {
            self.engine.compute_access_prompt = true;
            cx.notify();
            return;
        }
        if !can_submit(&state, &view) || !view.routing_ready {
            return;
        }
        self.engine.compute_access_prompt = false;
        self.transcript.update(cx, |t, _| t.follow_latest());
        link.submit(&state.draft);
        cx.notify();
    }

    /// Writes the composer's document into the session's draft; editing an
    /// armed launcher prompt disarms it.
    fn set_engine_draft(&mut self, link: &EngineLink, text: &str, mentions: &[PromptMention]) {
        if self.engine.seed_armed
            && link
                .state()
                .is_some_and(|s| s.draft != text || s.draft_mentions.as_slice() != mentions)
        {
            self.engine.seed_armed = false;
        }
        link.set_draft(text, mentions);
    }

    pub(in crate::features::chat_session) fn engine_composer_event(
        &mut self,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.engine_link() else {
            return;
        };
        match event {
            ComposerEvent::DraftChanged {
                text,
                mentions,
                removed,
            } => {
                for id in removed {
                    link.send(SessionCommand::RemoveReference { id: id.clone() });
                }
                self.set_engine_draft(&link, text, mentions);
            }
            ComposerEvent::RemoveReference(id) => {
                link.send(SessionCommand::RemoveReference { id: id.clone() })
            }
            ComposerEvent::RetryReference(id) => {
                link.send(SessionCommand::RetryReference { id: id.clone() })
            }
            ComposerEvent::Submit => self.engine_submit(window, cx),
            ComposerEvent::Stop => link.stop(),
            ComposerEvent::Paste(pasted) => self.paste_staged_files(pasted, cx),
            ComposerEvent::PickFiles => self.pick_staged_files(window, cx),
            ComposerEvent::Command(name) => {
                self.set_engine_draft(&link, &format!("/{name} "), &[])
            }
            ComposerEvent::SetShared(_) | ComposerEvent::SetChatSync(_) => {}
        }
        cx.notify();
    }

    pub(in crate::features::chat_session) fn engine_dock_event(
        &mut self,
        event: &DockEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.engine_link() else {
            return;
        };
        match event {
            DockEvent::Approve {
                request_id,
                decision,
            } => link.resolve_approval(request_id, decision),
            DockEvent::Answer(resolution) => {
                let request_id = link
                    .state()
                    .and_then(|s| s.projection.questions.first().map(|q| q.request_id.clone()))
                    .unwrap_or_default();
                link.resolve_question(&request_id, QuestionResolution::clone(resolution));
            }
        }
        cx.notify();
    }
}
