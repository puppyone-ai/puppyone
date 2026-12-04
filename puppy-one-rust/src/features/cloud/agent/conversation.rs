//! `CloudAgentConversation`: thin Cloud adapter over the shared
//! [`crate::features::chat_session`] presentation layer (`ChatSessionShell`,
//! `TaskBar`, `StatusCard`, `ReadOnlyTaskDock`) and shared chat primitives
//! (`TranscriptView`, `ComposerView`, `DocksView`, `EmptyStateView`,
//! `ProviderNoticesView`). Zero private shell margins or duplicated card CSS.
use super::{
    CloudAgentController, CloudAgentState, CloudHistory, CloudTaskStatus, LABEL,
    project_cloud_agent_runs_with_context,
};
use crate::agent::contract::dto::{
    Capabilities, DraftReference, EntryType, PromptMention, ReferenceKind, ReferenceStatus,
    RuntimeCatalogEntry, RuntimeDescriptor, RuntimeInspection, RuntimeReadiness, SessionMetadata,
};
use crate::agent::contract::session_port::{
    AttachmentKind, InlineAttachment, MachineCapabilities,
};
use crate::workspace::cloud::agent::CloudAttachment;
use base64::Engine as _;
use std::collections::HashMap;
use crate::features::chat_session::{
    ChatSessionShell, DiagnosticsBlock, ReadOnlyTaskDock, StatusCard, StatusTone, TaskBar,
    TaskBarStatus, TaskOwner, TaskVisibility, reconnecting_notice,
};
use crate::features::desktop_agent::{
    AgentChatTabPresentation, AgentChatViewModel, AgentControllerPhase, AgentControllerState,
    AgentTheme, ButtonTone, ComposerEvent, ComposerInput, ComposerView, DockEvent, DocksInput,
    DocksView, EmptyStateView, ProviderNoticesView, ReplicaStatus, SessionPickers, SubmitPrompt,
    TranscriptEvent, TranscriptInput, TranscriptView, WorkspaceMediaSource, agent_button,
    can_submit, default_chat_view_model,
};
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::theme;
use crate::ui::{appearance::ActiveAppearance, resource_drag::ResourceDrag};
use gpui::{prelude::*, *};
use std::rc::Rc;

/// The hosted runtime's id (`CloudAgentHistory`'s `cloud-pi`).
pub const HOSTED_RUNTIME_ID: &str = "cloud-pi";
/// `iconKey: "puppyone-agent"`.
pub const HOSTED_ICON_KEY: &str = "puppyone-agent";

/// The hosted conversation as the panel's controller state.
fn hosted_controller_state(chat: &CloudAgentState) -> AgentControllerState {
    let descriptor = RuntimeDescriptor {
        id: HOSTED_RUNTIME_ID.into(),
        display_name: LABEL.into(),
        icon_key: Some(HOSTED_ICON_KEY.into()),
        ..RuntimeDescriptor::default()
    };
    let readiness = RuntimeReadiness {
        runtime_id: Some(HOSTED_RUNTIME_ID.into()),
        status: "ready".into(),
        selectable: Some(true),
        ..RuntimeReadiness::default()
    };
    let run = chat.runs.last();
    AgentControllerState {
        phase: if chat.running() {
            AgentControllerPhase::Running
        } else {
            AgentControllerPhase::Ready
        },
        initialized: true,
        inspection: Some(RuntimeInspection {
            selected_runtime_id: Some(HOSTED_RUNTIME_ID.into()),
            runtime: Some(descriptor.clone()),
            runtimes: Some(vec![RuntimeCatalogEntry {
                descriptor: descriptor.clone(),
                readiness: readiness.clone(),
            }]),
            readiness: Some(readiness),
            modes: Some(Vec::new()),
            commands: Some(Vec::new()),
            providers: Some(Vec::new()),
            capabilities: Some(Capabilities {
                streaming_text: true,
                manual_approvals: true,
                ..Capabilities::default()
            }),
            ..RuntimeInspection::default()
        }),
        selected_runtime_id: Some(HOSTED_RUNTIME_ID.into()),
        session: chat.session_id.as_ref().map(|id| SessionMetadata {
            id: id.clone(),
            runtime_id: Some(HOSTED_RUNTIME_ID.into()),
            runtime: Some(descriptor.clone()),
            ..SessionMetadata::default()
        }),
        replica_status: ReplicaStatus::Live,
        projection: project_cloud_agent_runs_with_context(
            &chat.runs,
            chat.current_user.as_deref(),
            chat.team_machine
                || chat.is_shared()
                || chat.is_teammate_task()
                || chat.runs.iter().any(|r| {
                    r.user_id.as_deref().is_some_and(|uid| {
                        chat.current_user
                            .as_deref()
                            .is_some_and(|me| !me.is_empty() && uid != me)
                    })
                }),
        ),
        draft: chat.draft.clone(),
        pending_prompt: chat
            .pending
            .as_ref()
            .filter(|_| chat.submitting)
            .map(|p| p.prompt.clone()),
        submitting: chat.submitting,
        stopping: run.is_some_and(|r| r.stop_requested)
            || matches!(chat.resolving.as_deref(), Some("stop" | "takeover")),
        ..Default::default()
    }
}

/// The props `CloudAgentConversation` passes instead of the local policy.
fn hosted_view(view: &mut AgentChatViewModel, chat: &CloudAgentState) {
    let running = chat.running();
    let exceptional = exceptional_state(chat).is_some();
    view.show_runtime_launcher = false;
    view.show_status = chat.reconnecting || chat.error.is_some() || exceptional;
    view.startup_loading = chat.loading && chat.runs.is_empty();
    view.working = running;
    view.running = running;
    view.submission_pending = chat.submitting;
    view.composer_disabled = (chat.loading && chat.runs.is_empty()) || chat.submitting;
    view.configuration_disabled = true;
    view.show_ready_empty_state = !chat.loading && chat.runs.is_empty() && !chat.submitting;
    view.composer_placeholder = t("agent.composer.placeholder.default").into();
    view.pending_submission_id = chat.pending.as_ref().map(|p| p.request_id.clone());
    view.pending_references = Vec::new();
    view.pending_prompt_mentions = Vec::new();
    view.approval_resolving = chat.resolving.is_some();
    view.question = None;
    view.session_controls = Vec::new();
    view.commands = Vec::new();
    view.steer_available = false;
    view.queue_available = false;
    view.reference_capabilities = None;
    view.model_connections = false;
    view.read_only = chat.is_teammate_task();
    view.degraded_recovery = None;
    view.panel_error = None;
}

/// `CloudAgentStatus`'s exceptional run.
fn exceptional_state(chat: &CloudAgentState) -> Option<&str> {
    chat.runs
        .last()
        .map(|run| run.state.as_str())
        .filter(|state| matches!(*state, "conflict" | "outcome_unknown" | "failed"))
}

