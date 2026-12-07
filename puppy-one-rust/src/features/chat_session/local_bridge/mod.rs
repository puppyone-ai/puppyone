//! Local host (`po-agent` foreground-executor) backend driver embedded inside
//! [`UnifiedChatConversation`].
//!
//! Keeps Local routing preferences, pre-warmed session preparation, and
//! `AgentSessionController` lifecycle strictly separated from the shared
//! [`ChatSessionShell`] rendering in `conversation.rs`.
mod ingestion;
mod status;

use super::compute_dock::{ComputeSnapshot, ManagedCompute};
use super::conversation::{ConversationBackend, UnifiedChatConversation, UnifiedChatEvent};
use super::presentation::AgentChatTabPresentation;
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::agent::contract::dto::Model;
use crate::agent::contract::protocol::ApprovalDecision;
use crate::features::chat_session::{AgentChatRuntime, AgentChatViewModel, AgentRouting, AgentSessionControlId, ChatPolicy, ComposerEvent, ComposerInput, DockEvent, DocksInput, SeededSubmission, TranscriptInput, WorkspaceMediaSource, can_submit, chat_view_model, derive_agent_chat_runtime, pending_preferences};
use crate::features::desktop_agent::{AgentControllerPhase, AgentControllerState, AgentSessionController, AgentSessionPreparation, ReplicaStatus};
use crate::features::settings::{AgentRoutePatch, AgentRoutePreference};
use gpui::{Context, SharedString, Task, Window};
use std::path::PathBuf;
use std::rc::Rc;

/// Per-tab Local host controller & policy state owned by
/// [`ConversationBackend::Local`].
pub(in crate::features::chat_session) struct LocalHostState {
    pub(in crate::features::chat_session) controller: AgentSessionController,
    pub(in crate::features::chat_session) command_target: bool,
    pub(in crate::features::chat_session) hidden_runtime_ids: Vec<String>,
    pub(in crate::features::chat_session) refresh: tokio::sync::mpsc::UnboundedSender<()>,
    pub(in crate::features::chat_session) recovery_details_open: bool,
    pub(in crate::features::chat_session) pending_connection_model: Option<String>,
    pub(in crate::features::chat_session) compute: Option<ComputeSnapshot>,
    pub(in crate::features::chat_session) compute_revision: Option<String>,
    pub(in crate::features::chat_session) compute_access_prompt: bool,
    pub(in crate::features::chat_session) wallet: Option<ManagedCompute>,
    pub(in crate::features::chat_session) compute_poll: Option<Task<()>>,
    pub(in crate::features::chat_session) announcement: Option<SharedString>,
    pub(in crate::features::chat_session) payments: bool,
    pub(in crate::features::chat_session) routing: AgentRouting,
    pub(in crate::features::chat_session) pending_seeded_submission: Option<SeededSubmission>,
    pub(in crate::features::chat_session) staging_seeded_submission: bool,
    pub(in crate::features::chat_session) media_source_root: Option<PathBuf>,
    #[cfg(feature = "dev-capture")]
    pub(in crate::features::chat_session) lab: Option<super::fixture::LabState>,
    pub(in crate::features::chat_session) _store: Box<dyn FnOnce()>,
}

