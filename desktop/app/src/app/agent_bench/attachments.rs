//! Pre-launch file, folder, and image attachment ingestion, inline `@mention`
//! token rendering, visual thumbnail shelf, and seeded handoff to a newly
//! created local Agent chat tab.
use super::state::{StagedAttachment, StagedAttachmentKind, same_root, workspace_relative_path};
use super::*;
use crate::agent::contract::reference_input::classify_agent_attachment;
use crate::agent::contract::session_port::{AttachmentKind, InlineAttachment, MachineCapabilities};
use crate::features::chat_session::{
    AgentTheme, SeededAttachment, SeededPromptSegment, SeededSubmission, attachment_thumbnail,
    prompt_chip, mime_for,
};
use crate::localization::{Arg, t as tr, tf};
use crate::theme;
use crate::theme::visuals;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, tooltip};
use crate::ui::form_input::{PastedFiles, TokenRenderer};
use crate::ui::resource_drag::ResourceDrag;
use crate::workspace::cloud::agent::CloudAttachment;
use base64::Engine as _;
use gpui_kit::base::h_flex;
use std::path::PathBuf;
use std::sync::Arc;

/// The same atomic editor tokens as in an open conversation.
pub(super) fn launcher_token_renderer(
    launcher: WeakEntity<AgentBenchLauncher>,
    slot: LauncherSlot,
) -> TokenRenderer {
    Rc::new(move |token, _, cx| {
        let a = AgentTheme::new(&cx.palette());
        let launcher = launcher.clone();
        let id = token.token().id().to_string();
        prompt_chip(
            token,
            &a,
            crate::agent::contract::dto::ReferenceStatus::Ready,
            move |remove, w, cx| {
                let _ = launcher.update(cx, |this, cx| {
                    if remove {
                        this.remove_attachment(slot, &id, w, cx);
                        this.on_input_changed(slot, cx);
                    } else if let Some(page) = this.pages.get_mut(&slot) {
                        page.computer.change();
                    }
                    if let Some(input) = this.pages.get(&slot).and_then(|p| p.input.as_ref()) {
                        input.focus_handle(cx).focus(w, cx);
                    }
                    cx.notify();
                });
            },
        )
    })
}

fn is_image_path(path: &std::path::Path, display_name: &str) -> (String, bool) {
    if path.is_dir() {
        return (String::new(), false);
    }
    let mime = mime_for(display_name).to_owned();
    let is_image = classify_agent_attachment(&mime, display_name) == "image";
    (mime, is_image)
}

/// The attachment's card picture: a small thumbnail made in the background
/// (none while it is being made).
fn visual_image_source(
    attachment: &StagedAttachment,
    window: &mut Window,
    cx: &mut App,
) -> Option<ImageSource> {
    let id = attachment.id.as_str();
    let picture = match &attachment.kind {
        StagedAttachmentKind::InlineFile { mime, bytes, .. } => {
            let hint = if attachment
                .display_name
                .to_ascii_lowercase()
                .ends_with(".svg")
            {
                attachment.display_name.as_str()
            } else {
                mime.as_str()
            };
            attachment_thumbnail((id, bytes.len()), hint, window, cx, || {
                let bytes = bytes.clone();
                move || Some(bytes.to_vec())
            })
        }
        StagedAttachmentKind::WorkspacePath { path, .. }
        | StagedAttachmentKind::ExternalFile { path, .. } => {
            let hint = path.to_string_lossy();
            attachment_thumbnail((id, path), &hint, window, cx, || {
                let path = path.clone();
                move || std::fs::read(path).ok()
            })
        }
    };
    picture.ready().cloned().map(ImageSource::Render)
}

impl AgentBenchLauncher {
    /// Resolves the effective root path of a launcher tab (its per-tab root in
    /// ADE View global-tabs mode, falling back to `self.shown.root`).
    fn slot_tab_root(&self, tab: Option<Id>, cx: &App) -> Option<PathBuf> {
        tab.and_then(|id| {
            self.workbench
                .upgrade()
                .and_then(|wb| wb.read(cx).tab_root(id).cloned())
        })
        .or_else(|| self.shown.root.clone())
    }

