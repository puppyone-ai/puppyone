//! The chat conversation (`UnifiedChatConversation`), one for every machine
//! (this computer, another computer, Cloud, a personal Cloud Agent): it
//! reads the session through its client, renders it through
//! [`ChatSessionShell`] and acts through the client. There is one flow:
//! read the session ([`ChatRead`]), drive what it asks of the chat
//! (`setup`), sync the composer and views, render. What differs between
//! machines is said by their capabilities and status, never by their kind.
mod banners;
mod composer_slots;
pub(crate) mod computers;
mod events;
mod ingestion;
mod readonly_dock;
mod routing;
mod seeded;
mod setup;
mod shell;
mod status;
mod status_card;
mod task_bar;
mod views;

pub use composer_slots::{
    ChatSyncState, ChatSyncToggle, PrimaryActionState, VisibilityToggle, composer_primary_button,
    composer_runtime_badge,
};
pub use readonly_dock::ReadOnlyTaskDock;
pub use shell::ChatSessionShell;
pub use status_card::{DiagnosticsBlock, StatusCard, StatusTone, reconnecting_notice};
pub use task_bar::{TaskBar, TaskBarStatus, TaskOwner, TaskVisibility};

use super::SubmitPrompt;
use super::presentation::{
    AgentChatTabPresentation, agent_state, build_task_bar, chat_view, show_chat_dock,
    tab_presentation,
};
use super::session::{UnifiedSessionController, UnifiedSessionState};
use crate::agent::contract::provider_catalog::{ProviderId, resolve_provider_id_or_keep};
use crate::agent::contract::session_port::{
    AgentControllerState, AgentSessionPort, SessionClosePolicy,
};
use crate::features::agent_bench::CloseDecision;
use crate::features::chat_session::domain::turn_wait::quiet_turn;
use crate::features::chat_session::{
    AgentChatViewModel, ChatMessageOrigin, ComposerView, CustomSessionPicker, DocksView,
    EmptyStateView, PickerEvent, ProviderNoticesView, SessionPickers, TranscriptEvent,
    TranscriptView, WorkspaceMediaSource,
};
use crate::ui::resource_drag::ResourceDrag;
use gpui::{prelude::*, *};
use setup::ChatSetup;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// Outcome of an optional pre-submit hook (e.g., switching an unstarted Cloud
/// draft into a chat of the computer's own CLI, or holding a send while that
/// CLI is not signed in there).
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
    /// The local controller accepted the user's prompt, not an incoming run update.
    Submitted,
    Presentation,
    PrivateCloudChat,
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

/// The chat's session at one moment: the client's snapshot, the Agent state
/// rendered from it and its view model.
pub(in crate::features::chat_session) struct ChatRead {
    pub session: UnifiedSessionState,
    pub agent: AgentControllerState,
    pub view: AgentChatViewModel,
}

/// Single GPUI chat conversation view for every PuppyOne machine and runtime:
/// it reaches the machine only through its session client.
pub struct UnifiedChatConversation {
    pub(super) skin: std::sync::Arc<crate::features::ui_templates::Skin>,
    // The session can outlive its tab. Cancel its foreground listener when
    // the view goes away, even if the machine sends no further updates.
    _session_listener: Task<()>,
    pub(in crate::features::chat_session) session: UnifiedSessionController,
    pub(in crate::features::chat_session) presented: bool,
    pub(in crate::features::chat_session) media_source: Option<WorkspaceMediaSource>,
    pub(in crate::features::chat_session) transcript: Entity<TranscriptView>,
    pub(in crate::features::chat_session) composer: Entity<ComposerView>,
    pub(in crate::features::chat_session) pickers: Entity<SessionPickers>,
    pub(in crate::features::chat_session) docks: Entity<DocksView>,
    pub(in crate::features::chat_session) empty_state: Entity<EmptyStateView>,
    pub(in crate::features::chat_session) notices: Entity<ProviderNoticesView>,
    pub(super) computer: computers::DraftComputer,
    pub(in crate::features::chat_session) drop_notice: Option<SharedString>,
    pub(in crate::features::chat_session) last_presentation: Option<AgentChatTabPresentation>,
    pub(in crate::features::chat_session) typing_wake_task: Option<Task<()>>,
    pub(in crate::features::chat_session) typing_wake_emitted: bool,
    loading_reveal_task: Option<Task<()>>,
    loading_reveal_ready: bool,
    // Presentation only. The port remains bound to the grant, never this label.
    place_prompt: Option<String>,
    creative: bool,
    before_submit: Option<BeforeSubmitHook>,
    pub(in crate::features::chat_session) draft_runtime_override: Option<DraftRuntimeOverride>,
    /// What the chat keeps beside its session and the work it drives for it.
    pub(in crate::features::chat_session) setup: ChatSetup,
    /// Asks for the composer and views to be synced again on the next turn
    /// of the loop.
    pub(in crate::features::chat_session) refresh: tokio::sync::mpsc::UnboundedSender<()>,
    /// Tests and captures: the engine behind a recorded local chat (the
    /// fixture knows its type; the chat does not).
    #[cfg(feature = "dev-capture")]
    pub(in crate::features::chat_session) fixture_engine: Option<Rc<dyn std::any::Any>>,
    chat_sync_provider: Option<ChatSyncProvider>,
    pub(in crate::features::chat_session) chat_sync_toggle: Option<ChatSyncToggleHook>,
}