/// Classify a hosted Agent refusal strictly by `(status, allowlisted code)` so
/// an unrelated HTTP 409 (e.g. unconfigured model, unready project, stale
/// workbench) is never mislabeled as `cloud.agent.busy`.
fn error_label_key(status: Option<u16>, code: Option<&str>) -> &'static str {
    match (status, code) {
        (Some(401), _) => "cloud.auth.signInRequired",
        (Some(403), _) => "cloud.agent.permissionDenied",
        (Some(409), Some("agent_session_busy")) => "cloud.agent.busy",
        (Some(409), Some("agent_model_unconfigured")) => "native.cloudAgent.modelUnconfigured",
        (Some(409), Some("project_agent_not_ready")) => "native.cloudAgent.projectNotReady",
        (Some(409), Some("agent_unavailable")) => "native.cloudAgent.unavailable",
        (Some(409), Some("agent_request_conflict")) => "native.cloudAgent.requestConflict",
        (
            Some(409 | 404),
            Some(
                "interactive_workspace_required"
                | "workbench_not_running"
                | "workbench_generation_changed"
                | "workbench_not_found",
            ),
        ) => "native.cloudAgent.workspaceChanged",
        (Some(503), Some("managed_agent_inference_disabled" | "cloud_workbench_unavailable")) => {
            "native.cloudAgent.serviceUnavailable"
        }
        (Some(409), _) => "native.cloudAgent.conflict",
        (Some(422), _) => "cloud.agent.channel.upgradeRequired",
        _ => "cloud.agent.connectionError",
    }
}

fn error_diagnostic_lines(chat: &CloudAgentState, error: String) -> Vec<String> {
    let mut lines = Vec::new();
    match (chat.error_status, chat.error_code) {
        (Some(status), Some(code)) => lines.push(format!("HTTP {status} · {code}")),
        (Some(status), None) => lines.push(format!("HTTP {status}")),
        (None, Some(code)) => lines.push(code.to_owned()),
        (None, None) => {}
    }
    if let Some(request_id) = &chat.error_request_id {
        lines.push(format!("Request ID: {request_id}"));
    }
    if !error.is_empty() {
        lines.push(error);
    }
    lines
}

/// `CloudAgentWorkbench.update(id)`: the tab's title and status.
fn hosted_presentation(chat: &CloudAgentState, history: &CloudHistory) -> AgentChatTabPresentation {
    let titled = |id: &str| {
        history
            .sessions
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.title.clone())
            .filter(|t| !t.is_empty())
    };
    let title = chat
        .runs
        .first()
        .map(|run| run.prompt.chars().take(80).collect::<String>())
        .filter(|t| !t.is_empty())
        .or_else(|| chat.session_id.as_deref().and_then(titled))
        .or_else(|| chat.seed_title.clone().filter(|t| !t.trim().is_empty()))
        .unwrap_or_else(|| LABEL.into());
    let running = chat.running();
    let status = if chat.error.is_some() {
        "error"
    } else if chat.loading {
        "starting"
    } else if running {
        "running"
    } else {
        "idle"
    };
    AgentChatTabPresentation {
        title,
        runtime_label: Some(LABEL.into()),
        runtime_icon_key: Some(HOSTED_ICON_KEY.into()),
        session_id: chat.session_id.clone(),
        status_code: status.into(),
        running: chat.submitting || running,
        waiting: false,
    }
}

/// Debounce before non-empty composer typing triggers silent Compute-Plane pre-warm.
const TYPING_WAKE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(400);

/// What the conversation asks of its tab.
pub enum ConversationEvent {
    /// The tab's title or status changed.
    Presentation,
    /// `onOpenFile(path)`.
    OpenFile(String),
    /// `onOpenUrl(url)`.
    OpenUrl(String),
    /// Start a new task on the same Cloud Computer seeded from this task.
    ForkTask {
        title: String,
        owner_name: Option<String>,
    },
    /// Explicit compute intent (debounced typing or cold submission) asking
    /// the shell's `IntentWakeRouter` to silently wake the Cloud sandbox.
    ComputeIntent {
        submit: bool,
    },
}
impl EventEmitter<ConversationEvent> for CloudAgentConversation {}

/// One hosted chat tab's view.
pub struct CloudAgentConversation {
    chat: Rc<CloudAgentController>,
    presented: bool,
    transcript: Entity<TranscriptView>,
    composer: Entity<ComposerView>,
    docks: Entity<DocksView>,
    empty_state: Entity<EmptyStateView>,
    notices: Entity<ProviderNoticesView>,
    diagnostics_open: bool,
    last_presentation: Option<AgentChatTabPresentation>,
    draft_references: Vec<DraftReference>,
    draft_mentions: Vec<PromptMention>,
    draft_images: HashMap<String, CloudAttachment>,
    draft_previews: HashMap<String, String>,
    next_ref_id: u64,
    drop_notice: Option<SharedString>,
    typing_wake_task: Option<Task<()>>,
    typing_wake_emitted: bool,
    media_source: Option<WorkspaceMediaSource>,
}