    /// Handles workspace entries dragged from the Explorer or ADE right-sidebar
    /// `Files` browser onto the launcher page or composer card. Supports both
    /// local workspaces (inline `@path` chips + 40px image shelf) and Cloud
    /// Machines (inline `@relative/path` chips scoped to the same Cloud project).
    pub(super) fn drop_resources(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        drag: &ResourceDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab_root = self.slot_tab_root(tab, cx);
        if self.is_remote_slot(slot, tab_root.as_deref()) {
            self.set_notice(slot, tr("agent.reference.workspaceMismatch"), cx);
            return;
        }
        if let Some(cloud_project) = self.slot_cloud_project(slot, tab_root.as_deref()) {
            match drag.cloud_project_id() {
                Some(project_id) if project_id == cloud_project => {
                    let rel_paths = drag.relative_paths();
                    if rel_paths.is_empty() {
                        self.set_notice(slot, tr("agent.reference.resourceUnavailable"), cx);
                        return;
                    }
                    self.add_cloud_paths(slot, group, tab, rel_paths, window, cx);
                }
                None if drag.workspace.is_none() => {
                    self.set_notice(slot, tr("agent.reference.resourceUnavailable"), cx);
                }
                _ => {
                    self.set_notice(slot, tr("agent.reference.workspaceMismatch"), cx);
                }
            }
            return;
        }
        let Some(drag_root) = drag.workspace.as_ref().and_then(|w| w.local_root()) else {
            self.set_notice(slot, tr("agent.reference.resourceUnavailable"), cx);
            return;
        };
        let Some(shown_root) = tab_root else {
            self.set_notice(slot, tr("agent.reference.resourceUnavailable"), cx);
            return;
        };
        let Some(paths) = drag.local_paths().filter(|paths| !paths.is_empty()) else {
            self.set_notice(slot, tr("agent.reference.resourceUnavailable"), cx);
            return;
        };
        if !same_root(drag_root, &shown_root) {
            // A new chat without a folder takes the folder of the first file
            // dropped on it; one that has a folder keeps it unless every
            // dropped entry already resides inside that folder.
            let adopted = tab.is_some_and(|tab| {
                same_root(&crate::platform::paths::home_dir(), &shown_root)
                    && self.set_draft_folder(slot, group, tab, drag_root.to_path_buf(), window, cx)
            });
            let contained = !adopted
                && paths
                    .iter()
                    .all(|path| workspace_relative_path(&shown_root, path).is_some());
            if !adopted && !contained {
                self.set_notice(slot, tr("agent.reference.workspaceMismatch"), cx);
                return;
            }
        }
        self.add_workspace_paths(slot, group, tab, paths, window, cx);
    }

