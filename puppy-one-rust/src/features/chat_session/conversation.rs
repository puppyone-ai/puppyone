//! Unified capability-driven chat conversation view (`UnifiedChatConversation`)
//! over [`UnifiedSessionController`] (Channel 1) and [`WorkspaceMediaSource`]
//! (Channel 2).
//!
//! Renders Local (`This Computer`), Remote Host (`Other Computer` over `russh`),
//! and Cloud (`PuppyOne Cloud`) identically through [`ChatSessionShell`] with
//! zero `if is_cloud` / `if is_local` branches.
#![allow(dead_code)]
use super::controller::{UnifiedSessionController, UnifiedSessionState};
use super::presentation::{
    apply_capabilities_to_view_model, build_presentation, build_task_bar,
    controller_state_from_snapshot,
};
use super::{ChatSessionShell, ReadOnlyTaskDock, StatusCard, StatusTone};
use crate::agent::contract::dto::{DraftReference, PromptMention, ReferenceKind, ReferenceStatus};
use crate::agent::contract::session_port::{
    AttachmentKind, InlineAttachment, InputPart, MachineCapabilities,
};
use crate::features::desktop_agent::{
    AgentChatTabPresentation, AgentChatViewModel, AgentControllerState, ComposerEvent,
    ComposerInput, ComposerView, DockEvent, DocksInput, DocksView, EmptyStateView,
    ProviderNoticesView, SessionPickers, TranscriptEvent, TranscriptInput, TranscriptView,
    WorkspaceMediaSource, can_submit, default_chat_view_model,
};
use crate::localization::t;
use crate::ui::form_input::PastedFiles;
use base64::Engine as _;
use gpui::{prelude::*, *};
use std::collections::HashMap;

/// Events emitted by [`UnifiedChatConversation`] to its enclosing workbench item.
#[derive(Clone, Debug)]
pub enum UnifiedChatEvent {
    Presentation,
    OpenFile(String),
    OpenUrl(String),
}
impl EventEmitter<UnifiedChatEvent> for UnifiedChatConversation {}

