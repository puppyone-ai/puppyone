//! Unified capability-driven chat conversation view (`UnifiedChatConversation`)
//! over [`UnifiedSessionController`] (Channel 1) and [`WorkspaceMediaSource`]
//! (Channel 2).
//!
//! Renders Local (`This Computer`), Remote Host (`Other Computer` over `russh`),
//! Cloud Hosted (`cloud-pi`), and Cloud Personal BYO identically through
//! [`ChatSessionShell`] with zero `if is_cloud` / `if is_local` branches.
#![allow(dead_code)]
use super::controller::{UnifiedSessionController, UnifiedSessionState};
use super::presentation::{
    apply_capabilities_to_view_model, build_presentation, build_task_bar,
    controller_state_from_snapshot,
};
use super::ChatSessionShell;
use crate::agent::contract::dto::{DraftReference, PromptMention, ReferenceKind};
use crate::agent::contract::session_port::{AgentSessionPort, InlineAttachment, InputPart};
use crate::features::desktop_agent::{
    AgentChatTabPresentation, AgentChatViewModel, AgentControllerState, ComposerInput,
    ComposerView, CustomSessionPicker, DocksInput, DocksView, EmptyStateView, PickerEvent,
    ProviderNoticesView, SessionPickers, SubmitPrompt, TranscriptEvent, TranscriptInput,
    TranscriptView, WorkspaceMediaSource, can_submit, default_chat_view_model,
};
use crate::ui::resource_drag::ResourceDrag;
use gpui::{prelude::*, *};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Outcome of an optional pre-submit hook (e.g., switching an unstarted Cloud
/// draft into a Personal BYO port or refusing submission when CLI auth is missing).
pub enum BeforeSubmitOutcome {
    Proceed,
    SwitchPort(Arc<dyn AgentSessionPort>),
    Block(Option<String>),
}

/// Optional pre-submit hook evaluated before dispatching a user turn.
pub type BeforeSubmitHook =
    Rc<dyn Fn(&UnifiedSessionState, &mut Window, &mut App) -> BeforeSubmitOutcome>;

/// Optional presentation override for unstarted drafts whose custom picker
/// previews an alternate runtime: `(runtime_label, runtime_icon_key, suppress_compute_wake)`.
pub type DraftRuntimeOverride =
    Rc<dyn Fn(&UnifiedSessionState, &App) -> Option<(String, String, bool)>>;

/// Events emitted by [`UnifiedChatConversation`] to its enclosing workbench item.
#[derive(Clone, Debug)]
pub enum UnifiedChatEvent {
    Presentation,
    OpenFile(String),
    OpenUrl(String),
    ForkTask {
        title: String,
        owner_name: Option<String>,
    },
    ComputeIntent {
        submit: bool,
    },
    OpenModelConnections,
    OpenAccount,
    PreferredRuntime(Option<String>),
    PreferredRoute(crate::features::settings::AgentRoutePatch),
}
impl EventEmitter<UnifiedChatEvent> for UnifiedChatConversation {}

/// Single GPUI chat conversation view driven strictly by
/// [`UnifiedSessionController`] + [`MachineCapabilities`] + Channel 2 media.
pub struct UnifiedChatConversation {
    pub(super) controller: UnifiedSessionController,
    presented: bool,
    media_source: Option<WorkspaceMediaSource>,
    transcript: Entity<TranscriptView>,
    composer: Entity<ComposerView>,
    pickers: Entity<SessionPickers>,
    pub(super) docks: Entity<DocksView>,
    empty_state: Entity<EmptyStateView>,
    pub(super) notices: Entity<ProviderNoticesView>,
    pub(super) diagnostics_open: bool,
    pub(super) draft_references: Vec<DraftReference>,
    pub(super) draft_mentions: Vec<PromptMention>,
    pub(super) draft_images: HashMap<String, InlineAttachment>,
    pub(super) draft_previews: HashMap<String, String>,
    pub(super) next_ref_id: u64,
    pub(super) drop_notice: Option<SharedString>,
    pub(super) last_presentation: Option<AgentChatTabPresentation>,
    pub(super) typing_wake_task: Option<Task<()>>,
    pub(super) typing_wake_emitted: bool,
    loading_reveal_task: Option<Task<()>>,
    loading_reveal_ready: bool,
    before_submit: Option<BeforeSubmitHook>,
    pub(super) draft_runtime_override: Option<DraftRuntimeOverride>,
}

impl UnifiedChatConversation {
    pub fn new(
        controller: UnifiedSessionController,
        changes: async_channel::Receiver<()>,
        media_source: Option<WorkspaceMediaSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn_in(window, async move |this, cx| {
            while changes.recv().await.is_ok() {
                // Coalesce burst wakes into one view refresh.
                while changes.try_recv().is_ok() {}
                if this
                    .update_in(cx, |s, window, cx| s.on_state_change(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let transcript = cx.new(TranscriptView::new);
        cx.subscribe(&transcript, |_, _, event, cx| match event {
            TranscriptEvent::OpenFile(path) => cx.emit(UnifiedChatEvent::OpenFile(path.clone())),
            TranscriptEvent::OpenUrl(url) => cx.emit(UnifiedChatEvent::OpenUrl(url.clone())),
        })
        .detach();
        let pickers = cx.new(|cx| SessionPickers::new(window, cx));
        cx.subscribe(&pickers, |s: &mut Self, _, event, cx| match event {
            PickerEvent::Select { id, value } => {
                use crate::features::desktop_agent::AgentSessionControlId;
                match id {
                    AgentSessionControlId::Model => {
                        s.controller.set_controls(Some(value.clone()), None, None)
                    }
                    AgentSessionControlId::Effort => {
                        s.controller.set_controls(None, Some(value.clone()), None)
                    }
                    AgentSessionControlId::Mode => {
                        s.controller.set_controls(None, None, Some(value.clone()))
                    }
                }
                cx.notify();
            }
        })
        .detach();
        let composer = cx.new(|cx| ComposerView::new(pickers.clone(), window, cx));
        cx.subscribe_in(&composer, window, |s, _, event, window, cx| {
            s.composer_event(event, window, cx)
        })
        .detach();
        let docks = cx.new(|_| DocksView::default());
        cx.subscribe(&docks, |s: &mut Self, _, event, cx| s.dock_event(event, cx))
            .detach();
        let mut view = Self {
            controller,
            presented: true,
            media_source,
            transcript,
            composer,
            pickers,
            docks,
            empty_state: cx.new(|_| EmptyStateView::default()),
            notices: cx.new(|_| ProviderNoticesView::default()),
            diagnostics_open: false,
            draft_references: Vec::new(),
            draft_mentions: Vec::new(),
            draft_images: HashMap::new(),
            draft_previews: HashMap::new(),
            next_ref_id: 1,
            drop_notice: None,
            last_presentation: None,
            typing_wake_task: None,
            typing_wake_emitted: false,
            loading_reveal_task: None,
            loading_reveal_ready: false,
            before_submit: None,
            draft_runtime_override: None,
        };
        view.on_state_change(window, cx);
        view
    }

    pub fn controller(&self) -> &UnifiedSessionController {
        &self.controller
    }

    pub fn media_source(&self) -> Option<&WorkspaceMediaSource> {
        self.media_source.as_ref()
    }

    pub fn presentation(&self) -> Option<&AgentChatTabPresentation> {
        self.last_presentation.as_ref()
    }

    pub fn staged_image_count(&self) -> usize {
        self.draft_images.len()
    }

    pub fn drop_notice(&self) -> Option<&SharedString> {
        self.drop_notice.as_ref()
    }

    pub fn set_custom_picker(
        &mut self,
        picker: Option<CustomSessionPicker>,
        cx: &mut Context<Self>,
    ) {
        self.composer
            .update(cx, |c, cx| c.set_custom_picker(picker, cx));
    }

    pub fn set_before_submit_hook(&mut self, hook: Option<BeforeSubmitHook>) {
        self.before_submit = hook;
    }

    pub fn set_draft_runtime_override(&mut self, hook: Option<DraftRuntimeOverride>) {
        self.draft_runtime_override = hook;
    }

    pub fn refresh_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.on_state_change(window, cx);
    }

    pub fn set_media_source(
        &mut self,
        source: Option<WorkspaceMediaSource>,
        cx: &mut Context<Self>,
    ) {
        if self.media_source == source {
            return;
        }
        self.media_source = source;
        let (_, state, view) = self.read_state_with_cx(cx);
        let mut transcript = TranscriptInput::of(&state, &view);
        transcript.media_source = self.media_source.clone();
        self.transcript
            .update(cx, |t, cx| t.set_input(transcript, cx));
        cx.notify();
    }

    pub fn set_presentation(
        &mut self,
        presented: bool,
        _command_target: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.presented != presented {
            self.presented = presented;
            self.on_state_change(window, cx);
        }
    }

    pub fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |c, cx| c.focus(window, cx));
    }

    pub(super) fn read_state(&self) -> (UnifiedSessionState, AgentControllerState, AgentChatViewModel) {
        self.read_state_inner(None)
    }

    fn read_state_with_cx(
        &self,
        cx: &App,
    ) -> (UnifiedSessionState, AgentControllerState, AgentChatViewModel) {
        self.read_state_inner(Some(cx))
    }

    fn read_state_inner(
        &self,
        cx: Option<&App>,
    ) -> (UnifiedSessionState, AgentControllerState, AgentChatViewModel) {
        let mut snapshot = self.controller.snapshot();
        if let (Some(cx), Some(override_fn)) = (cx, self.draft_runtime_override.as_ref())
            && let Some((label, icon, _)) = override_fn(&snapshot, cx)
        {
            snapshot.runtime_label_override = Some(label);
            snapshot.runtime_icon_override = Some(icon);
        }
        let mut state = controller_state_from_snapshot(&snapshot, self.controller.projection());
        state.references = self.draft_references.clone();
        state.draft_mentions = self.draft_mentions.clone();
        let mut view = default_chat_view_model(&state, self.presented);
        apply_capabilities_to_view_model(&mut view, &snapshot, self.loading_reveal_ready);
        (snapshot, state, view)
    }

    fn sync_loading_reveal(
        &mut self,
        loading_empty: bool,
        delay_ms: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if delay_ms == 0 || !loading_empty {
            self.loading_reveal_task = None;
            self.loading_reveal_ready = false;
            return;
        }
        if self.loading_reveal_ready || self.loading_reveal_task.is_some() {
            return;
        }
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay_ms))
                .await;
            let _ = this.update_in(cx, |s, window, cx| {
                s.loading_reveal_task = None;
                let snap = s.controller.snapshot();
                if snap.loading && snap.is_empty_conversation() {
                    s.loading_reveal_ready = true;
                    s.on_state_change(window, cx);
                }
            });
        });
        self.loading_reveal_task = Some(task);
    }

    pub(super) fn on_state_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let initial = self.controller.snapshot();
        let loading_empty = initial.loading && initial.is_empty_conversation();
        self.sync_loading_reveal(
            loading_empty,
            initial.capabilities.delayed_loading_reveal_ms,
            window,
            cx,
        );
        if initial.draft.is_empty() && !self.draft_mentions.is_empty() {
            self.draft_references.retain(|r| {
                r.kind == ReferenceKind::StagedAttachment && self.draft_images.contains_key(&r.id)
            });
            self.draft_mentions.clear();
        }
        let (snapshot, state, view) = self.read_state_with_cx(cx);
        let caps = &snapshot.capabilities;
        let mut composer =
            ComposerInput::of(&state, &view, |id| self.draft_previews.get(id).cloned());
        let can_choose_visibility = snapshot.session_id.is_none()
            && snapshot.is_empty_conversation()
            && !snapshot.submitting;
        composer.team_visibility = (can_choose_visibility
            && snapshot.is_team_context()
            && !snapshot.is_teammate_readonly())
        .then_some(snapshot.shared);
        composer.show_runtime_badge = !caps.supports_provider_picker();
        composer.accepts_files =
            (caps.attachments.images || caps.attachments.files) && !snapshot.is_teammate_readonly();
        composer.accepts_resource_drop = !snapshot.is_teammate_readonly();
        composer.inline_only_references = false;
        if !self.draft_images.is_empty()
            && !view.composer_disabled
            && !view.running
            && !view.read_only
            && view.routing_ready
        {
            composer.submittable = true;
        }
        self.composer
            .update(cx, |c, cx| c.set_input(composer, window, cx));

        let presentation = build_presentation(&snapshot);
        if self.last_presentation.as_ref() != Some(&presentation) {
            self.last_presentation = Some(presentation);
            cx.emit(UnifiedChatEvent::Presentation);
        }
        let mut transcript = TranscriptInput::of(&state, &view);
        transcript.media_source = self.media_source.clone();
        self.transcript
            .update(cx, |t, cx| t.set_input(transcript, cx));
        let docks = DocksInput::of(&state, &view);
        self.docks.update(cx, |d, cx| d.set_input(docks, cx));
        self.empty_state.update(cx, |e, cx| {
            e.set_runtime(
                view.runtime.runtime_icon_key.clone(),
                view.runtime.runtime_label.clone(),
                cx,
            )
        });
        self.notices
            .update(cx, |n, cx| n.set_projection(&state.projection, cx));
        cx.notify();
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .composer
            .update(cx, |input, cx| input.composing(window, cx))
        {
            return;
        }
        let (snapshot, state, view) = self.read_state_with_cx(cx);
        let has_images = !self.draft_images.is_empty();
        let allowed = can_submit(&state, &view)
            || (has_images && !view.composer_disabled && !view.running && !view.read_only);
        if !allowed || !view.routing_ready {
            return;
        }
        if let Some(hook) = self.before_submit.clone() {
            match hook(&snapshot, window, cx) {
                BeforeSubmitOutcome::Proceed => {}
                BeforeSubmitOutcome::SwitchPort(next_port) => {
                    self.controller.switch_port(next_port);
                }
                BeforeSubmitOutcome::Block(notice) => {
                    self.drop_notice = notice.map(SharedString::from);
                    cx.notify();
                    return;
                }
            }
        }
        let mut parts = Vec::new();
        if !state.draft.trim().is_empty() {
            parts.push(InputPart::Text {
                text: state.draft.clone(),
            });
        }
        for reference in &self.draft_references {
            if let Some(att) = self.draft_images.get(&reference.id) {
                parts.push(InputPart::Attachment(att.clone()));
            } else if let Some(rel) = reference.relative_path.as_deref() {
                parts.push(InputPart::WorkspaceMention {
                    relative_path: rel.to_owned(),
                    display_name: Some(reference.display_name.clone()),
                });
            }
        }
        self.drop_notice = None;
        self.typing_wake_task = None;
        if self.controller.capabilities().supports_compute_wake
            && !self.controller.has_live_compute()
        {
            cx.emit(UnifiedChatEvent::ComputeIntent { submit: true });
        }
        self.transcript.update(cx, |t, _| t.follow_latest());
        self.draft_references.clear();
        self.draft_mentions.clear();
        self.draft_images.clear();
        self.draft_previews.clear();
        if let Err(err) = self.controller.submit(parts) {
            self.drop_notice = Some(err.message.into());
        }
        self.on_state_change(window, cx);
    }
}

impl Render for UnifiedChatConversation {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (snapshot, _, view) = self.read_state_with_cx(cx);
        let header = build_task_bar(&snapshot);
        let status_items = if view.show_status {
            self.build_status_items(&snapshot, cx)
        } else {
            Vec::new()
        };
        let empty = view.show_ready_empty_state.then(|| {
            div()
                .debug_selector(|| "agent-empty-state".into())
                .absolute()
                .inset_0()
                .child(self.empty_state.clone())
                .into_any_element()
        });
        let (dock_banners, footer) = if view.read_only {
            (Vec::new(), self.build_readonly_dock(&snapshot, cx))
        } else {
            (
                self.build_dock_banners(&snapshot, &view, cx),
                self.composer.clone().into_any_element(),
            )
        };
        ChatSessionShell::new(self.transcript.clone())
            .header(header)
            .status_items(status_items)
            .empty_state(empty)
            .dock_banners(dock_banners)
            .footer(Some(footer))
            .build(cx)
            .on_action(cx.listener(|s, _: &SubmitPrompt, window, cx| s.submit(window, cx)))
            .on_drop(
                cx.listener(|s, drag: &ResourceDrag, window, cx| {
                    s.drop_resources(drag, window, cx)
                }),
            )
    }
}