    /// Inserts deduplicated atomic `@relative/path` mention tokens for Cloud
    /// workspace entries dragged onto a Cloud blank chat launcher.
    fn add_cloud_paths(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        relative_paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.ensure_page_input(slot, group, tab, window, cx);
        self.clear_notice(slot);

        let mut existing_labels: std::collections::HashSet<String> = {
            let input = input.read(cx);
            let text = input.current_text(cx);
            input
                .token_spans(cx)
                .into_iter()
                .filter_map(|(_, range)| text.get(range).map(str::to_owned))
                .collect()
        };
        let mut token_insertions: Vec<(String, String)> = Vec::new();
        for relative_path in relative_paths {
            let label = format!("@{relative_path}");
            if !existing_labels.insert(label.clone()) {
                continue;
            }
            let id = self.page_mut(slot, cx).alloc_attachment_id();
            token_insertions.push((id, label));
        }

        if !token_insertions.is_empty() {
            input.update(cx, |i, cx| {
                i.insert_tokens(&token_insertions, window, cx);
            });
        }
        input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Stages workspace-scoped local paths on `slot`: raster/SVG images appear
    /// on the thumbnail visual shelf; all other files/folders insert atomic
    /// `@relative/path` mention tokens into the page's prompt input.
    pub(super) fn add_workspace_paths(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab_root = self.slot_tab_root(tab, cx);
        if self.is_slot_cloud(slot, tab_root.as_deref())
            || self.is_remote_slot(slot, tab_root.as_deref())
        {
            return;
        }
        let Some(root) = tab_root else {
            self.set_notice(slot, tr("agent.reference.resourceUnavailable"), cx);
            return;
        };
        let input = self.ensure_page_input(slot, group, tab, window, cx);
        self.clear_notice(slot);

        let mut token_insertions: Vec<(String, String)> = Vec::new();
        let mut mismatched = false;

        for path in paths {
            let Some(relative_path) = workspace_relative_path(&root, &path) else {
                mismatched = true;
                continue;
            };
            let display_name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| relative_path.clone());
            let (_mime, is_image) = is_image_path(&path, &display_name);

            let already = self.pages.get(&slot).is_some_and(|page| {
                page.attachments.iter().any(|att| {
                    matches!(
                        &att.kind,
                        StagedAttachmentKind::WorkspacePath { relative_path: rel, .. }
                            if rel == &relative_path
                    )
                })
            });
            if already {
                continue;
            }

            let id = self.page_mut(slot, cx).alloc_attachment_id();
            if !is_image {
                token_insertions.push((id.clone(), format!("@{relative_path}")));
            }
            self.page_mut(slot, cx).attachments.push(StagedAttachment {
                id,
                display_name,
                is_image,
                kind: StagedAttachmentKind::WorkspacePath {
                    path,
                    relative_path,
                },
            });
        }

        if mismatched {
            self.set_notice(slot, tr("agent.reference.workspaceMismatch"), cx);
        }

        if !token_insertions.is_empty() {
            input.update(cx, |i, cx| {
                i.insert_tokens(&token_insertions, window, cx);
            });
        }
        input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn cloud_image_count(&self, slot: LauncherSlot) -> usize {
        self.pages
            .get(&slot)
            .map(|p| p.attachments.iter().filter(|a| a.is_image).count())
            .unwrap_or(0)
    }

    /// Validates and stages a single image payload for a Cloud launcher target
    /// using `MachineCapabilities::cloud_computer()` limits.
    fn stage_cloud_image_bytes(
        &mut self,
        slot: LauncherSlot,
        display_name: String,
        mime: &'static str,
        format: ImageFormat,
        bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let caps = MachineCapabilities::cloud_computer(Vec::new());
        if self.cloud_image_count(slot) >= caps.attachments.max_images {
            return Err(format!(
                "At most {} images can be attached per message.",
                caps.attachments.max_images
            ));
        }
        let data_base64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let inline = InlineAttachment {
            kind: AttachmentKind::Image,
            name: display_name.clone(),
            mime_type: mime.to_owned(),
            data_base64,
        };
        inline
            .validate_image(caps.attachments.max_image_bytes)
            .map_err(|err| err.message)?;
        let id = self.page_mut(slot, cx).alloc_attachment_id();
        self.page_mut(slot, cx).attachments.push(StagedAttachment {
            id,
            display_name,
            is_image: true,
            kind: StagedAttachmentKind::InlineFile {
                mime: mime.to_owned(),
                format: Some(format),
                bytes: Arc::new(bytes),
            },
        });
        Ok(())
    }

    fn cloud_image_format_and_mime(path: &std::path::Path) -> Option<(ImageFormat, &'static str)> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        match ext.as_deref() {
            Some("png") => Some((ImageFormat::Png, "image/png")),
            Some("jpg" | "jpeg") => Some((ImageFormat::Jpeg, "image/jpeg")),
            Some("gif") => Some((ImageFormat::Gif, "image/gif")),
            Some("webp") => Some((ImageFormat::Webp, "image/webp")),
            _ => None,
        }
    }

    /// Whether `slot` has any valid staged image attachments ready to send to Cloud.
    pub(super) fn has_cloud_attachments(&self, slot: LauncherSlot) -> bool {
        self.cloud_image_count(slot) > 0
    }