/// Single GPUI chat conversation view driven strictly by
/// [`UnifiedSessionController`] + [`MachineCapabilities`] + Channel 2 media.
pub struct UnifiedChatConversation {
    controller: UnifiedSessionController,
    media_source: Option<WorkspaceMediaSource>,
    transcript: Entity<TranscriptView>,
    composer: Entity<ComposerView>,
    docks: Entity<DocksView>,
    empty_state: Entity<EmptyStateView>,
    notices: Entity<ProviderNoticesView>,
    draft_references: Vec<DraftReference>,
    draft_mentions: Vec<PromptMention>,
    draft_images: HashMap<String, InlineAttachment>,
    draft_previews: HashMap<String, String>,
    next_ref_id: u64,
    drop_notice: Option<SharedString>,
    last_presentation: Option<AgentChatTabPresentation>,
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
        let composer = cx.new(|cx| ComposerView::new(pickers, window, cx));
        cx.subscribe_in(&composer, window, |s, _, event, window, cx| {
            s.composer_event(event, window, cx)
        })
        .detach();
        let docks = cx.new(|_| DocksView::default());
        cx.subscribe(&docks, |s: &mut Self, _, event, cx| s.dock_event(event, cx))
            .detach();
        let mut view = Self {
            controller,
            media_source,
            transcript,
            composer,
            docks,
            empty_state: cx.new(|_| EmptyStateView::default()),
            notices: cx.new(|_| ProviderNoticesView::default()),
            draft_references: Vec::new(),
            draft_mentions: Vec::new(),
            draft_images: HashMap::new(),
            draft_previews: HashMap::new(),
            next_ref_id: 1,
            drop_notice: None,
            last_presentation: None,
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

    pub fn set_media_source(
        &mut self,
        source: Option<WorkspaceMediaSource>,
        cx: &mut Context<Self>,
    ) {
        if self.media_source == source {
            return;
        }
        self.media_source = source;
        let (_, state, view) = self.read_state();
        let mut transcript = TranscriptInput::of(&state, &view);
        transcript.media_source = self.media_source.clone();
        self.transcript
            .update(cx, |t, cx| t.set_input(transcript, cx));
        cx.notify();
    }

    pub fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |c, cx| c.focus(window, cx));
    }

    fn read_state(&self) -> (UnifiedSessionState, AgentControllerState, AgentChatViewModel) {
        let snapshot = self.controller.snapshot();
        let mut state = controller_state_from_snapshot(&snapshot, self.controller.projection());
        state.references = self.draft_references.clone();
        state.draft_mentions = self.draft_mentions.clone();
        let mut view = default_chat_view_model(&state, true);
        apply_capabilities_to_view_model(&mut view, &snapshot);
        (snapshot, state, view)
    }

    fn on_state_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (snapshot, state, view) = self.read_state();
        let caps = &snapshot.capabilities;
        let mut composer =
            ComposerInput::of(&state, &view, |id| self.draft_previews.get(id).cloned());
        let can_choose_visibility =
            snapshot.session_id.is_none() && snapshot.runs.is_empty() && !snapshot.submitting;
        composer.team_visibility = (can_choose_visibility
            && caps.collaboration.team_visibility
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

    /// Stages pasted or picked images strictly against `capabilities.attachments`.
    pub fn stage_pasted_files(
        &mut self,
        pasted: &PastedFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (snapshot, _, view) = self.read_state();
        let caps = &snapshot.capabilities;
        if !caps.attachments.images || snapshot.is_teammate_readonly() || view.composer_disabled {
            return;
        }
        let mut added = false;
        let mut notice: Option<String> = None;

        for (idx, image) in pasted.images.iter().enumerate() {
            let Some((ext, mime)) = (match image.format {
                ImageFormat::Png => Some(("png", "image/png")),
                ImageFormat::Jpeg => Some(("jpg", "image/jpeg")),
                ImageFormat::Gif => Some(("gif", "image/gif")),
                ImageFormat::Webp => Some(("webp", "image/webp")),
                _ => None,
            }) else {
                if notice.is_none() {
                    notice = Some("Supported image formats: PNG, JPEG, GIF, and WebP.".into());
                }
                continue;
            };
            let name = format!("pasted-image-{}.{ext}", self.next_ref_id + idx as u64);
            match self.stage_one_image(name, mime, &image.bytes, caps) {
                Ok(()) => added = true,
                Err(err) if notice.is_none() => notice = Some(err),
                Err(_) => {}
            }
        }
        for path in &pasted.paths {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase());
            let mime = match ext.as_deref() {
                Some("png") => Some("image/png"),
                Some("jpg" | "jpeg") => Some("image/jpeg"),
                Some("gif") => Some("image/gif"),
                Some("webp") => Some("image/webp"),
                _ => None,
            };
            let Some(mime) = mime else {
                if notice.is_none() {
                    notice = Some("Supported image formats: PNG, JPEG, GIF, and WebP.".into());
                }
                continue;
            };
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("image")
                .to_owned();
            match self.stage_one_image(name, mime, &bytes, caps) {
                Ok(()) => added = true,
                Err(err) if notice.is_none() => notice = Some(err),
                Err(_) => {}
            }
        }
        self.drop_notice = notice.map(SharedString::from);
        if added {
            self.on_state_change(window, cx);
        } else {
            cx.notify();
        }
    }

    fn stage_one_image(
        &mut self,
        name: String,
        mime: &str,
        bytes: &[u8],
        caps: &MachineCapabilities,
    ) -> Result<(), String> {
        if self.draft_images.len() >= caps.attachments.max_images {
            return Err(format!(
                "At most {} images can be attached per message.",
                caps.attachments.max_images
            ));
        }
        let data_base64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        let inline = InlineAttachment {
            kind: AttachmentKind::Image,
            name: name.clone(),
            mime_type: mime.to_owned(),
            data_base64: data_base64.clone(),
        };
        inline
            .validate_image(caps.attachments.max_image_bytes)
            .map_err(|err| err.message)?;
        let id = format!("unified-img-{}", self.next_ref_id);
        self.next_ref_id += 1;
        self.draft_previews
            .insert(id.clone(), format!("data:{mime};base64,{data_base64}"));
        self.draft_images.insert(id.clone(), inline);
        self.draft_references.push(DraftReference {
            id,
            kind: ReferenceKind::StagedAttachment,
            display_name: name,
            mime: Some(mime.to_owned()),
            size: Some(bytes.len() as f64),
            status: ReferenceStatus::Ready,
            ..Default::default()
        });
        Ok(())
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .composer
            .update(cx, |input, cx| input.composing(window, cx))
        {
            return;
        }
        let (_, state, view) = self.read_state();
        let has_images = !self.draft_images.is_empty();
        let allowed = can_submit(&state, &view)
            || (has_images && !view.composer_disabled && !view.running && !view.read_only);
        if !allowed || !view.routing_ready {
            return;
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

    fn pick_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("agent.reference.addFromComputer").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let pasted = PastedFiles {
                images: Vec::new(),
                paths,
            };
            let _ = this.update_in(cx, |s, window, cx| {
                s.stage_pasted_files(&pasted, window, cx);
            });
        })
        .detach();
    }

    fn composer_event(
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
                self.draft_mentions = mentions.clone();
                if !removed.is_empty() {
                    self.draft_references.retain(|r| !removed.contains(&r.id));
                    for id in removed {
                        self.draft_images.remove(id);
                        self.draft_previews.remove(id);
                    }
                }
                self.drop_notice = None;
                self.controller.set_draft(text.clone());
            }
            ComposerEvent::RemoveReference(id) => {
                self.draft_references.retain(|r| r.id != *id);
                self.draft_images.remove(id);
                self.draft_previews.remove(id);
                self.on_state_change(window, cx);
            }
            ComposerEvent::Submit => self.submit(window, cx),
            ComposerEvent::Stop => self.controller.stop(),
            ComposerEvent::Paste(pasted) => self.stage_pasted_files(pasted, window, cx),
            ComposerEvent::PickFiles => self.pick_images(window, cx),
            ComposerEvent::SetShared(shared) => self.controller.set_shared(*shared),
            ComposerEvent::RetryReference(_) | ComposerEvent::Command(_) => {}
        }
    }

    fn dock_event(&mut self, event: &DockEvent, cx: &mut Context<Self>) {
        if let DockEvent::Approve {
            request_id,
            decision,
        } = event
        {
            self.controller.resolve_approval(
                request_id.clone(),
                uuid::Uuid::new_v4().to_string(),
                *decision == "accept",
            );
        }
        cx.notify();
    }
}

