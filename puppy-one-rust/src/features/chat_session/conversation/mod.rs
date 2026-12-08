//! Unified capability-driven chat conversation view (`UnifiedChatConversation`)
//! rendering Local (`This Computer` / `po-agent`), Remote Host (`Other Computer`
//! over `russh`), Cloud Hosted (`cloud-pi`), and Cloud Personal BYO identically
//! through [`ChatSessionShell`] — with zero legacy in-panel launcher.
#![allow(dead_code)]
mod composer_slots;
mod engine;
mod ingestion;
mod readonly_dock;
mod shell;
mod status;
mod status_card;
mod task_bar;

pub use engine::legacy_local_chat;
pub use composer_slots::{
    ChatSyncState, ChatSyncToggle, PrimaryActionState, VisibilityToggle, composer_primary_button,
    composer_runtime_badge,
};
pub use readonly_dock::ReadOnlyTaskDock;
pub use shell::ChatSessionShell;
pub use status_card::{DiagnosticsBlock, StatusCard, StatusTone, reconnecting_notice};
pub use task_bar::{TaskBar, TaskBarStatus, TaskOwner, TaskVisibility};

use super::SubmitPrompt;
use super::session::{UnifiedSessionController, UnifiedSessionState};
use engine::{EngineChat, LocalHostState as DirectEngine};
use super::presentation::{
    AgentChatTabPresentation, apply_capabilities_to_view_model, build_presentation, build_task_bar,
    controller_state_from_snapshot,
};
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::agent::contract::dto::{DraftReference, PromptMention, ReferenceKind};
use crate::agent::contract::session_port::{
    AgentSessionPort, InlineAttachment, InputPart, SessionClosePolicy,
};
use crate::features::agent_bench::CloseDecision;
use crate::features::chat_session::{
    AgentChatViewModel, AgentSessionControlId, ChatMessageOrigin, ComposerInput, ComposerView,
    CustomSessionPicker, DocksInput, DocksView, EmptyStateView, PickerEvent, ProviderNoticesView,
    SessionPickers, TranscriptEvent, TranscriptInput, TranscriptView, WorkspaceMediaSource,
    can_submit, default_chat_view_model,
};
use crate::features::desktop_agent::AgentControllerState;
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

/// Optional hook (Cloud built-in sessions only) supplying chat-app thread sync
/// state and per-run IM speaker attribution without coupling `chat_session` UI
/// to `features::cloud`.
pub type ChatSyncProvider =
    Rc<dyn Fn(&str, &App) -> (Option<ChatSyncState>, HashMap<String, ChatMessageOrigin>)>;

/// Optional callback invoked when the user toggles the composer chat sync pill.
pub type ChatSyncToggleHook = Rc<dyn Fn(&str, bool, &mut Window, &mut App)>;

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

/// Active session backend driving [`UnifiedChatConversation`].
pub(in crate::features::chat_session) enum ConversationBackend {
    /// The session client over the machine's `AgentSessionPort`: this
    /// computer, Cloud Hosted, Cloud Personal BYO, Remote Host, tests.
    Port(UnifiedSessionController),
    /// Legacy: this computer's engine driven directly, behind
    /// `PUPPYONE_LEGACY_LOCAL_CHAT=1` until the port path has been compared.
    Local(Box<DirectEngine>),
}

