//! What the person does in the composer and the docks: typing (which may
//! wake a sleeping compute), editing the draft and its references, sending
//! it, stopping, and answering approvals and questions.
use super::{BeforeSubmitOutcome, ChatRead, UnifiedChatConversation, UnifiedChatEvent};
use crate::agent::contract::dto::PromptMention;
use crate::features::chat_session::{ComposerEvent, DockEvent, can_submit};
use gpui::{prelude::*, *};
use std::time::Duration;

/// Debounce before non-empty composer typing triggers silent Compute-Plane pre-warm.
const TYPING_WAKE_DEBOUNCE: Duration = Duration::from_millis(400);

impl UnifiedChatConversation {
    pub(super) fn schedule_typing_wake(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ctrl = self.session.clone();
        let snap = ctrl.snapshot();
        if !snap.capabilities.supports_compute_wake {
            self.typing_wake_task = None;
            return;
        }
        if let Some(override_fn) = self.draft_runtime_override.as_ref()
            && override_fn(&snap, cx).is_some_and(|(_, _, suppress)| suppress)
        {
            self.typing_wake_task = None;
            return;
        }
        if ctrl.has_live_compute() {
            self.typing_wake_task = None;
            self.typing_wake_emitted = false;
            return;
        }
        if text.trim().is_empty() {
            self.typing_wake_task = None;
            return;
        }
        if self.typing_wake_emitted || self.typing_wake_task.is_some() {
            return;
        }
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(TYPING_WAKE_DEBOUNCE).await;
            let _ = this.update(cx, |s, cx| {
                s.typing_wake_task = None;
                let ctrl = &s.session;
                let draft = ctrl.snapshot().draft;
                if !draft.trim().is_empty()
                    && ctrl.capabilities().supports_compute_wake
                    && !ctrl.has_live_compute()
                {
                    s.typing_wake_emitted = true;
                    cx.emit(UnifiedChatEvent::ComputeIntent { submit: false });
                }
            });
        });
        self.typing_wake_task = Some(task);
    }

    pub(super) fn composer_event(
        &mut self,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::DraftChanged {
                text,
                mentions,
                removed,
            } => {
                for id in removed {
                    self.session.remove_reference(id);
                }
                self.drop_notice = None;
                self.set_draft(text.clone(), mentions.clone());
                self.computer
                    .query_at(text, mentions, self.composer.read(cx).caret(cx));
                self.schedule_typing_wake(text, window, cx);
            }
            ComposerEvent::RemoveReference(id) => {
                self.session.remove_reference(id);
                self.drop_notice = None;
                self.on_state_change(window, cx);
            }
            ComposerEvent::RetryReference(id) => self.session.retry_reference(id),
            ComposerEvent::Submit => self.submit(window, cx),
            ComposerEvent::Stop => self.session.stop(),
            ComposerEvent::Paste(pasted) => self.stage_pasted_files(pasted, window, cx),
            ComposerEvent::Computer(action) => {
                use super::computers::ComputerAction;
                match action {
                    ComputerAction::Open(id) => {
                        self.computer.change();
                        self.computer.show_peer(Some(id.clone()));
                    }
                    ComputerAction::Remove(selected) => {
                        let state = self.session.snapshot();
                        if state.chat_computers.contains(selected) {
                            let mut next = state.chat_computers.clone();
                            next.retain(|c| c != selected);
                            if !self
                                .session
                                .edit_chat_computers(&state.chat_computers, next)
                            {
                                self.drop_notice = Some(
                                    crate::localization::t("agent.computer.unavailable").into(),
                                );
                            } else if state.chat_computers.len() == 1
                                && self.computer.selected.is_empty()
                            {
                                self.computer.local_only = true;
                            }
                        } else {
                            self.computer.remove(&selected.device);
                            if self.computer.selected.is_empty() && state.chat_computers.is_empty()
                            {
                                self.computer.local_only = true;
                            }
                        }
                        self.on_state_change(window, cx);
                    }
                    ComputerAction::Retry => self.session.reload_chat_computer(),
                    ComputerAction::ToggleScope => {
                        self.computer.local_only = !self.computer.local_only;
                        if self.computer.local_only {
                            self.session.revoke_computer_access();
                        }
                        self.on_state_change(window, cx);
                    }
                }
                self.focus_composer(window, cx);
            }
            ComposerEvent::PickFiles => {
                self.computer.close_menu();
                self.focus_composer(window, cx);
                self.pick_files(window, cx);
            }
            ComposerEvent::SetShared(shared) => self.session.set_shared(*shared),
            ComposerEvent::SetChatSync(synced) => {
                if let (Some(toggle), Some(sid)) = (
                    self.chat_sync_toggle.clone(),
                    self.session.snapshot().session_id,
                ) {
                    toggle(&sid, *synced, window, cx);
                }
            }
            ComposerEvent::Command(name) => self.set_draft(format!("/{name} "), Vec::new()),
        }
        cx.notify();
    }

    /// The person wrote the draft; a launcher prompt waiting to go out is
    /// theirs now and no longer sent on its own.
    pub(in crate::features::chat_session) fn set_draft(
        &mut self,
        text: String,
        mentions: Vec<PromptMention>,
    ) {
        self.computer.edited(&text, &mentions);
        if self.setup.seed_armed {
            let snapshot = self.session.snapshot();
            if snapshot.draft != text || snapshot.draft_mentions != mentions {
                self.setup.seed_armed = false;
            }
        }
        self.session.set_draft_document(text, mentions);
    }

    pub(super) fn dock_event(&mut self, event: &DockEvent, cx: &mut Context<Self>) {
        match event {
            DockEvent::Approve { seen, decision } => self.session.resolve_approval(seen, decision),
            DockEvent::Answer { seen, resolution } => {
                self.session.resolve_question_with(seen, resolution);
            }
        }
        cx.notify();
    }

    /// Sends the draft, when the session can take it.
    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .composer
            .update(cx, |input, cx| input.composing(window, cx))
        {
            return;
        }
        let ChatRead {
            session: snapshot,
            agent: state,
            view,
        } = self.read_chat(Some(cx));
        // A route through PuppyOne compute asks for access first.
        if !view.routing_ready && view.can_request_compute_access {
            self.setup.compute_access_prompt = true;
            cx.notify();
            return;
        }
        let has_images = self.session.inline_image_count() > 0;
        let allowed = can_submit(&state, &view)
            || (has_images && !view.composer_disabled && !view.running && !view.read_only);
        if !allowed || !view.routing_ready {
            return;
        }
        if self.slack_link(cx).is_some() {
            if self.session.private_chat_images().is_none()
                || snapshot.references.len() != self.session.inline_image_count()
            {
                self.drop_notice =
                    Some(crate::localization::t("native.chatApps.privateRequired").into());
                cx.notify();
                return;
            }
            cx.emit(UnifiedChatEvent::PrivateCloudChat);
            return;
        }
        if let Some(hook) = self.before_submit.clone() {
            match hook(&snapshot, window, cx) {
                BeforeSubmitOutcome::Proceed => {}
                BeforeSubmitOutcome::SwitchPort(next_port) => {
                    self.session.switch_port(next_port);
                }
                BeforeSubmitOutcome::Block(notice) => {
                    self.drop_notice = notice.map(SharedString::from);
                    cx.notify();
                    return;
                }
            }
        }
        self.setup.compute_access_prompt = false;
        self.drop_notice = None;
        self.typing_wake_task = None;
        if self.session.capabilities().supports_compute_wake && !self.session.has_live_compute() {
            cx.emit(UnifiedChatEvent::ComputeIntent { submit: true });
        }
        self.transcript.update(cx, |t, _| t.follow_submission());
        self.send_user_draft(window, cx);
        self.on_state_change(window, cx);
    }

    /// The composer and the launcher's one-shot handoff share this boundary.
    pub(super) fn send_user_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selection = match self
            .computer
            .selection(&self.session.snapshot(), window, cx)
        {
            Ok(selection) => selection,
            Err(notice) => {
                self.drop_notice = Some(notice.into());
                return;
            }
        };
        let directory = self
            .computer
            .automatic_directory(&self.session.snapshot(), cx);
        match self
            .session
            .submit_draft_with_directory(selection, directory)
        {
            Ok(_) => {
                let local_only = self.computer.local_only;
                self.computer = Default::default();
                self.computer.local_only = local_only;
                cx.emit(UnifiedChatEvent::Submitted);
            }
            Err(err) => self.drop_notice = Some(err.message.into()),
        }
    }
}
