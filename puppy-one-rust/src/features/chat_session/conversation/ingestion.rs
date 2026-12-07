//! Multimodal image staging, workspace `@mention` drag-and-drop, and HTML File
//! Mode context staging for [`super::UnifiedChatConversation`].
use super::UnifiedChatConversation;
use crate::agent::contract::dto::{DraftReference, EntryType, ReferenceKind, ReferenceStatus};
use crate::agent::contract::session_port::{
    AttachmentKind, InlineAttachment, MachineCapabilities,
};
use crate::localization::t;
use crate::ui::form_input::PastedFiles;
use crate::ui::resource_drag::ResourceDrag;
use base64::Engine as _;
use gpui::*;

impl UnifiedChatConversation {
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

        for image in &pasted.images {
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
            let name = format!("pasted-image-{}.{ext}", self.next_ref_id);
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

    pub(super) fn stage_one_image(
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

    /// Workspace entries dragged from this machine's file browser become
    /// inline `@relative/path` mentions in the prompt; drags from other
    /// machines or workspaces are refused with a subtle status notice.
    pub(super) fn drop_resources(
        &mut self,
        drag: &ResourceDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (snapshot, _, view) = self.read_state();
        if snapshot.is_teammate_readonly() || view.composer_disabled {
            return;
        }
        if let Some(target_project) = self.controller().project_id() {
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
            if self.add_workspace_mention(rel, single_dir) {
                added = true;
            }
        }
        self.drop_notice = None;
        if added {
            self.on_state_change(window, cx);
        } else {
            cx.notify();
        }
        self.focus_composer(window, cx);
    }

    pub(super) fn add_workspace_mention(&mut self, rel: String, is_dir: bool) -> bool {
        let already = self
            .draft_references
            .iter()
            .any(|reference| reference.relative_path.as_deref() == Some(rel.as_str()));
        if already {
            return false;
        }
        let id = format!("unified-ref-{}", self.next_ref_id);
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
            entry_type: Some(if is_dir {
                EntryType::Directory
            } else {
                EntryType::File
            }),
            relative_path: Some(rel),
            display_name,
            status: ReferenceStatus::Ready,
            ..Default::default()
        });
        true
    }

    /// Stages HTML File Mode context (`@<workspace_rel_path>`, optional PNG
    /// bytes, and structured prompt text) into the unified composer across any
    /// machine backend (Local, Remote Host, Cloud Hosted, Cloud Personal BYO).
    pub fn stage_html_context(
        &mut self,
        workspace_rel_path: &str,
        png: Option<(String, Vec<u8>)>,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stages_references() {
            self.stage_engine_html_context(workspace_rel_path, png, prompt, window, cx);
            return;
        }
        let ctrl = self.controller().clone();
        let caps = ctrl.capabilities();
        if !workspace_rel_path.is_empty() {
            self.add_workspace_mention(workspace_rel_path.to_owned(), false);
        }
        if let Some((name, bytes)) = png {
            let _ = self.stage_one_image(name, "image/png", &bytes, &caps);
        }
        if !prompt.is_empty() {
            let mut draft = ctrl.snapshot().draft;
            if !draft.is_empty() && !draft.ends_with([' ', '\n']) {
                draft.push('\n');
            }
            draft.push_str(prompt);
            ctrl.set_draft(draft);
        }
        self.on_state_change(window, cx);
        self.focus_composer(window, cx);
    }

    pub(super) fn pick_images(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (snapshot, _, view) = self.read_state();
        if snapshot.is_teammate_readonly() || view.composer_disabled {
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
}