impl CloudAgentConversation {
    /// The conversation over `chat`, which wakes `changes`.
    pub fn new(
        chat: CloudAgentController,
        changes: async_channel::Receiver<()>,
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
            TranscriptEvent::OpenFile(path) => cx.emit(ConversationEvent::OpenFile(path.clone())),
            TranscriptEvent::OpenUrl(url) => cx.emit(ConversationEvent::OpenUrl(url.clone())),
        })
        .detach();
        // The hosted Agent has no session controls; the pickers stay closed.
        let pickers = cx.new(|cx| SessionPickers::new(window, cx));
        let composer = cx.new(|cx| ComposerView::new(pickers, window, cx));
        cx.subscribe_in(&composer, window, |s, _, event, window, cx| {
            s.composer_event(event, window, cx)
        })
        .detach();
        let docks = cx.new(|_| DocksView::default());
        cx.subscribe(&docks, |s: &mut Self, _, event, cx| s.dock_event(event, cx))
            .detach();
        let mut conversation = Self {
            chat: Rc::new(chat),
            presented: true,
            transcript,
            composer,
            docks,
            empty_state: cx.new(|_| EmptyStateView::default()),
            notices: cx.new(|_| ProviderNoticesView::default()),
            diagnostics_open: false,
            last_presentation: None,
            draft_references: Vec::new(),
            draft_mentions: Vec::new(),
            draft_images: HashMap::new(),
            draft_previews: HashMap::new(),
            next_ref_id: 1,
            drop_notice: None,
            typing_wake_task: None,
            typing_wake_emitted: false,
            media_source: None,
        };
        conversation.on_state_change(window, cx);
        conversation
    }

    /// Attaches a Channel 2 [`WorkspaceMediaSource`] (backed by Cloud
    /// `Workspace::markdown_asset_bytes`) so Markdown images and tool-viewed
    /// image strips render natively inside Cloud Chat.
    pub fn set_media_source(
        &mut self,
        source: Option<WorkspaceMediaSource>,
        cx: &mut Context<Self>,
    ) {
        if self.media_source == source {
            return;
        }
        self.media_source = source;
        let (_, state, view) = self.read();
        let mut transcript = TranscriptInput::of(&state, &view);
        transcript.media_source = self.media_source.clone();
        self.transcript
            .update(cx, |t, cx| t.set_input(transcript, cx));
        cx.notify();
    }

    /// The hosted chat.
    pub fn chat(&self) -> &CloudAgentController {
        &self.chat
    }

    /// Focuses the hosted chat composer's prompt input.
    pub fn focus_composer(&self, window: &mut Window, cx: &mut App) {
        self.composer.update(cx, |c, cx| c.focus(window, cx));
    }

    /// What the tab shows (`CloudAgentWorkbench.update(id)`).
    pub fn presentation(&self) -> Option<&AgentChatTabPresentation> {
        self.last_presentation.as_ref()
    }

    /// Whether the tab is shown.
    pub fn set_presentation(
        &mut self,
        presented: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.presented != presented {
            self.presented = presented;
            self.on_state_change(window, cx);
        }
    }

    /// The conversation as a chat's state and view model.
    fn read(&self) -> (CloudAgentState, AgentControllerState, AgentChatViewModel) {
        let snapshot = self.chat.snapshot();
        let mut state = hosted_controller_state(&snapshot);
        state.references = self.draft_references.clone();
        state.draft_mentions = self.draft_mentions.clone();
        let mut view = default_chat_view_model(&state, self.presented);
        hosted_view(&mut view, &snapshot);
        (snapshot, state, view)
    }

    /// The hosted chat changed.
    fn on_state_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.snapshot().draft.is_empty() && !self.draft_mentions.is_empty() {
            self.draft_references.retain(|r| {
                r.kind == ReferenceKind::StagedAttachment && self.draft_images.contains_key(&r.id)
            });
            self.draft_mentions.clear();
        }
        let (snapshot, state, view) = self.read();
        let caps = MachineCapabilities::cloud_hosted();
        let mut composer = ComposerInput::of(&state, &view, |id| self.draft_previews.get(id).cloned());
        let can_choose_visibility =
            snapshot.session_id.is_none() && snapshot.runs.is_empty() && !snapshot.submitting;
        let is_team_context =
            snapshot.team_machine || snapshot.is_shared() || snapshot.is_teammate_task();
        composer.team_visibility =
            (can_choose_visibility && is_team_context && caps.collaboration.team_visibility)
                .then(|| snapshot.is_shared());
        composer.show_runtime_badge = !caps.supports_provider_picker();
        composer.accepts_files = caps.attachments.images && !snapshot.is_teammate_task();
        composer.accepts_resource_drop = !snapshot.is_teammate_task();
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
        let presentation = hosted_presentation(&snapshot, &self.chat.hub().history());
        if self.last_presentation.as_ref() != Some(&presentation) {
            self.last_presentation = Some(presentation);
            cx.emit(ConversationEvent::Presentation);
        }
        let mut transcript = TranscriptInput::of(&state, &view);
        transcript.media_source = self.media_source.clone();
        self.transcript
            .update(cx, |t, cx| t.set_input(transcript, cx));
        let docks = DocksInput::of(&state, &view);
        self.docks.update(cx, |d, cx| d.set_input(docks, cx));
        let (icon, label) = (
            view.runtime.runtime_icon_key.clone(),
            view.runtime.runtime_label.clone(),
        );
        self.empty_state
            .update(cx, |e, cx| e.set_runtime(icon, label, cx));
        self.notices
            .update(cx, |n, cx| n.set_projection(&state.projection, cx));
        cx.notify();
    }

    /// `handleSubmit`: the draft (plus any staged multimodal image attachments)
    /// goes through the hosted durable admission path.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .composer
            .update(cx, |input, cx| input.composing(window, cx))
        {
            return;
        }
        let (_, state, view) = self.read();
        let has_images = !self.draft_images.is_empty();
        let allowed = can_submit(&state, &view)
            || (has_images && !view.composer_disabled && !view.running && !view.read_only);
        if !allowed || !view.routing_ready {
            return;
        }
        let attachments: Vec<CloudAttachment> = self
            .draft_references
            .iter()
            .filter_map(|r| self.draft_images.get(&r.id).cloned())
            .collect();
        self.drop_notice = None;
        self.typing_wake_task = None;
        if !self.chat.hub().has_workbench() {
            cx.emit(ConversationEvent::ComputeIntent { submit: true });
        }
        self.transcript.update(cx, |t, _| t.follow_latest());
        self.draft_references.clear();
        self.draft_mentions.clear();
        self.draft_images.clear();
        self.draft_previews.clear();
        self.chat
            .submit_with_attachments(state.draft.clone(), attachments);
        self.on_state_change(window, cx);
        cx.notify();
    }

    /// Stages one validated image into the Cloud draft's 40px visual shelf.
    fn stage_image_bytes(
        &mut self,
        name: String,
        mime_type: String,
        bytes: &[u8],
    ) -> Result<(), String> {
        let caps = MachineCapabilities::cloud_hosted();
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
            mime_type: mime_type.clone(),
            data_base64: data_base64.clone(),
        };
        inline
            .validate_image(caps.attachments.max_image_bytes)
            .map_err(|err| err.message)?;

        let id = format!("cloud-img-{}", self.next_ref_id);
        self.next_ref_id += 1;
        let preview = format!("data:{mime_type};base64,{data_base64}");
        self.draft_previews.insert(id.clone(), preview);
        self.draft_images.insert(
            id.clone(),
            CloudAttachment {
                kind: "image".into(),
                name: name.clone(),
                mime_type: mime_type.clone(),
                data_base64,
            },
        );
        self.draft_references.push(DraftReference {
            id,
            kind: ReferenceKind::StagedAttachment,
            display_name: name,
            mime: Some(mime_type),
            size: Some(bytes.len() as f64),
            status: ReferenceStatus::Ready,
            ..Default::default()
        });
        Ok(())
    }

    fn stage_pasted_images(
        &mut self,
        pasted: &crate::ui::form_input::PastedFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (snapshot, _, view) = self.read();
        if snapshot.is_teammate_task() || view.composer_disabled {
            return;
        }
        let mut added = false;
        let mut first_error: Option<String> = None;
        for (idx, image) in pasted.images.iter().enumerate() {
            let (ext, mime) = match image.format {
                ImageFormat::Jpeg => ("jpg", "image/jpeg"),
                ImageFormat::Gif => ("gif", "image/gif"),
                ImageFormat::Webp => ("webp", "image/webp"),
                _ => ("png", "image/png"),
            };
            let name = format!("pasted-image-{}.{ext}", self.next_ref_id + idx as u64);
            match self.stage_image_bytes(name, mime.into(), &image.bytes) {
                Ok(()) => added = true,
                Err(err) => {
                    if first_error.is_none() {
                        first_error = Some(err);
                    }
                }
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
                if first_error.is_none() {
                    first_error = Some(
                        "Cloud Chat supports PNG, JPEG, GIF, and WebP images.".into(),
                    );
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
            match self.stage_image_bytes(name, mime.into(), &bytes) {
                Ok(()) => added = true,
                Err(err) => {
                    if first_error.is_none() {
                        first_error = Some(err);
                    }
                }
            }
        }
        self.drop_notice = first_error.map(SharedString::from);
        if added {
            self.on_state_change(window, cx);
        } else {
            cx.notify();
        }
    }

    fn pick_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (snapshot, _, view) = self.read();
        if snapshot.is_teammate_task() || view.composer_disabled {
            return;
        }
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
            let pasted = crate::ui::form_input::PastedFiles {
                images: Vec::new(),
                paths,
            };
            let _ = this.update_in(cx, |s, window, cx| {
                s.stage_pasted_images(&pasted, window, cx);
            });
        })
        .detach();
    }

    /// Workspace entries dragged from this Cloud Machine's file browser become
    /// atomic inline `@relative/path` mentions in the prompt; drags from other
    /// machines or local folders are refused with a subtle status notice.
    fn drop_resources(
        &mut self,
        drag: &ResourceDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (snapshot, _, view) = self.read();
        if snapshot.is_teammate_task() || view.composer_disabled {
            return;
        }
        let target_project = self.chat.hub().project();
        match drag.cloud_project_id() {
            Some(project_id) if project_id == target_project => {}
            None if drag.workspace.is_none() => {
                self.drop_notice = Some(t("agent.reference.resourceUnavailable").into());
                cx.notify();
                return;
            }
            _ => {
                self.drop_notice = Some(t("agent.reference.workspaceMismatch").into());
                cx.notify();
                return;
            }
        }
        let rel_paths = drag.relative_paths();
        if rel_paths.is_empty() {
            self.drop_notice = Some(t("agent.reference.resourceUnavailable").into());
            cx.notify();
            return;
        }
        let single_dir = rel_paths.len() == 1 && !drag.single_file;
        let mut added = false;
        for rel in rel_paths {
            let already = self
                .draft_references
                .iter()
                .any(|reference| reference.relative_path.as_deref() == Some(rel.as_str()));
            if already {
                continue;
            }
            let id = format!("cloud-ref-{}", self.next_ref_id);
            self.next_ref_id += 1;
            let display_name = rel
                .rsplit('/')
                .next()
                .filter(|name| !name.is_empty())
                .unwrap_or(&rel)
                .to_owned();
            self.draft_references.push(DraftReference {
                id,
                kind: ReferenceKind::WorkspaceEntry,
                entry_type: Some(if single_dir {
                    EntryType::Directory
                } else {
                    EntryType::File
                }),
                relative_path: Some(rel),
                display_name,
                status: ReferenceStatus::Ready,
                ..Default::default()
            });
            added = true;
        }
        self.drop_notice = None;
        if added {
            self.on_state_change(window, cx);
        } else {
            cx.notify();
        }
        self.focus_composer(window, cx);
    }

    /// The composer's requests the hosted Agent takes: its draft, visibility
    /// toggle (empty Team Cloud drafts), send, and stop.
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
                    self.draft_references
                        .retain(|reference| !removed.contains(&reference.id));
                    for id in removed {
                        self.draft_images.remove(id);
                        self.draft_previews.remove(id);
                    }
                }
                self.drop_notice = None;
                self.chat.set_draft(text.clone());
                self.schedule_typing_wake(text, window, cx);
            }
            ComposerEvent::RemoveReference(id) => {
                self.draft_references.retain(|r| r.id != *id);
                self.draft_images.remove(id);
                self.draft_previews.remove(id);
                self.drop_notice = None;
                self.on_state_change(window, cx);
            }
            ComposerEvent::Paste(pasted) => self.stage_pasted_images(pasted, window, cx),
            ComposerEvent::PickFiles => self.pick_images(window, cx),
            ComposerEvent::Submit => self.submit(window, cx),
            ComposerEvent::Stop => self.chat.stop(),
            ComposerEvent::SetShared(shared) => self.chat.set_shared(*shared),
            _ => {}
        }
        cx.notify();
    }

    /// Debounced Typing-Intent compute pre-warm (`src/app/ARCHITECTURE.md` §1):
    /// empty focus or backspacing to empty never wakes a sleeping sandbox, while
    /// typing real text quietly warms compute behind user typing latency.
    fn schedule_typing_wake(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat.hub().has_workbench() {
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
                let draft = s.chat.snapshot().draft;
                if !draft.trim().is_empty() && !s.chat.hub().has_workbench() {
                    s.typing_wake_emitted = true;
                    cx.emit(ConversationEvent::ComputeIntent { submit: false });
                }
            });
        });
        self.typing_wake_task = Some(task);
    }

    /// `controller.approve(approval.requestId, decision === "accept")`.
    fn dock_event(&mut self, event: &DockEvent, cx: &mut Context<Self>) {
        if let DockEvent::Approve {
            request_id,
            decision,
        } = event
        {
            self.chat.approve(request_id.clone(), *decision == "accept");
        }
        cx.notify();
    }

    /// Maps started Team Cloud task metadata into the shared [`TaskBar`].
    /// Empty Team Cloud drafts place their visibility toggle inside the shared
    /// composer toolbar (matching the New Chat Launcher), so no top bar shows
    /// until the first run begins.
    fn build_task_bar(&self, chat: &CloudAgentState) -> Option<AnyElement> {
        let is_empty_draft = chat.session_id.is_none() && chat.runs.is_empty() && !chat.submitting;
        let is_shared = chat.is_shared();
        let is_team_context = chat.team_machine || is_shared || chat.is_teammate_task();
        if !is_team_context || is_empty_draft {
            return None;
        }
        let status = match chat.task_status() {
            CloudTaskStatus::Draft => TaskBarStatus::Draft,
            CloudTaskStatus::Running => TaskBarStatus::Running,
            CloudTaskStatus::WaitingApproval => TaskBarStatus::WaitingApproval,
            CloudTaskStatus::Done => TaskBarStatus::Done,
            CloudTaskStatus::Failed => TaskBarStatus::Failed,
        };
        let visibility = if is_shared {
            TaskVisibility::TeamVisible
        } else {
            TaskVisibility::Private
        };
        let owner = chat.is_teammate_task().then(|| {
            let display_name = chat
                .owner_display_name()
                .unwrap_or_else(|| t("cloud.agent.sender.teammate").to_owned());
            let tone_key = chat
                .owner_user_id
                .clone()
                .unwrap_or_else(|| display_name.clone());
            TaskOwner {
                display_name,
                tone_key,
            }
        });
        Some(
            TaskBar::new(status, visibility)
                .owner(owner)
                .into_any_element(),
        )
    }

    /// Maps teammate read-only task actions onto the shared [`ReadOnlyTaskDock`].
    fn build_readonly_dock(&self, chat: &CloudAgentState, cx: &mut Context<Self>) -> AnyElement {
        let taking_over = chat.resolving.as_deref() == Some("takeover");
        let owner_name = chat.owner_display_name();
        let avatar_label = owner_name
            .as_deref()
            .unwrap_or_else(|| t("cloud.agent.sender.teammate"));
        let tone_key = chat
            .owner_user_id
            .as_deref()
            .unwrap_or(avatar_label)
            .to_owned();
        let task_title = self
            .last_presentation
            .as_ref()
            .map(|p| p.title.clone())
            .filter(|t| !t.trim().is_empty())
            .or_else(|| {
                chat.runs
                    .first()
                    .map(|r| r.prompt.chars().take(80).collect::<String>())
                    .filter(|t| !t.trim().is_empty())
            })
            .unwrap_or_else(|| t("agent.header.newChat").to_owned());
        let fork_owner = owner_name.clone();
        let weak_fork = cx.weak_entity();
        let weak_takeover = cx.weak_entity();

        ReadOnlyTaskDock::new(
            owner_name,
            tone_key,
            taking_over,
            move |_, cx| {
                let _ = weak_fork.update(cx, |_, cx| {
                    cx.emit(ConversationEvent::ForkTask {
                        title: task_title.clone(),
                        owner_name: fork_owner.clone(),
                    });
                });
            },
            move |_, cx| {
                let _ = weak_takeover.update(cx, |s, _| {
                    s.chat.takeover_task();
                });
            },
        )
        .into_any_element()
    }

    /// Maps hosted dock banners + footer (read-only dock or shared composer)
    /// for [`ChatSessionShell`].
    fn build_dock(
        &self,
        chat: &CloudAgentState,
        view: &AgentChatViewModel,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, AnyElement) {
        if chat.is_teammate_task() {
            return (Vec::new(), self.build_readonly_dock(chat, cx));
        }
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let m = theme::ty();
        let mut banners: Vec<AnyElement> = Vec::new();
        if let Some(name) = chat.taken_over_notice.as_deref() {
            let label = tf(
                "cloud.agent.task.tookOverNotice",
                &[("name", Arg::Text(bidi_isolate(name)))],
            );
            banners.push(
                div()
                    .debug_selector(|| "hosted-task-handoff-notice".into())
                    .w_full()
                    .pb(px(2.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(m.left.meta))
                            .line_height(px(m.right.meta_line_height))
                            .text_color(a.text_subtle)
                            .child(label),
                    )
                    .into_any_element(),
            );
        }
        if let Some(notice) = self.drop_notice.clone() {
            banners.push(
                div()
                    .debug_selector(|| "hosted-drop-notice".into())
                    .w_full()
                    .pb(px(2.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(m.left.meta))
                            .line_height(px(m.right.meta_line_height))
                            .text_color(a.text_subtle)
                            .child(notice),
                    )
                    .into_any_element(),
            );
        }
        if chat.waking_compute {
            banners.push(
                div()
                    .debug_selector(|| "hosted-waking-compute-notice".into())
                    .w_full()
                    .pb(px(2.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(m.left.meta))
                            .line_height(px(m.right.meta_line_height))
                            .text_color(a.text_subtle)
                            .child(t("cloud.loading.startingWorkspace")),
                    )
                    .into_any_element(),
            );
        }
        if view.approval.is_some() || view.question.is_some() {
            banners.push(self.docks.clone().into_any_element());
        }
        if !self.notices.read(cx).is_empty() {
            banners.push(self.notices.clone().into_any_element());
        }
        (banners, self.composer.clone().into_any_element())
    }

    /// Maps hosted reconnecting, error diagnostics, and exceptional run states
    /// onto the shared [`StatusCard`] and [`reconnecting_notice`].
    fn build_status_items(
        &mut self,
        chat: &CloudAgentState,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let mut items: Vec<AnyElement> = Vec::new();

        if chat.reconnecting {
            items.push(reconnecting_notice(cx));
        }
        if let Some(error) = chat.error.clone() {
            let diagnostics = error_diagnostic_lines(chat, error);
            let weak = cx.weak_entity();
            let retry = agent_button(
                "hosted-retry",
                t("common.action.retry").into(),
                ButtonTone::Secondary,
                false,
                &a,
            )
            .on_click(cx.listener(|s, _, _, _| s.chat.retry()));
            items.push(
                StatusCard::new(t(error_label_key(chat.error_status, chat.error_code)))
                    .tone(StatusTone::Blocking)
                    .diagnostics(Some(DiagnosticsBlock {
                        id: "hosted-diagnostics".into(),
                        selector: Some("hosted-diagnostics".into()),
                        open: self.diagnostics_open,
                        lines: diagnostics,
                        on_toggle: Rc::new(move |_, cx| {
                            let _ = weak.update(cx, |s, cx| {
                                s.diagnostics_open = !s.diagnostics_open;
                                cx.notify();
                            });
                        }),
                    }))
                    .actions(vec![retry.into_any_element()])
                    .into_any_element(),
            );
        }
        if let Some(state) = exceptional_state(chat) {
            let mut card = StatusCard::new(t(&format!("cloud.agent.{state}")))
                .tone(StatusTone::Neutral);
            if let Some(code) = chat.runs.last().and_then(|run| run.snapshot.code.clone()) {
                card = card.description(format!("{}: {code}", t("agent.header.diagnostics")));
            }
            items.push(card.into_any_element());
        }
        items
    }
}