/// Single GPUI chat conversation view for every PuppyOne machine and runtime.
pub struct UnifiedChatConversation {
    pub(in crate::features::chat_session) backend: ConversationBackend,
    pub(in crate::features::chat_session) presented: bool,
    pub(in crate::features::chat_session) media_source: Option<WorkspaceMediaSource>,
    pub(in crate::features::chat_session) transcript: Entity<TranscriptView>,
    pub(in crate::features::chat_session) composer: Entity<ComposerView>,
    pub(in crate::features::chat_session) pickers: Entity<SessionPickers>,
    pub(in crate::features::chat_session) docks: Entity<DocksView>,
    pub(in crate::features::chat_session) empty_state: Entity<EmptyStateView>,
    pub(in crate::features::chat_session) notices: Entity<ProviderNoticesView>,
    pub(in crate::features::chat_session) diagnostics_open: bool,
    pub(in crate::features::chat_session) draft_references: Vec<DraftReference>,
    pub(in crate::features::chat_session) draft_mentions: Vec<PromptMention>,
    pub(in crate::features::chat_session) draft_images: HashMap<String, InlineAttachment>,
    pub(in crate::features::chat_session) draft_previews: HashMap<String, String>,
    pub(in crate::features::chat_session) next_ref_id: u64,
    pub(in crate::features::chat_session) drop_notice: Option<SharedString>,
    pub(in crate::features::chat_session) last_presentation: Option<AgentChatTabPresentation>,
    pub(in crate::features::chat_session) typing_wake_task: Option<Task<()>>,
    pub(in crate::features::chat_session) typing_wake_emitted: bool,
    loading_reveal_task: Option<Task<()>>,
    loading_reveal_ready: bool,
    before_submit: Option<BeforeSubmitHook>,
    pub(in crate::features::chat_session) draft_runtime_override: Option<DraftRuntimeOverride>,
    /// What the chat keeps beside a session that reports its whole state.
    pub(in crate::features::chat_session) engine: EngineChat,
    /// Asks for the composer and views to be synced again on the next turn
    /// of the loop.
    pub(in crate::features::chat_session) refresh: tokio::sync::mpsc::UnboundedSender<()>,
    /// Tests and captures: the engine behind a port-backed local chat.
    #[cfg(any(test, feature = "dev-capture"))]
    pub(in crate::features::chat_session) fixture_engine:
        Option<crate::features::desktop_agent::AgentSessionController>,
    chat_sync_provider: Option<ChatSyncProvider>,
    pub(in crate::features::chat_session) chat_sync_toggle: Option<ChatSyncToggleHook>,
}