impl UnifiedChatConversation {
    /// Creates a unified chat conversation backed by a Local host
    /// [`AgentSessionController`] (`This Computer` / `po-agent`).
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
                    .update_in(cx, |s, window, cx| s.on_local_state_change(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let mut view = Self::build_local(
            controller,
            hidden_runtime_ids,
            Box::new(unsubscribe),
            window,
            cx,
        );
        view.watch_local_wallet(cx);
        view.watch_local_model_connections(cx);
        view.on_local_state_change(window, cx);
        view
    }

    pub(in crate::features::chat_session) fn build_local(
        controller: AgentSessionController,
        hidden_runtime_ids: Vec<String>,
        store: Box<dyn FnOnce()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (refresh, mut refreshes) = tokio::sync::mpsc::unbounded_channel::<()>();
        cx.spawn_in(window, async move |this, cx| {
            while refreshes.recv().await.is_some() {
                while refreshes.try_recv().is_ok() {}
                let synced = this.update_in(cx, |s, window, cx| {
                    if let Some((state, view)) = s.read_local_state() {
                        s.sync_local_composer(&state, &view, window, cx);
                        s.sync_local_views(&state, &view, cx);
                    }
                });
                if synced.is_err() {
                    break;
                }
            }
        })
        .detach();
        let local = LocalHostState {
            controller,
            command_target: true,
            hidden_runtime_ids,
            refresh,
            recovery_details_open: false,
            pending_connection_model: None,
            compute: None,
            compute_revision: None,
            compute_access_prompt: false,
            wallet: None,
            compute_poll: None,
            announcement: None,
            payments: false,
            routing: AgentRouting::default(),
            pending_seeded_submission: None,
            staging_seeded_submission: false,
            media_source_root: None,
            #[cfg(feature = "dev-capture")]
            lab: None,
            _store: store,
        };
        Self::with_backend(ConversationBackend::Local(Box::new(local)), None, window, cx)
    }

    pub fn local_controller(&self) -> Option<&AgentSessionController> {
        match &self.backend {
            ConversationBackend::Local(local) => Some(&local.controller),
            ConversationBackend::Port(_) => None,
        }
    }

    pub(in crate::features::chat_session) fn local(&self) -> Option<&LocalHostState> {
        match &self.backend {
            ConversationBackend::Local(local) => Some(local),
            ConversationBackend::Port(_) => None,
        }
    }

    pub(in crate::features::chat_session) fn local_mut(&mut self) -> Option<&mut LocalHostState> {
        match &mut self.backend {
            ConversationBackend::Local(local) => Some(local),
            ConversationBackend::Port(_) => None,
        }
    }

    /// Arms a one-shot launcher handoff (text + optional staged attachments)
    /// that stages references once the local runtime settles and auto-submits.
    pub fn set_seeded_submission(
        &mut self,
        submission: SeededSubmission,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(local) = self.local_mut() else {
            return;
        };
        if submission.attachments.is_empty() {
            local.controller.seed_initial_prompt(&submission.text);
        } else {
            local.pending_seeded_submission = Some(submission);
        }
        self.on_local_state_change(window, cx);
    }

    /// `usePaymentsExperience()`: whether PuppyOne compute is a route.
    pub fn set_payments(&mut self, payments: bool, cx: &mut Context<Self>) {
        let Some(local) = self.local_mut() else {
            return;
        };
        if local.payments != payments {
            local.payments = payments;
            let _ = local.refresh.send(());
            cx.notify();
        }
    }

    /// `hiddenRuntimeIds`.
    pub fn set_hidden_runtime_ids(&mut self, hidden: Vec<String>, cx: &mut Context<Self>) {
        let Some(local) = self.local_mut() else {
            return;
        };
        local.hidden_runtime_ids = hidden;
        let _ = local.refresh.send(());
        cx.notify();
    }

    /// `preferredRuntimeId`, `preferredRoute` from the Workbench item.
    pub fn set_routing(&mut self, routing: AgentRouting, cx: &mut Context<Self>) {
        let Some(local) = self.local_mut() else {
            return;
        };
        if local.routing == routing {
            return;
        }
        local.routing = routing;
        let _ = local.refresh.send(());
        self.apply_local_routing_preferences(cx);
        cx.notify();
    }

    pub(in crate::features::chat_session) fn refresh_local_views(&self) {
        if let Some(local) = self.local() {
            let _ = local.refresh.send(());
        }
    }

    pub(in crate::features::chat_session) fn local_runtime_view(&self, state: &AgentControllerState) -> AgentChatRuntime {
        let hidden = self
            .local()
            .map(|l| l.hidden_runtime_ids.as_slice())
            .unwrap_or(&[]);
        derive_agent_chat_runtime(state, hidden)
    }

    pub(in crate::features::chat_session) fn read_local_state(&self) -> Option<(AgentControllerState, AgentChatViewModel)> {
        let local = self.local()?;
        let state = local.controller.get_snapshot();
        let view = self.local_view_model_from(local, &state);
        Some((state, view))
    }

    pub(in crate::features::chat_session) fn local_view_model_from(
        &self,
        local: &LocalHostState,
        state: &AgentControllerState,
    ) -> AgentChatViewModel {
        chat_view_model(
            state,
            &ChatPolicy {
                hidden_runtime_ids: &local.hidden_runtime_ids,
                presented: self.presented,
                pending_connection_model: local.pending_connection_model.clone(),
                compute: local.compute.as_ref(),
                payments: local.payments,
                compute_access_prompt: local.compute_access_prompt,
                routing: &local.routing,
                runtime_locked: local.controller.binding_locked(),
            },
        )
    }

    pub(in crate::features::chat_session) fn local_retained_info(&self) -> Option<(Option<String>, Runtime, Option<String>, String)> {
        let local = self.local()?;
        let presentation = self.presentation().cloned();
        let state = local.controller.get_snapshot();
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

    pub(in crate::features::chat_session) fn on_local_state_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((state, view)) = self.read_local_state() else {
            return;
        };
        self.sync_local_composer(&state, &view, window, cx);
        if let Some(local) = self.local()
            && local.command_target
            && !state.initialized
            && state.phase == AgentControllerPhase::Idle
        {
            drop(local.controller.retry_or_refresh(false));
        }
        self.apply_local_routing_preferences(cx);
        let Some((state, view)) = self.read_local_state() else {
            return;
        };
        let settling = matches!(
            state.replica_status,
            ReplicaStatus::Stale | ReplicaStatus::Subscribing
        );
        let seeded_ready = self.local().is_some_and(|local| {
            local.pending_seeded_submission.is_some()
                && !local.staging_seeded_submission
                && !settling
                && state.initialized
                && !view.loading
                && pending_preferences(&state, &view.runtime.runtime_models, &local.routing).ready()
                && view.routing_ready
                && state.phase == AgentControllerPhase::Ready
                && !view.unavailable
        });
        if seeded_ready
            && let Some(submission) = self
                .local_mut()
                .and_then(|local| local.pending_seeded_submission.take())
        {
            self.stage_and_submit_seeded(submission, window, cx);
        }
        // The seeded prompt is armed once only: once discovery and routing
        // preferences settle, consume the one-shot flag regardless of whether
        // the runtime is ready; if not ready, it remains as a draft and never
        // fires unexpectedly later.
        let consumed_prompt = self.local().and_then(|local| {
            (local.controller.has_pending_initial_auto_submit()
                && !settling
                && state.initialized
                && !view.loading
                && pending_preferences(&state, &view.runtime.runtime_models, &local.routing).ready())
            .then(|| local.controller.consume_initial_auto_submit())
            .flatten()
        });
        if let Some(prompt) = consumed_prompt
            && view.routing_ready
            && state.phase == AgentControllerPhase::Ready
            && !view.unavailable
        {
            if let Some(local) = self.local_mut() {
                local.compute_access_prompt = false;
            }
            self.transcript.update(cx, |t, _| t.follow_latest());
            if let Some(local) = self.local() {
                drop(local.controller.submit(&prompt));
            }
        }
        if let Some(local) = self.local()
            && local.command_target
            && !local.controller.has_pending_initial_auto_submit()
            && local.pending_seeded_submission.is_none()
            && !local.staging_seeded_submission
            && view.routing_ready
            && state.initialized
            && state.phase == AgentControllerPhase::Ready
            && state.session.is_none()
            && state.session_preparation == AgentSessionPreparation::Idle
        {
            drop(local.controller.prepare_session());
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
        self.sync_local_views(&state, &view, cx);
        #[cfg(feature = "dev-capture")]
        self.apply_lab_state(cx);
        cx.notify();
    }

    pub(in crate::features::chat_session) fn sync_local_composer(
        &mut self,
        state: &AgentControllerState,
        view: &AgentChatViewModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(controller) = self.local().map(|l| l.controller.clone()) else {
            return;
        };
        let input = ComposerInput::of(state, view, |id| controller.get_reference_preview_url(id));
        self.composer
            .update(cx, |c, cx| c.set_input(input, window, cx));
    }

    pub(in crate::features::chat_session) fn sync_local_views(
        &mut self,
        state: &AgentControllerState,
        view: &AgentChatViewModel,
        cx: &mut Context<Self>,
    ) {
        let mut transcript = TranscriptInput::of(state, view);
        let root = self
            .local()
            .map(|l| l.controller.workspace_root().to_owned())
            .unwrap_or_default();
        if !root.is_empty() {
            let root_path = PathBuf::from(&root);
            let needs_open = self.media_source.is_none()
                || self
                    .local()
                    .and_then(|l| l.media_source_root.as_ref())
                    != Some(&root_path);
            let allow_open = self
                .local()
                .is_some_and(|l| l.media_source_root.is_some())
                || self.media_source.is_none();
            if needs_open && allow_open {
                self.media_source = crate::workspace::Workspace::open_with(&root_path, false)
                    .ok()
                    .map(WorkspaceMediaSource::from_workspace);
                if let Some(local) = self.local_mut() {
                    local.media_source_root = Some(root_path.clone());
                }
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

    pub(in crate::features::chat_session) fn local_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .composer
            .update(cx, |input, cx| input.composing(window, cx))
        {
            return;
        }
        let Some((state, view)) = self.read_local_state() else {
            return;
        };
        if !view.routing_ready && view.can_request_compute_access {
            if let Some(local) = self.local_mut() {
                local.compute_access_prompt = true;
            }
            cx.notify();
            return;
        }
        if !can_submit(&state, &view) || !view.routing_ready {
            return;
        }
        if let Some(local) = self.local_mut() {
            local.compute_access_prompt = false;
        }
        self.transcript.update(cx, |t, _| t.follow_latest());
        if let Some(local) = self.local() {
            drop(local.controller.submit(&state.draft));
        }
        cx.notify();
    }

    pub(in crate::features::chat_session) fn local_composer_event(
        &mut self,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(controller) = self.local().map(|l| l.controller.clone()) else {
            return;
        };
        match event {
            ComposerEvent::DraftChanged {
                text,
                mentions,
                removed,
            } => {
                for id in removed {
                    controller.remove_reference(id);
                }
                controller.set_draft_document(text, mentions);
            }
            ComposerEvent::RemoveReference(id) => controller.remove_reference(id),
            ComposerEvent::RetryReference(id) => controller.retry_reference(id),
            ComposerEvent::Submit => self.local_submit(window, cx),
            ComposerEvent::Stop => drop(controller.stop()),
            ComposerEvent::Paste(pasted) => self.paste_local_files(pasted, cx),
            ComposerEvent::PickFiles => self.pick_local_external_files(window, cx),
            ComposerEvent::Command(name) => {
                controller.set_draft_document(&format!("/{name} "), &[])
            }
            ComposerEvent::SetShared(_) | ComposerEvent::SetChatSync(_) => {}
        }
        cx.notify();
    }

    pub(in crate::features::chat_session) fn local_dock_event(&mut self, event: &DockEvent, cx: &mut Context<Self>) {
        let Some(controller) = self.local().map(|l| l.controller.clone()) else {
            return;
        };
        match event {
            DockEvent::Approve { decision, .. } => {
                if let Some(decision) = ApprovalDecision::parse(decision) {
                    drop(controller.resolve_approval(decision));
                }
            }
            DockEvent::Answer(resolution) => drop(controller.resolve_question(resolution.clone())),
        }
        cx.notify();
    }

    pub(in crate::features::chat_session) fn select_local_session_control(
        &mut self,
        id: AgentSessionControlId,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let requires_new = self.local().is_some_and(|local| {
            id == AgentSessionControlId::Model
                && local
                    .controller
                    .requires_new_model_connection_session(Some(&value))
        });
        if requires_new {
            if let Some(local) = self.local_mut() {
                local.pending_connection_model = Some(value);
            }
            self.refresh_local_views();
            cx.notify();
            return;
        }
        self.select_local_routed_control(id, value, cx);
    }

    pub(in crate::features::chat_session) fn apply_local_routing_preferences(&mut self, cx: &mut Context<Self>) {
        let Some((command_target, controller, routing)) = self
            .local()
            .map(|l| (l.command_target, l.controller.clone(), l.routing.clone()))
        else {
            return;
        };
        if !command_target {
            return;
        }
        let state = controller.get_snapshot();
        let runtime = self.local_runtime_view(&state);
        let pending = pending_preferences(&state, &runtime.runtime_models, &routing);
        let preferred_runtime = routing.preferred_runtime_id.clone();
        if state.initialized {
            match state.selected_runtime_id.as_deref() {
                Some(selected) if Some(selected) != preferred_runtime.as_deref() => {
                    cx.emit(UnifiedChatEvent::PreferredRuntime(Some(
                        selected.to_string(),
                    )));
                }
                None if preferred_runtime.is_some() => {
                    let registered = state.inspection.as_ref().is_some_and(|i| {
                        i.runtime_entries().iter().any(|entry| {
                            preferred_runtime.as_deref() == Some(entry.descriptor.id.as_str())
                        })
                    });
                    if state.inspection.is_some() && !registered {
                        cx.emit(UnifiedChatEvent::PreferredRuntime(None));
                    }
                }
                _ => {}
            }
        }
        if pending.model
            && let Some(model) = pending.preferred_model_id.as_deref()
        {
            controller.select_model(Some(model));
        }
        if pending.mode
            && let Some(mode) = routing.preferred_route.mode.clone()
        {
            controller.select_mode(Some(&mode));
        }
        if pending.effort
            && let Some(effort) = pending.preferred_effort.as_deref()
        {
            controller.select_effort(Some(effort));
        }
        if state.initialized
            && state.selected_runtime_id.is_some()
            && state.selected_runtime_id == preferred_runtime
            && pending.ready()
        {
            let current = &routing.preferred_route;
            let next = AgentRoutePreference {
                provider_id: state.selected_provider_id.clone(),
                model_id: state.selected_model.clone(),
                effort: state.selected_effort.clone(),
                mode: state.selected_mode.clone(),
                variant: current.variant.clone(),
            };
            if current != &next {
                cx.emit(UnifiedChatEvent::PreferredRoute(AgentRoutePatch {
                    provider_id: Some(next.provider_id),
                    model_id: Some(next.model_id),
                    effort: Some(next.effort),
                    mode: Some(next.mode),
                    variant: None,
                }));
            }
        }
    }

    fn select_local_routed_control(
        &mut self,
        id: AgentSessionControlId,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let Some((controller, preferred)) = self
            .local()
            .map(|l| (l.controller.clone(), l.routing.preferred_route.clone()))
        else {
            return;
        };
        let state = controller.get_snapshot();
        let route = match id {
            AgentSessionControlId::Model => {
                controller.select_model(Some(&value));
                let runtime = self.local_runtime_view(&state);
                let selected = runtime.runtime_models.iter().find(|m| m.model == value);
                let variants = |model: Option<&Model>| -> Vec<String> {
                    model.and_then(|m| m.variants.clone()).unwrap_or_default()
                };
                let offered = variants(selected);
                let effort = if state.selected_model.as_deref() == Some(value.as_str())
                    && state
                        .selected_effort
                        .as_ref()
                        .is_some_and(|e| offered.contains(e))
                {
                    state.selected_effort.clone()
                } else {
                    selected
                        .and_then(|m| m.default_variant.clone())
                        .or_else(|| offered.first().cloned())
                };
                AgentRoutePreference {
                    provider_id: selected.and_then(|m| m.provider_id.clone()),
                    model_id: Some(value),
                    variant: None,
                    effort,
                    ..preferred
                }
            }
            AgentSessionControlId::Effort => {
                controller.select_effort(Some(&value));
                AgentRoutePreference {
                    provider_id: state.selected_provider_id.clone(),
                    model_id: state.selected_model.clone(),
                    variant: None,
                    effort: Some(value),
                    ..preferred
                }
            }
            AgentSessionControlId::Mode => {
                controller.select_mode(Some(&value));
                AgentRoutePreference {
                    provider_id: state.selected_provider_id.clone(),
                    model_id: state.selected_model.clone(),
                    effort: state.selected_effort.clone(),
                    mode: Some(value),
                    ..preferred
                }
            }
        };
        cx.emit(UnifiedChatEvent::PreferredRoute(
            AgentRoutePatch::replacing(&route),
        ));
    }
}