impl Render for CloudAgentConversation {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (snapshot, _, view) = self.read();
        let header = self.build_task_bar(&snapshot);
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
        let (dock_banners, footer) = self.build_dock(&snapshot, &view, cx);

        ChatSessionShell::new(self.transcript.clone())
            .header(header)
            .status_items(status_items)
            .empty_state(empty)
            .dock_banners(dock_banners)
            .footer(Some(footer))
            .build(cx)
            .on_action(cx.listener(|s, _: &SubmitPrompt, window, cx| s.submit(window, cx)))
            .on_drop(cx.listener(|s, drag: &ResourceDrag, window, cx| {
                s.drop_resources(drag, window, cx)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::project_cloud_agent_runs;
    use super::*;
    use core::prelude::v1::test;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    #[test]
    fn error_label_only_reports_busy_for_agent_session_busy() {
        assert_eq!(
            error_label_key(Some(409), Some("agent_session_busy")),
            "cloud.agent.busy"
        );
        assert_eq!(
            error_label_key(Some(409), Some("agent_model_unconfigured")),
            "native.cloudAgent.modelUnconfigured"
        );
        assert_eq!(
            error_label_key(Some(409), Some("project_agent_not_ready")),
            "native.cloudAgent.projectNotReady"
        );
        assert_eq!(
            error_label_key(Some(409), Some("agent_unavailable")),
            "native.cloudAgent.unavailable"
        );
        assert_eq!(
            error_label_key(Some(409), Some("workbench_not_running")),
            "native.cloudAgent.workspaceChanged"
        );
        assert_eq!(
            error_label_key(Some(503), Some("managed_agent_inference_disabled")),
            "native.cloudAgent.serviceUnavailable"
        );
        // An unknown HTTP 409 must never falsely claim an active task.
        assert_eq!(
            error_label_key(Some(409), None),
            "native.cloudAgent.conflict"
        );
        assert_eq!(
            error_label_key(Some(409), Some("unknown_conflict")),
            "native.cloudAgent.conflict"
        );
    }

    #[test]
    fn diagnostics_surface_status_code_and_request_id() {
        let state = CloudAgentState {
            error_status: Some(409),
            error_code: Some("agent_model_unconfigured"),
            error_request_id: Some("req-xyz".into()),
            ..Default::default()
        };
        assert_eq!(
            error_diagnostic_lines(&state, "The service rejected this request.".into()),
            vec![
                "HTTP 409 · agent_model_unconfigured".to_owned(),
                "Request ID: req-xyz".to_owned(),
                "The service rejected this request.".to_owned(),
            ]
        );
    }

    // ----------------------------------------------------- approvals
    use crate::cloud::auth::Cancellation;
    use crate::cloud::auth::model::ApiRequest;
    use crate::features::cloud::agent::Hub;
    use crate::wake::Wake;
    use crate::workspace::cloud::agent::{Client, Error, Event, Transport};
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    /// A Cloud whose run waits for approval of one `bash` call.
    #[derive(Default)]
    struct Waiting {
        /// The approval requests received: path and body.
        approvals: Mutex<Vec<(String, Value)>>,
        /// Refuse approvals with HTTP 403.
        refuse: AtomicBool,
        decided: AtomicBool,
    }
    impl Waiting {
        fn run(&self, request: &str) -> Value {
            let decided = self.decided.load(Ordering::SeqCst);
            json!({"id": "run-1", "project_id": "project-a", "workbench_id": "wb-1",
                "agent_id": "agent-1", "session_id": "session-1", "request_id": request,
                "prompt": "Clean the build folder",
                "state": if decided { "running" } else { "waiting_approval" },
                "sequence": if decided { 4 } else { 2 }, "snapshot": {"text": "Working"},
                "tools": [{"call_id": "call-1", "name": "bash",
                    "input": {"command": "rm -r build"},
                    "state": if decided { "approved" } else { "waiting" }}],
                "created_at": "2026-11-01T00:00:00Z", "updated_at": "2026-11-01T00:00:00Z"})
        }
    }
    impl Transport for Waiting {
        fn request(&self, request: ApiRequest) -> Result<Value, Error> {
            if request.path.contains("/approvals/") {
                self.approvals.lock().unwrap().push((
                    request.path.clone(),
                    request.body.clone().unwrap_or_default(),
                ));
                if self.refuse.load(Ordering::SeqCst) {
                    return Err(Error {
                        status: Some(403),
                        code: None,
                        request_id: Some("req-403".into()),
                        unknown: false,
                        message: "Only the person who asked can approve.".into(),
                    });
                }
                self.decided.store(true, Ordering::SeqCst);
            }
            let id = request
                .body
                .as_ref()
                .and_then(|b| b["request_id"].as_str().map(str::to_owned))
                .unwrap_or_else(|| "req".into());
            Ok(self.run(&id))
        }
        fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
            std::thread::sleep(std::time::Duration::from_millis(20));
            Ok(vec![])
        }
    }

    type Fixture<'a> = (
        Entity<CloudAgentConversation>,
        Arc<Waiting>,
        tempfile::TempDir,
        &'a mut VisualTestContext,
    );
    fn settle(
        cx: &mut VisualTestContext,
        what: &str,
        ready: &dyn Fn(&mut VisualTestContext) -> bool,
    ) {
        // Generous: coverage instrumentation on shared CI runners is slow.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !ready(cx) {
            cx.run_until_parked();
            assert!(
                std::time::Instant::now() < deadline,
                "{what} did not settle"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    /// A hosted conversation whose submitted prompt is waiting for approval.
    fn waiting(cx: &mut TestAppContext, refuse: bool) -> Fixture<'_> {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        crate::localization::set_current("en");
        let cloud = Arc::new(Waiting::default());
        cloud.refuse.store(refuse, Ordering::SeqCst);
        let dir = tempfile::tempdir().unwrap();
        let hub = Hub::new(
            Client::new(cloud.clone(), "project-a".into(), "wb-1".into()),
            "puppyone-cloud://test/approvals".into(),
            dir.path().to_path_buf(),
            Box::new(|| {}),
        );
        let (wake, changes) = Wake::channel();
        let controller = CloudAgentController::new(hub, "tab:0", None, wake).unwrap();
        let (conversation, cx) = cx.add_window_view(|window, cx| {
            CloudAgentConversation::new(controller, changes, window, cx)
        });
        conversation.update(cx, |c, _| c.chat().submit("Clean the build folder".into()));
        let watched = conversation.clone();
        // Ready means drawn: the state can hold the approval a frame before
        // the dock that offers it is laid out.
        settle(cx, "the approval", &move |cx| {
            let state = watched.read_with(cx, |c, _| c.chat().snapshot());
            if project_cloud_agent_runs(&state.runs).approvals.is_empty() {
                return false;
            }
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("agent-approval:accept").is_some()
                && cx.debug_bounds("agent-approval:decline").is_some()
        });
        (conversation, cloud, dir, cx)
    }
    fn press(cx: &mut VisualTestContext, decision: &'static str) {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let at = cx
            .debug_bounds(decision)
            .unwrap_or_else(|| panic!("{decision} is offered"))
            .center();
        cx.simulate_click(at, Modifiers::default());
    }

    /// A run waiting for approval shows the waiting call in the shared
    /// approval dock; Allow sends the person's decision for that exact run
    /// and call, once, and the run goes on.
    #[gpui::test]
    fn a_waiting_run_shows_its_call_and_allow_sends_the_decision(cx: &mut TestAppContext) {
        let (conversation, cloud, _dir, cx) = waiting(cx, false);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("agent-approval-title:bash").is_some());
        assert!(cx.debug_bounds("agent-approval:decline").is_some());
        assert!(cx.debug_bounds("agent-approval:accept").is_some());
        assert!(
            cx.debug_bounds("agent-approval-status:Needs your approval")
                .is_some()
        );
        assert!(
            cloud.approvals.lock().unwrap().is_empty(),
            "nothing before the click"
        );
        press(cx, "agent-approval:accept");
        settle(cx, "the decision", &|_| {
            !cloud.approvals.lock().unwrap().is_empty()
        });
        let sent = cloud.approvals.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, "/agents/runs/run-1/approvals/call-1");
        assert_eq!(sent[0].1["allow"], true);
        assert!(
            sent[0].1["decision_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
        );
        // The run moved on: the dock is gone and nothing was asked twice.
        settle(cx, "the dock leaving", &|cx| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("agent-approval:accept").is_none()
        });
        assert_eq!(cloud.approvals.lock().unwrap().len(), 1);
        assert_eq!(
            conversation.read_with(cx, |c, _| c.chat().snapshot().error),
            None
        );
    }