impl UnifiedChatConversation {
    /// Creates a unified chat conversation backed by [`UnifiedSessionController`]
    /// over any [`AgentSessionPort`] (Cloud Hosted, Cloud BYO, Remote Host).
    pub fn new(
        controller: UnifiedSessionController,
        changes: async_channel::Receiver<()>,
        media_source: Option<WorkspaceMediaSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn_in(window, async move |this, cx| {
            while changes.recv().await.is_ok() {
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
        let mut view = Self::with_backend(
            ConversationBackend::Port(controller),
            media_source,
            window,
            cx,
        );
        if view.has_engine() {
            view.start_engine_watchers(cx);
        }
        view.on_state_change(window, cx);
        view
    }

    /// A chat over `port` (with no saved session to restore).
    pub fn over_port(
        port: Arc<dyn AgentSessionPort>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (wake, changes) = crate::wake::Wake::channel();
        let controller = UnifiedSessionController::new(port, None, None, wake);
        Self::new(controller, changes, None, window, cx)
    }

    pub(in crate::features::chat_session) fn with_backend(
        backend: ConversationBackend,
        media_source: Option<WorkspaceMediaSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let refresh = Self::engine_refresh_loop(window, cx);
        let transcript = cx.new(TranscriptView::new);
        cx.subscribe(&transcript, |_, _, event, cx| match event {
            TranscriptEvent::OpenFile(path) => cx.emit(UnifiedChatEvent::OpenFile(path.clone())),
            TranscriptEvent::OpenUrl(url) => cx.emit(UnifiedChatEvent::OpenUrl(url.clone())),
        })
        .detach();
        let pickers = cx.new(|cx| SessionPickers::new(window, cx));
        cx.subscribe(&pickers, |s: &mut Self, _, event, cx| match event {
            PickerEvent::Select { id, value } => {
                if s.has_engine() {
                    s.select_engine_session_control(*id, value.clone(), cx);
                } else if let Some(ctrl) = s.port_controller() {
                    match id {
                        AgentSessionControlId::Model => {
                            ctrl.set_controls(Some(value.clone()), None, None)
                        }
                        AgentSessionControlId::Effort => {
                            ctrl.set_controls(None, Some(value.clone()), None)
                        }
                        AgentSessionControlId::Mode => {
                            ctrl.set_controls(None, None, Some(value.clone()))
                        }
                    }
                    cx.notify();
                }
            }
        })
        .detach();
        cx.observe(&pickers, |_, _, cx| cx.notify()).detach();
        let composer = cx.new(|cx| ComposerView::new(pickers.clone(), window, cx));
        cx.subscribe_in(&composer, window, |s, _, event, window, cx| {
            if s.has_engine() {
                s.engine_composer_event(event, window, cx);
            } else {
                s.composer_event(event, window, cx);
            }
        })
        .detach();
        let docks = cx.new(|_| DocksView::default());
        cx.subscribe(&docks, |s: &mut Self, _, event, cx| {
            if s.has_engine() {
                s.engine_dock_event(event, cx);
            } else {
                s.dock_event(event, cx);
            }
        })
        .detach();
        Self {
            backend,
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
            engine: EngineChat {
                command_target: true,
                ..EngineChat::default()
            },
            refresh,
            #[cfg(any(test, feature = "dev-capture"))]
            fixture_engine: None,
            chat_sync_provider: None,
            chat_sync_toggle: None,
        }
    }

    /// Legacy: the chat drives this computer's engine directly.
    pub fn is_local(&self) -> bool {
        matches!(self.backend, ConversationBackend::Local(_))
    }

    /// The machine stages the draft's files itself
    /// (`AttachmentCapabilities::staging`).
    pub(in crate::features::chat_session) fn stages_references(&self) -> bool {
        match &self.backend {
            ConversationBackend::Local(_) => true,
            ConversationBackend::Port(client) => client.capabilities().attachments.staging,
        }
    }

    pub fn set_chat_sync_hooks(
        &mut self,
        provider: ChatSyncProvider,
        on_toggle: ChatSyncToggleHook,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chat_sync_provider = Some(provider);
        self.chat_sync_toggle = Some(on_toggle);
        self.on_state_change(window, cx);
    }

    pub fn refresh_chat_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_sync_provider.is_some() {
            self.on_state_change(window, cx);
        }
    }

    pub fn port_controller(&self) -> Option<&UnifiedSessionController> {
        match &self.backend {
            ConversationBackend::Port(ctrl) => Some(ctrl),
            ConversationBackend::Local(_) => None,
        }
    }

    pub fn controller(&self) -> &UnifiedSessionController {
        self.port_controller()
            .expect("UnifiedChatConversation::controller() requires a Port-backed conversation")
    }

    pub fn media_source(&self) -> Option<&WorkspaceMediaSource> {
        self.media_source.as_ref()
    }

    pub fn presentation(&self) -> Option<&AgentChatTabPresentation> {
        self.last_presentation.as_ref()
    }

    pub fn retained_info(&self) -> (Option<String>, Runtime, Option<String>, String) {
        if let Some(info) = self.engine_retained_info() {
            return info;
        }
        let presentation = self.presentation().cloned();
        let snap = self.controller().snapshot();
        (
            snap.selected_provider_id,
            presentation
                .as_ref()
                .and_then(|p| p.runtime_icon_key.as_deref())
                .and_then(Runtime::from_icon_key)
                .unwrap_or(Runtime::PuppyOne),
            presentation.as_ref().and_then(|p| p.session_id.clone()),
            presentation.map(|p| p.title).unwrap_or_default(),
        )
    }

    pub fn close_decision(&self) -> CloseDecision {
        if self.has_engine() {
            let running = self.presentation().is_some_and(|p| p.running);
            return if running {
                CloseDecision::Confirm
            } else {
                CloseDecision::Close
            };
        }
        let snap = self.controller().snapshot();
        match snap.capabilities.close_policy {
            SessionClosePolicy::AlwaysAllow => CloseDecision::Close,
            SessionClosePolicy::BlockWhileUnconfirmed => {
                if snap.can_release {
                    CloseDecision::Close
                } else {
                    CloseDecision::Blocked
                }
            }
            SessionClosePolicy::ConfirmWhileRunning => {
                if snap.running() || snap.submitting {
                    CloseDecision::Confirm
                } else {
                    CloseDecision::Close
                }
            }
        }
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
        self.engine.media_source_root = None;
        if let Some((state, view)) = self.read_engine_state() {
            self.sync_engine_views(&state, &view, cx);
            cx.notify();
            return;
        }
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
        command_target: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_engine() {
            if self.presented == presented && self.engine.command_target == command_target {
                return;
            }
            self.presented = presented;
            self.engine.command_target = command_target;
            self.on_state_change(window, cx);
            return;
        }
        if self.presented != presented {
            self.presented = presented;
            self.on_state_change(window, cx);
        }
    }

    pub fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |c, cx| c.focus(window, cx));
    }

