//! Showing the session: the composer, the transcript, the docks, the
//! empty state and the provider notices, each from one read of the session
//! ([`ChatRead`]); and loading shown late on a machine that asks for it.
use super::{ChatRead, UnifiedChatConversation};
use crate::features::chat_session::{
    ComposerInput, DocksInput, TranscriptInput, WorkspaceMediaSource,
};
use gpui::*;
use std::path::PathBuf;
use std::time::Duration;

impl UnifiedChatConversation {
    /// Shows loading only after `delay_ms` while an empty session loads.
    pub(super) fn sync_loading_reveal(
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
                let snap = s.session.snapshot();
                if snap.loading && snap.is_empty_conversation() {
                    s.loading_reveal_ready = true;
                    s.on_state_change(window, cx);
                }
            });
        });
        self.loading_reveal_task = Some(task);
    }

    /// Shows `chat` in the composer, the transcript, the docks, the empty
    /// state and the provider notices.
    pub(in crate::features::chat_session) fn sync_views(
        &mut self,
        chat: &ChatRead,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.composer_input(chat, cx);
        let chat_sync = input.chat_sync.clone();
        self.composer
            .update(cx, |c, cx| c.set_input(input, window, cx));
        self.sync_transcript(chat, cx);
        let ChatRead {
            session,
            agent,
            view,
        } = chat;
        let mut docks = DocksInput::of(agent, view);
        // The banner is unmounted while Stop is in flight. Keep the editors
        // only while the machine still reports the same pending question, so
        // a refusal can restore its answers without reviving a retired prompt.
        if session.stopping && !session.is_teammate_readonly() {
            docks.question = agent
                .projection
                .questions
                .first()
                .map(|q| q.as_ref().clone());
            docks.question_resolving = true;
            docks.approval = agent
                .projection
                .approvals
                .first()
                .map(|a| a.as_ref().clone());
            docks.approval_resolving = true;
        }
        if let (Some(sync), Some(approval)) = (&chat_sync, &view.approval)
            && sync.platform_wire == "slack"
            && sync.active
            && sync.can_approve_in_chat
        {
            let run_in_slack = self
                .chat_sync_provider
                .as_ref()
                .zip(session.session_id.as_deref())
                .is_some_and(|(provider, sid)| {
                    let origins = provider(sid, cx).1;
                    origins.contains_key(&approval.turn_id)
                        || agent.projection.messages.iter().any(|message| {
                            message.turn_id.as_ref() == Some(&approval.turn_id)
                                && message
                                    .submission_id
                                    .as_ref()
                                    .is_some_and(|id| origins.contains_key(id))
                        })
                });
            docks.can_approve_in_slack = run_in_slack;
        }
        self.docks.update(cx, |d, cx| d.set_input(docks, cx));
        let (icon, label) = (
            view.runtime.runtime_icon_key.clone(),
            view.runtime.runtime_label.clone(),
        );
        self.empty_state
            .update(cx, |e, cx| e.set_runtime(icon, label, cx));
        self.notices
            .update(cx, |n, cx| n.set_projection(&agent.projection, cx));
    }

    /// The composer's part of `chat`: the Agent state's, with what the
    /// machine's capabilities and the session's status add.
    fn composer_input(&self, chat: &ChatRead, cx: &App) -> ComposerInput {
        let ChatRead {
            session: snapshot,
            agent,
            view,
        } = chat;
        let caps = &snapshot.capabilities;
        let mut composer = ComposerInput::of(agent, view, |id| self.session.reference_preview(id));
        let teammate = snapshot.is_teammate_readonly();
        if !view.running && !view.read_only && !teammate {
            use crate::agent::contract::session_port::MachineKind;
            if self.creative && snapshot.is_empty_conversation() {
                composer.placeholder = crate::localization::t("creative.intro").to_string();
            } else if let Some(prompt) = &self.place_prompt {
                composer.placeholder = prompt.clone();
            } else if caps.machine_kind == MachineKind::Local
                && let Some(root) = self.session.workspace_root()
                && let Some(text) = super::super::local_prompt(std::path::Path::new(&root))
            {
                composer.placeholder = text;
            }
        }
        let can_choose_visibility = snapshot.session_id.is_none()
            && snapshot.is_empty_conversation()
            && !snapshot.submitting;
        composer.team_visibility =
            (can_choose_visibility && snapshot.is_team_context() && !teammate)
                .then_some(snapshot.shared);
        if let (Some(provider), Some(sid)) =
            (&self.chat_sync_provider, snapshot.session_id.as_deref())
        {
            composer.chat_sync = provider(sid, cx).0;
        }
        // An Agent that cannot be picked here shows as a badge.
        composer.show_runtime_badge = !caps.supports_provider_picker();
        // A machine whose Agent state does not say what references it
        // takes is asked through its capabilities.
        if view.reference_capabilities.is_none() {
            composer.accepts_files =
                (caps.attachments.images || caps.attachments.files) && !teammate;
        }
        // Images the client keeps for the turn are enough to send.
        if self.session.inline_image_count() > 0
            && !view.composer_disabled
            && !view.running
            && !view.read_only
            && view.routing_ready
        {
            composer.submittable = true;
        }
        composer
    }

    /// Shows the conversation, with this computer's files for a session
    /// in a workspace here.
    pub(super) fn sync_transcript(&mut self, chat: &ChatRead, cx: &mut Context<Self>) {
        let mut transcript = TranscriptInput::of(&chat.agent, &chat.view);
        let root = self.session.workspace_root().unwrap_or_default();
        if !root.is_empty() {
            let root_path = PathBuf::from(&root);
            let needs_open = self.media_source.is_none()
                || self.setup.media_source_root.as_ref() != Some(&root_path);
            let allow_open = self.setup.media_source_root.is_some() || self.media_source.is_none();
            if needs_open && allow_open {
                self.media_source = crate::workspace::Workspace::open_with(&root_path, false)
                    .ok()
                    .map(WorkspaceMediaSource::from_workspace);
                self.setup.media_source_root = Some(root_path.clone());
            }
            transcript.workspace_root = Some(root_path);
        }
        transcript.media_source = self.media_source.clone();
        if let (Some(provider), Some(sid)) =
            (&self.chat_sync_provider, chat.session.session_id.as_deref())
        {
            transcript.chat_run_origins = provider(sid, cx).1;
            // Host assigns the submission ID; recorded Agent turns have a
            // distinct turn ID. Resolve the alias only inside this session.
            for message in &chat.agent.projection.messages {
                if let (Some(turn), Some(submission)) = (&message.turn_id, &message.submission_id)
                    && let Some(origin) = transcript.chat_run_origins.get(submission).cloned()
                {
                    transcript
                        .chat_run_origins
                        .entry(turn.clone())
                        .or_insert(origin);
                }
            }
        }
        self.transcript
            .update(cx, |t, cx| t.set_input(transcript, cx));
    }
}