    /// Converts staged image attachments on `slot` into [`CloudAttachment`]s
    /// validated against [`MachineCapabilities::cloud_computer()`].
    pub(super) fn build_cloud_attachments(&self, slot: LauncherSlot) -> Vec<CloudAttachment> {
        let Some(page) = self.pages.get(&slot) else {
            return Vec::new();
        };
        let caps = MachineCapabilities::cloud_computer(Vec::new());
        let mut out = Vec::new();
        for att in &page.attachments {
            if !att.is_image || out.len() >= caps.attachments.max_images {
                continue;
            }
            let (mime_type, bytes) = match &att.kind {
                StagedAttachmentKind::InlineFile { mime, bytes, .. } => {
                    (mime.clone(), (**bytes).clone())
                }
                StagedAttachmentKind::ExternalFile { path, mime } => {
                    let Ok(bytes) = std::fs::read(path) else {
                        continue;
                    };
                    (mime.clone(), bytes)
                }
                StagedAttachmentKind::WorkspacePath { path, .. } => {
                    let Ok(bytes) = std::fs::read(path) else {
                        continue;
                    };
                    (mime_for(&att.display_name).to_owned(), bytes)
                }
            };
            let data_base64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            let inline = InlineAttachment {
                kind: AttachmentKind::Image,
                name: att.display_name.clone(),
                mime_type: mime_type.clone(),
                data_base64: data_base64.clone(),
            };
            if inline
                .validate_image(caps.attachments.max_image_bytes)
                .is_err()
            {
                continue;
            }
            out.push(CloudAttachment {
                kind: "image".into(),
                name: att.display_name.clone(),
                mime_type,
                data_base64,
            });
        }
        out
    }

    /// Handles external files/folders dropped from OS Finder, pasted from the
    /// clipboard, or chosen via "Add from computer". Paths inside the active
    /// workspace root are automatically normalized as workspace references.
    /// On Cloud targets, accepts PNG/JPEG/GIF/WebP images within Cloud limits.
    pub(super) fn add_external_paths(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = self.slot_tab_root(tab, cx);
        if self.is_slot_cloud(slot, root.as_deref()) {
            let input = self.ensure_page_input(slot, group, tab, window, cx);
            self.clear_notice(slot);
            let mut notice: Option<String> = None;
            for path in paths {
                if path.is_dir() {
                    if notice.is_none() {
                        notice =
                            Some("Cloud Chat supports PNG, JPEG, GIF, and WebP images.".into());
                    }
                    continue;
                }
                let Some((format, mime)) = Self::cloud_image_format_and_mime(&path) else {
                    if notice.is_none() {
                        notice =
                            Some("Cloud Chat supports PNG, JPEG, GIF, and WebP images.".into());
                    }
                    continue;
                };
                let Ok(bytes) = std::fs::read(&path) else {
                    continue;
                };
                let display_name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| "image".into());
                if let Err(err) =
                    self.stage_cloud_image_bytes(slot, display_name, mime, format, bytes, cx)
                    && notice.is_none()
                {
                    notice = Some(err);
                }
            }
            if let Some(msg) = notice {
                self.set_notice(slot, msg, cx);
            }
            input.focus_handle(cx).focus(window, cx);
            cx.notify();
            return;
        }
        let input = self.ensure_page_input(slot, group, tab, window, cx);
        self.clear_notice(slot);

        let mut workspace_paths = Vec::new();
        let mut token_insertions: Vec<(String, String)> = Vec::new();
        let mut dir_texts: Vec<String> = Vec::new();

        for path in paths {
            if let Some(root) = root.as_ref()
                && workspace_relative_path(root, &path).is_some()
            {
                workspace_paths.push(path);
                continue;
            }
            if path.is_dir() {
                dir_texts.push(path.to_string_lossy().into_owned());
                continue;
            }
            let display_name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if display_name.is_empty() {
                continue;
            }
            let (mime, is_image) = is_image_path(&path, &display_name);
            let already = self.pages.get(&slot).is_some_and(|page| {
                page.attachments.iter().any(|att| {
                    matches!(
                        &att.kind,
                        StagedAttachmentKind::ExternalFile { path: existing, .. }
                            if existing == &path
                    )
                })
            });
            if already {
                continue;
            }

            let id = self.page_mut(slot, cx).alloc_attachment_id();
            if !is_image {
                token_insertions.push((id.clone(), format!("@{display_name}")));
            }
            self.page_mut(slot, cx).attachments.push(StagedAttachment {
                id,
                display_name,
                is_image,
                kind: StagedAttachmentKind::ExternalFile { path, mime },
            });
        }