impl Render for UnifiedChatConversation {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (snapshot, _, view) = self.read_state();
        let header = build_task_bar(&snapshot);
        let mut status_items = Vec::new();
        if let Some(err) = &snapshot.error {
            status_items.push(
                StatusCard::new(err.message.clone())
                    .tone(StatusTone::Danger)
                    .into_any_element(),
            );
        }
        if let Some(notice) = &self.drop_notice {
            status_items.push(
                StatusCard::new(notice.to_string())
                    .tone(StatusTone::Neutral)
                    .into_any_element(),
            );
        }
        let empty = view
            .show_ready_empty_state
            .then(|| self.empty_state.clone().into_any_element());
        let footer = if view.read_only {
            let owner_name = snapshot.owner_name.clone();
            let tone_key = snapshot
                .owner_user_id
                .clone()
                .or_else(|| owner_name.clone())
                .unwrap_or_else(|| "teammate".into());
            let ctrl = self.controller.clone();
            Some(
                ReadOnlyTaskDock::new(
                    owner_name,
                    tone_key,
                    snapshot.taking_over,
                    |_, _| {},
                    move |_, _| ctrl.takeover(),
                )
                .into_any_element(),
            )
        } else {
            Some(self.composer.clone().into_any_element())
        };
        let dock_banners = vec![
            self.docks.clone().into_any_element(),
            self.notices.clone().into_any_element(),
        ];
        ChatSessionShell::new(self.transcript.clone())
            .header(header)
            .status_items(status_items)
            .empty_state(empty)
            .dock_banners(dock_banners)
            .footer(footer)
            .build(cx)
    }
}