impl UnifiedChatConversation {
    /// A suggestion seeds the local composer. Only the user's normal Send
    /// action starts a turn, and existing input and attachments are retained.
    pub(super) fn creative_starters(&self, cx: &Context<Self>) -> AnyElement {
        use crate::{
            localization::t,
            theme::{creative as fixed, template_color},
        };
        use gpui_kit::base::{h_flex, v_flex};
        v_flex()
            .absolute()
            .top(px(48.))
            .left(px(12.))
            .right(px(12.))
            .items_center()
            .gap(px(16.))
            .text_color(template_color(fixed::INK))
            .child(div().text_size(px(17.)).child(t("creative.question")))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(6.))
                    .children(
                        ["creative.tokyo", "creative.newspaper", "creative.warm"]
                            .into_iter()
                            .map(|key| {
                                let suggestion = t(key);
                                h_flex()
                                    .id(key)
                                    .debug_selector(move || key.to_string())
                                    .role(Role::Button)
                                    .aria_label(suggestion)
                                    .cursor_pointer()
                                    .h(px(28.))
                                    .px(px(11.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(template_color(fixed::POPUP_EDGE))
                                    .text_size(px(12.))
                                    .hover(|h| h.bg(template_color(fixed::HOVER)))
                                    .child(suggestion)
                                    .on_click(cx.listener(move |s, _, window, cx| {
                                        if s.session.snapshot().draft.is_empty() {
                                            s.session.set_draft(suggestion.to_owned());
                                        }
                                        s.focus_composer(window, cx);
                                    }))
                            }),
                    ),
            )
            .into_any_element()
    }
}