        if !workspace_paths.is_empty() {
            self.add_workspace_paths(slot, group, tab, workspace_paths, window, cx);
        }
        if !token_insertions.is_empty() {
            input.update(cx, |i, cx| {
                i.insert_tokens(&token_insertions, window, cx);
            });
        }
        for dir_text in dir_texts {
            input.update(cx, |i, cx| i.insert_text(&dir_text, window, cx));
        }
        input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Handles clipboard paste (`⌘V`) of images or files into the launcher
    /// composer.
    pub(super) fn paste_files(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        pasted: &PastedFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab_root = self.slot_tab_root(tab, cx);
        let is_cloud = self.is_slot_cloud(slot, tab_root.as_deref());
        self.clear_notice(slot);
        let existing_pasted = self
            .pages
            .get(&slot)
            .map(|p| {
                p.attachments
                    .iter()
                    .filter(|a| matches!(a.kind, StagedAttachmentKind::InlineFile { .. }))
                    .count()
            })
            .unwrap_or(0);

        let mut cloud_notice: Option<String> = None;
        for (index, image) in pasted.images.iter().enumerate() {
            if is_cloud {
                let Some((extension, mime, format)) = (match image.format {
                    ImageFormat::Png => Some(("png", "image/png", ImageFormat::Png)),
                    ImageFormat::Jpeg => Some(("jpg", "image/jpeg", ImageFormat::Jpeg)),
                    ImageFormat::Gif => Some(("gif", "image/gif", ImageFormat::Gif)),
                    ImageFormat::Webp => Some(("webp", "image/webp", ImageFormat::Webp)),
                    _ => None,
                }) else {
                    if cloud_notice.is_none() {
                        cloud_notice =
                            Some("Cloud Chat supports PNG, JPEG, GIF, and WebP images.".into());
                    }
                    continue;
                };
                let display_name =
                    format!("pasted-image-{}.{extension}", existing_pasted + index + 1);
                if let Err(err) = self.stage_cloud_image_bytes(
                    slot,
                    display_name,
                    mime,
                    format,
                    image.bytes.clone(),
                    cx,
                ) && cloud_notice.is_none()
                {
                    cloud_notice = Some(err);
                }
                continue;
            }
            let (extension, mime) = match image.format {
                ImageFormat::Jpeg => ("jpg", "image/jpeg"),
                ImageFormat::Gif => ("gif", "image/gif"),
                ImageFormat::Webp => ("webp", "image/webp"),
                ImageFormat::Svg => ("svg", "image/svg+xml"),
                ImageFormat::Bmp => ("bmp", "image/bmp"),
                ImageFormat::Tiff => ("tiff", "image/tiff"),
                _ => ("png", "image/png"),
            };
            let display_name = format!("pasted-image-{}.{extension}", existing_pasted + index + 1);
            let id = self.page_mut(slot, cx).alloc_attachment_id();
            self.page_mut(slot, cx).attachments.push(StagedAttachment {
                id,
                display_name,
                is_image: true,
                kind: StagedAttachmentKind::InlineFile {
                    mime: mime.to_owned(),
                    format: Some(image.format),
                    bytes: Arc::new(image.bytes.clone()),
                },
            });
        }

        if let Some(msg) = cloud_notice {
            self.set_notice(slot, msg, cx);
        }
        if !pasted.paths.is_empty() {
            self.add_external_paths(slot, group, tab, pasted.paths.clone(), window, cx);
        } else if !pasted.images.is_empty() {
            cx.notify();
        }
    }