impl UnifiedChatConversation {
    pub(crate) fn session_menu_skin(&self) -> std::sync::Arc<crate::features::ui_templates::Skin> {
        self.skin.clone()
    }
    pub(super) fn apply_skin(
        &mut self,
        skin: std::sync::Arc<crate::features::ui_templates::Skin>,
        cx: &mut Context<Self>,
    ) {
        self.transcript
            .update(cx, |view, cx| view.set_skin(skin.clone(), cx));
        self.composer
            .update(cx, |view, cx| view.set_skin(skin.clone(), cx));
        self.docks
            .update(cx, |view, cx| view.set_column(skin.width(), cx));
        self.skin = skin;
        cx.notify();
    }

    /// Creates a unified chat conversation backed by [`UnifiedSessionController`]
    /// over any [`AgentSessionPort`] (Cloud Hosted, cloud computer, Remote Host).
    pub fn new(
        controller: UnifiedSessionController,
        changes: async_channel::Receiver<()>,
        media_source: Option<WorkspaceMediaSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_prompt(controller, changes, media_source, None, window, cx)
    }

    pub(crate) fn new_with_prompt(
        controller: UnifiedSessionController,
        changes: async_channel::Receiver<()>,
        media_source: Option<WorkspaceMediaSource>,
        place_prompt: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let listener = cx.spawn_in(window, async move |this, cx| {
            while changes.recv().await.is_ok() {
                while changes.try_recv().is_ok() {}
                if this
                    .update_in(cx, |s, window, cx| s.on_state_change(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut view = Self::with_session(controller, listener, media_source, window, cx);
        view.place_prompt = place_prompt;
        if view.reports_agent_state() {
            view.start_setup_watchers(cx);
        }
        view.on_state_change(window, cx);
        view
    }

    /// A chat over `port`, optionally carrying an unsent composer document.
    pub fn over_port(
        port: Arc<dyn AgentSessionPort>,
        document: Option<(String, Vec<crate::agent::contract::dto::PromptMention>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (wake, changes) = crate::wake::Wake::channel();
        let controller = UnifiedSessionController::new(port, None, None, wake);
        // The first composer sync inserts mentions for unrepresented files.
        // Restore the document before it sees the draft's staged references.
        if let Some((text, mentions)) = document {
            controller.set_draft_document(text, mentions);
        }
        Self::new(controller, changes, None, window, cx)
    }

    fn with_session(
        session: UnifiedSessionController,
        listener: Task<()>,
        media_source: Option<WorkspaceMediaSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let refresh = Self::refresh_loop(window, cx);
        let transcript = cx.new(TranscriptView::new);
        cx.subscribe(&transcript, |_, _, event, cx| match event {
            TranscriptEvent::OpenFile(path) => cx.emit(UnifiedChatEvent::OpenFile(path.clone())),
            TranscriptEvent::OpenUrl(url) => cx.emit(UnifiedChatEvent::OpenUrl(url.clone())),
        })
        .detach();
        let pickers = cx.new(|cx| SessionPickers::new(window, cx));
        cx.subscribe(&pickers, |s: &mut Self, _, event, cx| match event {
            PickerEvent::Select { id, value } => s.select_session_control(*id, value.clone(), cx),
        })
        .detach();
        cx.observe(&pickers, |_, _, cx| cx.notify()).detach();
        let composer = cx.new(|cx| ComposerView::new(pickers.clone(), window, cx));
        cx.subscribe_in(&composer, window, |s, _, event, window, cx| {
            s.composer_event(event, window, cx);
        })
        .detach();
        let skin = crate::features::ui_templates::official();
        let docks = cx.new(|_| DocksView::new(skin.width()));
        cx.subscribe_in(&docks, window, |s: &mut Self, _, event, window, cx| {
            s.dock_event(event, cx);
            // Hand typing back at the local click, not when a delayed receipt
            // arrives (the person may already have moved to another pane).
            if s.presented && s.setup.command_target {
                s.focus_composer(window, cx);
            }
        })
        .detach();
        Self {
            skin,
            _session_listener: listener,
            session,
            presented: true,
            media_source,
            transcript,
            composer,
            pickers,
            docks,
            empty_state: cx.new(|_| EmptyStateView::default()),
            notices: cx.new(|_| ProviderNoticesView::default()),
            computer: Default::default(),
            drop_notice: None,
            last_presentation: None,
            typing_wake_task: None,
            typing_wake_emitted: false,
            loading_reveal_task: None,
            loading_reveal_ready: false,
            place_prompt: None,
            creative: false,
            before_submit: None,
            draft_runtime_override: None,
            setup: ChatSetup {
                command_target: true,
                ..ChatSetup::default()
            },
            refresh,
            #[cfg(feature = "dev-capture")]
            fixture_engine: None,
            chat_sync_provider: None,
            chat_sync_toggle: None,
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

    pub fn slack_link(&self, cx: &App) -> Option<ChatSyncState> {
        let provider = self.chat_sync_provider.as_ref()?;
        let sid = self.session.snapshot().session_id?;
        provider(&sid, cx)
            .0
            .filter(|link| link.platform_wire == "slack")
    }

    pub fn refresh_chat_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_sync_provider.is_some() {
            self.on_state_change(window, cx);
        }
    }

    /// The chat's session client.
    pub fn controller(&self) -> &UnifiedSessionController {
        &self.session
    }

    #[cfg(test)]
    pub fn media_source(&self) -> Option<&WorkspaceMediaSource> {
        self.media_source.as_ref()
    }

    pub fn presentation(&self) -> Option<&AgentChatTabPresentation> {
        self.last_presentation.as_ref()
    }

    pub fn retained_info(&self) -> (Option<String>, ProviderId, Option<String>) {
        let presentation = self.presentation().cloned();
        let snap = self.controller().snapshot();
        // Preserve even an uninstalled Agent. A status-only tab awaiting
        // its first history reply has no product mark yet.
        let runtime = snap
            .selected_provider_id
            .as_deref()
            .map(resolve_provider_id_or_keep)
            .unwrap_or_default();
        (
            snap.selected_provider_id,
            runtime,
            snap.session_id
                .or_else(|| presentation.as_ref().and_then(|p| p.session_id.clone())),
        )
    }

    pub fn close_decision(&self) -> CloseDecision {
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

    #[cfg(test)]
    pub fn staged_image_count(&self) -> usize {
        self.session.inline_image_count()
    }

    #[cfg(test)]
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

    pub(crate) fn set_agent_rail(
        &mut self,
        agents: Vec<super::session_menu::AgentChoice>,
        choose: super::session_menu::ChooseAgent,
        keep_open: bool,
        cx: &mut Context<Self>,
    ) {
        let current = self.session.snapshot().selected_provider_id;
        self.pickers.update(cx, |p, cx| {
            p.set_agent_rail(agents, current, choose, keep_open, cx)
        });
    }

    /// The small Creative Mode window already has a board above the conversation.
    pub(crate) fn present_creative(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.creative = true;
        // This panel may already be presented when it becomes a creative chat.
        self.presented = true;
        self.setup.command_target = true;
        self.on_state_change(window, cx);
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
        self.setup.media_source_root = None;
        let chat = self.read_chat(Some(cx));
        self.sync_transcript(&chat, cx);
        cx.notify();
    }

    pub fn set_presentation(
        &mut self,
        presented: bool,
        command_target: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.presented == presented && self.setup.command_target == command_target {
            return;
        }
        self.presented = presented;
        self.setup.command_target = command_target;
        self.on_state_change(window, cx);
    }

    pub fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |c, cx| c.focus(window, cx));
    }

    /// The session now: the client's snapshot (with an unstarted draft's
    /// runtime preview when `cx` is given), the Agent state rendered from it
    /// and its view model.
    pub(in crate::features::chat_session) fn read_chat(&self, cx: Option<&App>) -> ChatRead {
        let (mut session, display) = self.session.snapshot_with_display();
        if let (Some(cx), Some(override_fn)) = (cx, self.draft_runtime_override.as_ref())
            && let Some((label, icon, _)) = override_fn(&session, cx)
        {
            session.runtime_label_override = Some(label);
            session.runtime_icon_override = Some(icon);
        }
        let agent = agent_state(&session, || display);
        let view = chat_view(
            &session,
            &agent,
            &self.chat_policy(),
            self.loading_reveal_ready,
        );
        ChatRead {
            session,
            agent,
            view,
        }
    }

    /// The session changed: drive what it asks of the chat, then show it.
    pub(in crate::features::chat_session) fn on_state_change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = self.session.snapshot();
        self.sync_loading_reveal(
            initial.loading && initial.is_empty_conversation(),
            initial.capabilities.delayed_loading_reveal_ms,
            window,
            cx,
        );
        // Only a verified chat may apply routing preferences or discover
        // controls. Its transcript does not wait for CLI inspection.
        if !matches!(
            initial.binding_mode,
            crate::agent::contract::session_port::SessionBindingMode::Restoring { .. }
        ) {
            self.drive_setup(window, cx);
        }
        let chat = self.read_chat(Some(cx));
        let presentation = tab_presentation(&chat.session, &chat.view);
        if self.last_presentation.as_ref() != Some(&presentation) {
            self.last_presentation = Some(presentation);
            cx.emit(UnifiedChatEvent::Presentation);
        }
        self.sync_views(&chat, window, cx);
        #[cfg(feature = "dev-capture")]
        self.apply_lab_state(cx);
        cx.notify();
    }
}

impl Render for UnifiedChatConversation {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chat = self.read_chat(Some(cx));
        let quiet = quiet_turn(
            &chat.session,
            &chat.agent,
            chat.session.last_progress_at.map(|at| at.elapsed()),
        );
        if let Some(wait) = quiet.recheck_in {
            // What a quiet turn says changes at fixed moments: look again then.
            let when = cx.background_executor().now() + wait;
            crate::ui::motion::redraw::redraw_at(when, window, cx);
        }
        let header = build_task_bar(&chat.session, &self.skin);
        let status_items = if chat.view.show_status {
            self.build_status_items(&chat, cx)
        } else {
            Vec::new()
        };
        let show_dock = show_chat_dock(&chat.session, &chat.view);
        let teammate = chat.session.is_teammate_readonly();
        let dock_banners = if show_dock && !teammate {
            self.build_dock_banners(&chat, quiet.wait.as_ref(), cx)
        } else {
            Vec::new()
        };
        let footer = if teammate {
            self.build_readonly_dock(&chat.session, cx)
        } else {
            use crate::ui::appearance::ActiveAppearance;
            let theme = super::AgentTheme::new(&cx.palette());
            let picker = show_dock
                .then(|| self.computer_picker(&chat.session, &theme, cx))
                .flatten();
            let editor = self.computer_footer(
                self.composer.clone().into_any_element(),
                &chat.session,
                &theme,
                cx,
            );
            self.computer.wrap(editor, picker, false)
        };
        let announcer = self.setup.announcement.clone().map(|text| {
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
        let empty = (chat.view.show_ready_empty_state && !self.creative).then(|| {
            use po_ui_templates::surface::{Region, Slot};
            let mut empty = div().debug_selector(|| "agent-empty-state".into());
            if let Some(node) = self.skin.root(Region::Layout).find(Slot::EmptyState) {
                empty = node.paint.apply(empty, false);
            }
            empty
                .absolute()
                .inset_0()
                .child(self.empty_state.clone())
                .into_any_element()
        });

        ChatSessionShell::new(self.transcript.clone())
            .skin(self.skin.clone())
            .header(header)
            .status_items(status_items)
            .empty_state(empty)
            .dock_banners(dock_banners)
            .footer(Some(footer))
            .reply_footer(!teammate && self.composer.read(cx).inline_reply())
            .show_dock(show_dock)
            .announcer(announcer)
            .build(cx)
            .on_action(cx.listener(|s, _: &SubmitPrompt, window, cx| s.submit(window, cx)))
            .on_drop(cx.listener(|s, paths: &ExternalPaths, window, cx| {
                s.add_external_paths(paths.paths().to_vec(), window, cx);
                s.focus_composer(window, cx);
            }))
            .on_drop(cx.listener(|s, drag: &ResourceDrag, window, cx| {
                if s.drop_resources(drag, window, cx) {
                    s.focus_composer(window, cx);
                }
            }))
    }
}