    /// Deny sends `allow: false` for the same call.
    #[gpui::test]
    fn deny_sends_the_refusal_for_the_waiting_call(cx: &mut TestAppContext) {
        let (_conversation, cloud, _dir, cx) = waiting(cx, false);
        press(cx, "agent-approval:decline");
        settle(cx, "the decision", &|_| {
            !cloud.approvals.lock().unwrap().is_empty()
        });
        let sent = cloud.approvals.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, "/agents/runs/run-1/approvals/call-1");
        assert_eq!(sent[0].1["allow"], false);
    }

    /// A refused decision (only the submitter may decide) is reported and
    /// the call keeps waiting: the dock stays so the person can try again.
    #[gpui::test]
    fn a_refused_decision_is_reported_and_the_call_keeps_waiting(cx: &mut TestAppContext) {
        let (conversation, cloud, _dir, cx) = waiting(cx, true);
        press(cx, "agent-approval:accept");
        settle(cx, "the refusal", &|cx| {
            conversation.read_with(cx, |c, _| {
                let state = c.chat().snapshot();
                state.error_status == Some(403) && state.resolving.is_none()
            })
        });
        let state = conversation.read_with(cx, |c, _| c.chat().snapshot());
        assert_eq!(state.error_request_id.as_deref(), Some("req-403"));
        assert_eq!(cloud.approvals.lock().unwrap().len(), 1);
        assert_eq!(
            project_cloud_agent_runs(&state.runs).approvals.len(),
            1,
            "the call is still waiting"
        );
        assert_eq!(
            error_label_key(state.error_status, state.error_code),
            "cloud.agent.permissionDenied"
        );
        assert!(cx.debug_bounds("agent-approval:accept").is_some());
        // Trying again sends the same decision again.
        press(cx, "agent-approval:accept");
        settle(cx, "the retry", &|_| {
            cloud.approvals.lock().unwrap().len() == 2
        });
        let sent = cloud.approvals.lock().unwrap().clone();
        assert_eq!(sent[0].1["decision_id"], sent[1].1["decision_id"]);
    }

    #[gpui::test]
    fn empty_hosted_chat_toggles_between_private_and_team_channel(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        crate::localization::set_current("en");
        let dir = tempfile::tempdir().unwrap();
        let cloud = Arc::new(Waiting::default());
        let hub = Hub::new_with_user(
            Client::new(cloud, "project-a".into(), "wb-1".into()),
            "puppyone-cloud://api/user-bob/project-a/root/".into(),
            dir.path().to_path_buf(),
            Some("user-bob".into()),
            Box::new(|| {}),
        );
        hub.set_team_machine(true);
        let (wake, changes) = Wake::channel();
        let chat = CloudAgentController::new_with_shared(hub, "empty-tab", None, true, wake)
            .unwrap();
        let (conversation, cx) = cx.add_window_view(|window, cx| {
            CloudAgentConversation::new(chat, changes, window, cx)
        });
        settle(cx, "empty hosted chat ready", &|cx| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("hosted-channel-private").is_some()
                && cx.debug_bounds("hosted-channel-team").is_some()
        });
        assert!(conversation.read_with(cx, |c, _| c.chat().snapshot().is_shared()));

        press(cx, "hosted-channel-private");
        settle(cx, "private toggled on", &|cx| {
            !conversation.read_with(cx, |c, _| c.chat().snapshot().is_shared())
        });
        press(cx, "hosted-channel-team");
        settle(cx, "team visible toggled back on", &|cx| {
            conversation.read_with(cx, |c, _| c.chat().snapshot().is_shared())
        });
    }

    #[gpui::test]
    fn personal_cloud_empty_chat_hides_visibility_toggle(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        crate::localization::set_current("en");
        let dir = tempfile::tempdir().unwrap();
        let cloud = Arc::new(Waiting::default());
        let hub = Hub::new_with_user(
            Client::new(cloud, "project-personal".into(), "wb-1".into()),
            "puppyone-cloud://api/user-bob/project-personal/root/".into(),
            dir.path().to_path_buf(),
            Some("user-bob".into()),
            Box::new(|| {}),
        );
        // Personal Cloud Computer: team_machine stays false.
        let (wake, changes) = Wake::channel();
        let chat = CloudAgentController::new(hub, "personal-tab", None, wake).unwrap();
        let (_conversation, cx) = cx.add_window_view(|window, cx| {
            CloudAgentConversation::new(chat, changes, window, cx)
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("hosted-channel-team").is_none());
        assert!(cx.debug_bounds("hosted-channel-private").is_none());
    }

    #[derive(Default)]
    struct TeammateTaskCloud {
        takeover_calls: Mutex<Vec<String>>,
        taken_over: AtomicBool,
    }
    impl Transport for TeammateTaskCloud {
        fn request(&self, request: ApiRequest) -> Result<Value, Error> {
            if request.path.ends_with("/takeover") {
                self.takeover_calls.lock().unwrap().push(request.path);
                self.taken_over.store(true, Ordering::SeqCst);
                return Ok(json!({
                    "id": "session-team-1",
                    "agent_id": "agent-1",
                    "title": "Q2 report",
                    "mode": "cloud_pi",
                    "visibility": "project",
                    "owner_user_id": "user-bob",
                    "owner_name": "Bob",
                    "updated_at": "2026-12-04T01:05:00Z"
                }));
            }
            if request.path.ends_with("/runs") {
                let owner_id = if self.taken_over.load(Ordering::SeqCst) {
                    "user-bob"
                } else {
                    "user-alice"
                };
                let owner_name = if self.taken_over.load(Ordering::SeqCst) {
                    "Bob"
                } else {
                    "Alice"
                };
                return Ok(json!({
                    "data": [{
                        "id": "run-1",
                        "project_id": "project-team",
                        "workbench_id": "wb-1",
                        "agent_id": "agent-1",
                        "session_id": "session-team-1",
                        "request_id": "req-1",
                        "user_id": "user-alice",
                        "sender_name": "Alice",
                        "session_visibility": "project",
                        "session_owner_user_id": owner_id,
                        "session_owner_name": owner_name,
                        "prompt": "Draft the Q2 report",
                        "state": "completed",
                        "sequence": 2,
                        "snapshot": {"text": "Here is the Q2 summary."},
                        "tools": [],
                        "created_at": "2026-12-04T01:00:00Z",
                        "updated_at": "2026-12-04T01:01:00Z"
                    }]
                }));
            }
            Ok(json!({}))
        }
        fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
            std::thread::sleep(std::time::Duration::from_millis(20));
            Ok(vec![])
        }
    }

    #[gpui::test]
    fn teammate_task_shows_readonly_dock_and_takeover_unlocks_composer(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        crate::localization::set_current("en");
        let dir = tempfile::tempdir().unwrap();
        let cloud = Arc::new(TeammateTaskCloud::default());
        let hub = Hub::new_with_user(
            Client::new(cloud.clone(), "project-team".into(), "wb-1".into()),
            "puppyone-cloud://api/user-bob/project-team/root/".into(),
            dir.path().to_path_buf(),
            Some("user-bob".into()),
            Box::new(|| {}),
        );
        hub.set_team_machine(true);
        let session = crate::workspace::cloud::agent::Session {
            id: "session-team-1".into(),
            agent_id: "agent-1".into(),
            title: Some("Q2 report".into()),
            mode: "cloud_pi".into(),
            visibility: Some("project".into()),
            owner_user_id: Some("user-alice".into()),
            owner_name: Some("Alice".into()),
            updated_at: "2026-12-04T01:01:00Z".into(),
        };
        let (wake, changes) = Wake::channel();
        let chat = CloudAgentController::new_with_shared(hub, "team-tab", Some(session), true, wake)
            .unwrap();
        let (conversation, cx) = cx.add_window_view(|window, cx| {
            CloudAgentConversation::new(chat, changes, window, cx)
        });
        settle(cx, "teammate read-only dock ready", &|cx| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.debug_bounds("hosted-readonly-dock").is_some()
                && cx.debug_bounds("hosted-task-owner").is_some()
                && cx.debug_bounds("hosted-task-fork").is_some()
                && cx.debug_bounds("hosted-task-takeover").is_some()
        });
        assert!(conversation.read_with(cx, |c, _| c.chat().snapshot().is_teammate_task()));

        press(cx, "hosted-task-takeover");
        settle(cx, "takeover unlocks composer", &|cx| {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            !conversation.read_with(cx, |c, _| c.chat().snapshot().is_teammate_task())
                && cx.debug_bounds("hosted-readonly-dock").is_none()
                && cx.debug_bounds("hosted-task-handoff-notice").is_some()
        });
        assert_eq!(
            cloud.takeover_calls.lock().unwrap().as_slice(),
            &["/agents/sessions/session-team-1/takeover"]
        );
    }

    #[gpui::test]
    fn cloud_session_shares_chat_shell_geometry_and_capability_composer_slots(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        crate::localization::set_current("en");
        let dir = tempfile::tempdir().unwrap();
        let cloud = Arc::new(Waiting::default());
        let hub = Hub::new_with_user(
            Client::new(cloud, "project-team".into(), "wb-1".into()),
            "puppyone-cloud://api/user-bob/project-team/root/".into(),
            dir.path().to_path_buf(),
            Some("user-bob".into()),
            Box::new(|| {}),
        );
        hub.set_team_machine(true);
        let (wake, changes) = Wake::channel();
        let chat =
            CloudAgentController::new_with_shared(hub, "parity-tab", None, true, wake).unwrap();
        let (_conversation, cx) = cx.add_window_view(|window, cx| {
            CloudAgentConversation::new(chat, changes, window, cx)
        });
        cx.simulate_resize(gpui::size(px(640.), px(720.)));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let panel = cx
            .debug_bounds("agent-chat-panel")
            .expect("Cloud renders inside shared ChatSessionShell");
        let dock = cx
            .debug_bounds("agent-dock")
            .expect("Cloud renders inside shared ChatSessionShell dock");
        let composer = cx
            .debug_bounds("agent-composer-input")
            .expect("Cloud renders shared ComposerView");
        // Narrow viewport (< 680 + 48): composer sits strictly inside the shared 24px gutter
        // and 20px bottom dock padding (identical to Local AgentChatTabPanel).
        assert!(
            f32::from(composer.origin.x - dock.origin.x) >= crate::features::chat_session::CHAT_GUTTER - 1.,
            "Cloud composer must use shared CHAT_GUTTER ({}px), got composer={composer:?} dock={dock:?}",
            crate::features::chat_session::CHAT_GUTTER
        );
        assert!(
            f32::from(panel.bottom() - composer.bottom()) >= crate::features::chat_session::DOCK_BOTTOM_PADDING,
            "Cloud composer must use shared DOCK_BOTTOM_PADDING ({}px), got panel={panel:?} composer={composer:?}",
            crate::features::chat_session::DOCK_BOTTOM_PADDING
        );
        // Capability-driven composer: no dead disabled `+` attach button,
        // fixed-runtime badge sits beside Send, and Team Cloud draft toggle sits inside toolbar.
        assert!(
            cx.debug_bounds("agent-runtime-badge").is_some(),
            "Cloud composer renders fixed-runtime badge beside Send"
        );
        assert!(
            cx.debug_bounds("hosted-channel-team").is_some()
                && cx.debug_bounds("hosted-channel-private").is_some(),
            "Empty Team Cloud draft renders VisibilityToggle inside composer toolbar"
        );
    }

    #[gpui::test]
    fn cloud_conversation_stages_pasted_png_images_and_enforces_limit(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let cloud = Arc::new(Waiting::default());
        let hub = Hub::new_with_user(
            Client::new(cloud, "project-img".into(), "wb-1".into()),
            "puppyone-cloud://api/user-bob/project-img/root/".into(),
            dir.path().to_path_buf(),
            Some("user-bob".into()),
            Box::new(|| {}),
        );
        let (wake, changes) = Wake::channel();
        let chat =
            CloudAgentController::new_with_shared(hub, "img-tab", None, false, wake).unwrap();
        let (conversation, cx) = cx.add_window_view(|window, cx| {
            CloudAgentConversation::new(chat, changes, window, cx)
        });
        cx.run_until_parked();

        let mut png = Vec::new();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([0x10, 0x80, 0xF0, 0xFF]))
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode png");

        // Paste 5 images -> first 4 stage cleanly, 5th surfaces limit notice.
        let pasted = crate::ui::form_input::PastedFiles {
            images: (0..5)
                .map(|_| Image::from_bytes(ImageFormat::Png, png.clone()))
                .collect(),
            paths: Vec::new(),
        };
        conversation.update_in(cx, |s, window, cx| {
            s.stage_pasted_images(&pasted, window, cx);
            assert_eq!(s.draft_images.len(), 4);
            assert_eq!(s.draft_previews.len(), 4);
            assert!(s.drop_notice.is_some());
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            cx.debug_bounds("agent-attachment:pasted-image-1.png:ready")
                .is_some(),
            "staged Cloud image renders on shared 40px visual attachment shelf"
        );
    }
}