    pub(super) fn attach_computer_file(
        &mut self,
        slot: LauncherSlot,
        file: &crate::features::chat_session::computers::Attachment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.pages.get_mut(&slot) else {
            return;
        };
        let Some(input) = page.input.clone() else {
            return;
        };
        if !matches!(page.target, DraftTarget::Local) {
            return;
        }
        let (mut text, mut files) =
            crate::features::chat_session::prompt_document(input.read(cx), cx);
        if let Some(caret) = page.computer.consume_file_query(&mut text, &mut files) {
            let content = crate::features::chat_session::prompt_content(&text, &files);
            input.update(cx, |field, cx| {
                field.set_content(content, window, cx);
                field.place_caret(caret, cx);
            });
        }
        let id = page.alloc_attachment_id();
        let mime = mime_for(&file.name);
        let is_image = classify_agent_attachment(mime, &file.name) == "image";
        page.attachments.push(StagedAttachment {
            id: id.clone(),
            display_name: file.name.clone(),
            is_image,
            kind: StagedAttachmentKind::InlineFile {
                mime: mime.into(),
                bytes: file.bytes.clone(),
                format: None,
            },
        });
        if !is_image {
            input.update(cx, |field, cx| {
                field.insert_tokens(&[(id, format!("@{}", file.name))], window, cx)
            });
        }
        input.focus_handle(cx).focus(window, cx);
    }