    pub(in crate::features::chat_session) fn read_state(&self) -> (UnifiedSessionState, AgentControllerState, AgentChatViewModel) {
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
        let ctrl = self.controller();
        let mut snapshot = ctrl.snapshot();
        if let (Some(cx), Some(override_fn)) = (cx, self.draft_runtime_override.as_ref())
            && let Some((label, icon, _)) = override_fn(&snapshot, cx)
        {
            snapshot.runtime_label_override = Some(label);
            snapshot.runtime_icon_override = Some(icon);
        }
        let mut state = controller_state_from_snapshot(&snapshot, ctrl.projection());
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
                if let Some(ctrl) = s.port_controller() {
                    let snap = ctrl.snapshot();
                    if snap.loading && snap.is_empty_conversation() {
                        s.loading_reveal_ready = true;
                        s.on_state_change(window, cx);
                    }
                }
            });
        });
        self.loading_reveal_task = Some(task);
    }

    pub(in crate::features::chat_session) fn on_state_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_engine() {
            self.on_engine_state_change(window, cx);
            return;
        }
        let Some(initial) = self.port_controller().map(UnifiedSessionController::snapshot) else {
            return;
        };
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
        let (chat_sync, chat_run_origins) = if let (Some(provider), Some(sid)) =
            (&self.chat_sync_provider, snapshot.session_id.as_deref())
        {
            provider(sid, cx)
        } else {
            (None, HashMap::new())
        };
        composer.chat_sync = chat_sync;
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
        transcript.chat_run_origins = chat_run_origins;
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
        if self.has_engine() {
            self.engine_submit(window, cx);
            return;
        }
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
                    self.controller().switch_port(next_port);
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
        let ctrl = self.controller().clone();
        if ctrl.capabilities().supports_compute_wake && !ctrl.has_live_compute() {
            cx.emit(UnifiedChatEvent::ComputeIntent { submit: true });
        }
        self.transcript.update(cx, |t, _| t.follow_latest());
        self.draft_references.clear();
        self.draft_mentions.clear();
        self.draft_images.clear();
        self.draft_previews.clear();
        if let Err(err) = ctrl.submit(parts) {
            self.drop_notice = Some(err.message.into());
        }
        self.on_state_change(window, cx);
    }
}

impl Render for UnifiedChatConversation {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (header, status_items, show_empty, dock_banners, footer, show_dock, announcer) =
            if let Some((state, view)) = self.read_engine_state() {
                let status_items = if view.show_status {
                    self.build_engine_status_items(&state, &view, cx)
                } else {
                    Vec::new()
                };
                let dock_banners = if !view.startup_loading {
                    self.build_engine_dock_banners(&state, &view, cx)
                } else {
                    Vec::new()
                };
                let announcer = self
                    .engine
                    .announcement
                    .clone()
                    .map(|text| {
                        let selector = format!("agent-announcer:{text}");
                        div()
                            .id("agent-announcer")
                            .role(Role::Status)
                            .aria_label(text)
                            .test_support()
                            .debug_selector(move || selector)
                            .absolute()
                            .size_0()
                            .overflow_hidden()
                            .into_any_element()
                    });
                (
                    None,
                    status_items,
                    view.show_ready_empty_state,
                    dock_banners,
                    self.composer.clone().into_any_element(),
                    !view.startup_loading,
                    announcer,
                )
            } else {
                let (snapshot, _, view) = self.read_state_with_cx(cx);
                let header = build_task_bar(&snapshot);
                let status_items = if view.show_status {
                    self.build_status_items(&snapshot, cx)
                } else {
                    Vec::new()
                };
                let (dock_banners, footer) = if view.read_only {
                    (Vec::new(), self.build_readonly_dock(&snapshot, cx))
                } else {
                    (
                        self.build_dock_banners(&snapshot, &view, cx),
                        self.composer.clone().into_any_element(),
                    )
                };
                (
                    header,
                    status_items,
                    view.show_ready_empty_state,
                    dock_banners,
                    footer,
                    true,
                    None,
                )
            };

        let empty = show_empty.then(|| {
            div()
                .debug_selector(|| "agent-empty-state".into())
                .absolute()
                .inset_0()
                .child(self.empty_state.clone())
                .into_any_element()
        });

        ChatSessionShell::new(self.transcript.clone())
            .header(header)
            .status_items(status_items)
            .empty_state(empty)
            .dock_banners(dock_banners)
            .footer(Some(footer))
            .show_dock(show_dock)
            .announcer(announcer)
            .build(cx)
            .on_action(cx.listener(|s, _: &SubmitPrompt, window, cx| s.submit(window, cx)))
            .on_drop(cx.listener(|s, paths: &ExternalPaths, window, cx| {
                if s.stages_references() {
                    s.add_staged_external_paths(paths.paths().to_vec(), cx);
                    s.focus_composer(window, cx);
                }
            }))
            .on_drop(
                cx.listener(|s, drag: &ResourceDrag, window, cx| {
                    if s.stages_references() {
                        if s.drop_staged_resources(drag, cx) {
                            s.focus_composer(window, cx);
                        }
                    } else {
                        s.drop_resources(drag, window, cx);
                    }
                }),
            )
    }
}