    /// Opens the OS file picker for "Add from computer".
    pub(super) fn pick_external_files(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr("agent.reference.addFromComputer").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = prompt.await {
                let _ = this.update_in(cx, |s, window, cx| {
                    s.add_external_paths(slot, group, tab, paths, window, cx);
                });
            }
        })
        .detach();
    }

    /// Removes one staged attachment (from the visual shelf or inline editor).
    pub(super) fn remove_attachment(
        &mut self,
        slot: LauncherSlot,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let removed = self
            .pages
            .get_mut(&slot)
            .is_some_and(|p| p.remove_attachment(id));
        if let Some(input) = self.pages.get(&slot).and_then(|p| p.input.clone()) {
            input.update(cx, |i, cx| {
                i.remove_token(id, window, cx);
            });
        }
        if removed {
            cx.notify();
        }
    }

    /// Synchronizes `page.attachments` whenever the user edits `page.input`,
    /// removing any non-image attachment whose `@mention` chip was deleted.
    pub(super) fn sync_page_attachments(&mut self, slot: LauncherSlot, cx: &App) {
        let Some(input) = self.pages.get(&slot).and_then(|p| p.input.clone()) else {
            return;
        };
        let live_tokens = input.read(cx).token_ids(cx);
        if let Some(page) = self.pages.get_mut(&slot) {
            page.retain_token_attachments(&live_tokens);
        }
    }

    /// Snapshots the launcher page's current text, inline mention positions,
    /// and staged attachments into a [`SeededSubmission`] for handoff to a new
    /// [`crate::features::chat_session::UnifiedChatConversation`].
    pub(super) fn build_seeded_submission(&self, slot: LauncherSlot, cx: &App) -> SeededSubmission {
        let Some(page) = self.pages.get(&slot) else {
            return SeededSubmission::default();
        };
        let Some(input) = page.input.as_ref() else {
            return SeededSubmission::default();
        };
        let text = input.read(cx).current_text(cx);
        let mut spans = input.read(cx).token_spans(cx);
        spans.sort_by_key(|(_, range)| range.start);

        let attachments: Vec<SeededAttachment> = page
            .attachments
            .iter()
            .map(|att| match &att.kind {
                StagedAttachmentKind::WorkspacePath {
                    path,
                    relative_path,
                } => SeededAttachment::WorkspacePath {
                    path: path.clone(),
                    relative_path: relative_path.clone(),
                },
                StagedAttachmentKind::ExternalFile { path, mime } => {
                    SeededAttachment::ExternalFile {
                        path: path.clone(),
                        display_name: att.display_name.clone(),
                        mime: mime.clone(),
                    }
                }
                StagedAttachmentKind::InlineFile { mime, bytes, .. } => {
                    SeededAttachment::InlineFile {
                        name: att.display_name.clone(),
                        mime: mime.clone(),
                        bytes: bytes.clone(),
                    }
                }
            })
            .collect();

        let mut segments = Vec::new();
        let mut cursor = 0usize;
        for (token_id, range) in spans {
            if range.start < cursor
                || range.end > text.len()
                || !text.is_char_boundary(range.start)
                || !text.is_char_boundary(range.end)
            {
                continue;
            }
            if range.start > cursor {
                segments.push(SeededPromptSegment::Text(
                    text[cursor..range.start].to_owned(),
                ));
            }
            if let Some(idx) = page.attachments.iter().position(|att| att.id == token_id) {
                segments.push(SeededPromptSegment::Mention(idx));
            } else {
                segments.push(SeededPromptSegment::Text(
                    text[range.start..range.end].to_owned(),
                ));
            }
            cursor = range.end;
        }
        if cursor < text.len() {
            segments.push(SeededPromptSegment::Text(text[cursor..].to_owned()));
        }

        SeededSubmission {
            text,
            segments,
            attachments,
        }
    }

    /// Renders the visual attachment shelf inside the Hero Composer
    /// card (identical card geometry and hover remove button to active chat).
    pub(super) fn render_visual_attachments(
        &self,
        slot: LauncherSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let images: Vec<StagedAttachment> = self
            .pages
            .get(&slot)?
            .attachments
            .iter()
            .filter(|att| att.is_image)
            .cloned()
            .collect();
        if images.is_empty() {
            return None;
        }
        let t_ = cx.palette();
        let a = AgentTheme::new(&t_);
        let card_style = visuals::attachments();
        let action_hover = theme::mix(t_.menu_bg, t_.text, visuals::tints().attachment_hover);
        let key_id = slot.element_key();
        let mut shelf = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_start()
            .gap(px(visuals::spacing().content))
            .pt(px(visuals::spacing().content))
            .pb(px(visuals::spacing().micro))
            .px(px(visuals::components().composer.attachment_padding));

        for attachment in images {
            let id = attachment.id.clone();
            let name = attachment.display_name.clone();
            let image = visual_image_source(&attachment, window, cx);
            let group = SharedString::from(format!("launcher-visual-attachment-{key_id}-{id}"));
            let remove_label = tf(
                "agent.reference.remove",
                &[("name", Arg::Text(name.clone()))],
            );
            let remove_id = id.clone();
            let card_selector = format!("launcher-attachment:{name}");
            let remove_selector = format!("launcher-attachment-remove:{name}");
            shelf = shelf.child(
                div()
                    .id(SharedString::from(format!(
                        "launcher-visual-card-{key_id}-{id}"
                    )))
                    .debug_selector(move || card_selector)
                    .group(group.clone())
                    .relative()
                    .size(px(card_style.card))
                    .flex_shrink_0()
                    .rounded(px(visuals::corners().button))
                    .border_1()
                    .border_color(a.border_subtle)
                    .bg(a.row_hover)
                    .tooltip(tooltip(name))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(visuals::corners().control))
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .map(|d| match image {
                                Some(image) => {
                                    d.child(img(image).size_full().object_fit(ObjectFit::Cover))
                                }
                                None => d.child(
                                    Icon::new("image")
                                        .with_size(px(card_style.image_icon))
                                        .stroke(card_style.image_stroke)
                                        .color(a.text_muted),
                                ),
                            }),
                    )
                    .child(
                        gpui_kit::base::Button::new(SharedString::from(format!(
                            "launcher-visual-remove-{key_id}-{id}"
                        )))
                        .accessibility_label(remove_label)
                        .debug_selector(move || remove_selector)
                        .absolute()
                        .top(px(-card_style.remove_offset))
                        .right(px(-card_style.remove_offset))
                        .size(px(card_style.remove_button))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(t_.menu_bg)
                        .invisible()
                        .group_hover(group, |s| s.visible())
                        .hover(move |s| s.bg(action_hover))
                        .cursor(theme::clickable_cursor())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |s, _, w, cx| {
                            cx.stop_propagation();
                            s.remove_attachment(slot, &remove_id, w, cx);
                        }))
                        .child(
                            Icon::new("x")
                                .with_size(px(card_style.remove_icon))
                                .stroke(card_style.remove_stroke)
                                .color(a.text_muted),
                        ),
                    ),
            );
        }

        Some(shelf.into_any_element())
    }
}
