//! The draft's references as the person adds them: files pasted, picked or
//! dropped from outside, entries dragged from the Files view, and HTML File
//! Mode context. The session client keeps them the way the machine takes
//! them (`session/references.rs`); this module turns gestures into entries
//! and tells the person what happened.
use super::UnifiedChatConversation;
use crate::agent::contract::dto::ReferenceStatus;
use crate::agent::contract::protocol::StageFile;
use crate::agent::contract::session_port::SessionPortError;
use crate::features::chat_session::mime_for;
use crate::features::chat_session::session::{Adding, ReferencesAdded, WorkspaceEntry};
use crate::localization::{t, tf};
use crate::ui::form_input::PastedFiles;
use crate::ui::resource_drag::ResourceDrag;
use gpui::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A file on this computer, attached by its path.
pub(in crate::features::chat_session) fn file_at(path: &Path, name: String) -> StageFile {
    StageFile {
        size: std::fs::metadata(path).map(|m| m.len() as f64).unwrap_or(0.),
        mime: mime_for(&name).into(),
        name,
        path: Some(path.to_string_lossy().into_owned()),
        bytes: None,
    }
}

/// Bytes without a path (a pasted image, a capture).
pub(in crate::features::chat_session) fn file_bytes(
    name: String,
    mime: &str,
    bytes: Vec<u8>,
) -> StageFile {
    StageFile {
        name,
        mime: mime.into(),
        size: bytes.len() as f64,
        path: None,
        bytes: Some(Arc::new(bytes)),
    }
}

impl UnifiedChatConversation {
    /// Adding references is closed: a teammate owns the session, or the
    /// composer is waiting and the references would wait in this client (a
    /// machine that stages them takes them at any time).
    fn refuses_references(&self) -> bool {
        let chat = self.read_chat(None);
        if chat.session.is_teammate_readonly() {
            return true;
        }
        !chat.session.capabilities.attachments.staging && chat.view.composer_disabled
    }

    /// Tells the person about the draft's references: under the composer,
    /// and read out.
    pub(in crate::features::chat_session) fn tell(
        &mut self,
        text: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let text = text.into();
        self.setup.announcement = Some(text.clone());
        self.drop_notice = Some(text);
        cx.notify();
    }

    /// Reports what `adding` did once the machine answers: how many were
    /// added (and how many of those failed to stage), or why some were
    /// refused.
    /// The draft's references now, to tell new ones from old.
    pub(in crate::features::chat_session) fn reference_ids(&self) -> HashSet<String> {
        self.session
            .snapshot()
            .references
            .iter()
            .map(|r| r.id.clone())
            .collect()
    }

    pub(in crate::features::chat_session) fn report_adding(
        &mut self,
        before: HashSet<String>,
        adding: Adding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.drop_notice = None;
        // A machine that keeps references here answers at once.
        if let Ok(outcome) = adding.try_recv() {
            self.reported(outcome, &before, window, cx);
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let Ok(outcome) = adding.recv().await else {
                return;
            };
            let _ = this.update_in(cx, |s, window, cx| s.reported(outcome, &before, window, cx));
        })
        .detach();
        cx.notify();
    }

    fn reported(
        &mut self,
        outcome: Result<ReferencesAdded, SessionPortError>,
        before: &HashSet<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The composer shows the references as they are now.
        self.on_state_change(window, cx);
        let added = match outcome {
            Ok(added) => added,
            Err(err) => return self.tell(err.message, cx),
        };
        if let Some(refused) = added.refused {
            return self.tell(refused, cx);
        }
        // A machine that stages references reports how the batch went.
        if !self.session.capabilities().attachments.staging {
            return cx.notify();
        }
        let failed = self
            .session
            .snapshot()
            .references
            .iter()
            .filter(|r| r.status == ReferenceStatus::Error && !before.contains(&r.id))
            .count();
        let count = added.added;
        let text = if failed > 0 {
            tf(
                "agent.reference.batchPartial",
                &[("count", count.into()), ("failed", failed.into())],
            )
        } else {
            tf("agent.reference.batchResult", &[("count", count.into())])
        };
        self.tell(text, cx);
    }

    /// Pasted images and files.
    pub fn stage_pasted_files(
        &mut self,
        pasted: &PastedFiles,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuses_references() {
            return;
        }
        let files: Vec<StageFile> = pasted
            .images
            .iter()
            .enumerate()
            .map(|(index, image)| {
                let (extension, mime) = match image.format {
                    ImageFormat::Png => ("png", "image/png"),
                    ImageFormat::Jpeg => ("jpg", "image/jpeg"),
                    ImageFormat::Gif => ("gif", "image/gif"),
                    ImageFormat::Webp => ("webp", "image/webp"),
                    ImageFormat::Svg => ("svg", "image/svg+xml"),
                    ImageFormat::Bmp => ("bmp", "image/bmp"),
                    ImageFormat::Tiff => ("tiff", "image/tiff"),
                    _ => ("png", "image/png"),
                };
                file_bytes(
                    format!("pasted-image-{}.{extension}", index + 1),
                    mime,
                    image.bytes.clone(),
                )
            })
            .collect();
        if !files.is_empty() {
            let before = self.reference_ids();
            let adding = self.session.add_files(files);
            self.report_adding(before, adding, window, cx);
        }
        if !pasted.paths.is_empty() {
            self.add_external_paths(pasted.paths.clone(), window, cx);
        }
    }

    /// Files and folders from outside the workspace (dropped from the
    /// system, picked, or pasted as paths).
    pub(in crate::features::chat_session) fn add_external_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuses_references() {
            return;
        }
        let mut files = Vec::new();
        for path in paths {
            if path.is_dir() {
                let before = self.reference_ids();
                let adding = self
                    .session
                    .add_path_text(path.to_string_lossy().into_owned());
                self.report_adding(before, adding, window, cx);
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            files.push(file_at(&path, name));
        }
        if !files.is_empty() {
            let before = self.reference_ids();
            let adding = self.session.add_files(files);
            self.report_adding(before, adding, window, cx);
        }
    }

    pub(super) fn add_computer_file(
        &mut self,
        file: &super::computers::Attachment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuses_references() {
            return;
        }
        let before = self.reference_ids();
        let adding = self.session.add_files(vec![StageFile {
            name: file.name.clone(),
            mime: mime_for(&file.name).into(),
            size: file.bytes.len() as f64,
            bytes: Some(file.bytes.clone()),
            path: None,
        }]);
        self.report_adding(before, adding, window, cx);
        self.focus_composer(window, cx);
    }

    pub(super) fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuses_references() {
            return;
        }
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("agent.reference.addFromComputer").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = prompt.await {
                let _ = this.update_in(cx, |s, window, cx| {
                    s.add_external_paths(paths, window, cx)
                });
            }
        })
        .detach();
    }

    /// Entries dragged from a Files view: admitted when they belong to the
    /// session's workspace (the same Cloud project, or a folder inside this
    /// computer's workspace), refused with a notice otherwise.
    pub(in crate::features::chat_session) fn drop_resources(
        &mut self,
        drag: &ResourceDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.refuses_references() {
            return false;
        }
        if let Some(target_project) = self.session.project_id() {
            match drag.cloud_project_id() {
                Some(project_id) if project_id == target_project => {}
                None if drag.workspace.is_none() => {
                    self.tell(t("agent.reference.resourceUnavailable"), cx);
                    return false;
                }
                _ => {
                    self.tell(t("agent.reference.workspaceMismatch"), cx);
                    return false;
                }
            }
        }
        let local_paths = drag.local_paths();
        if let Some(root) = self.session.workspace_root() {
            let (Some(drag_root), Some(paths)) = (
                drag.workspace.as_ref().and_then(|w| w.local_root()),
                local_paths.as_ref().filter(|paths| !paths.is_empty()),
            ) else {
                self.tell(t("agent.reference.resourceUnavailable"), cx);
                return false;
            };
            let root = Path::new(&root);
            let admitted = same_root(drag_root, root)
                || paths.iter().all(|path| path_inside_root(root, path));
            if !admitted {
                self.tell(t("agent.reference.workspaceMismatch"), cx);
                return false;
            }
        }
        let relative = drag.relative_paths();
        if relative.is_empty() {
            self.tell(t("agent.reference.resourceUnavailable"), cx);
            return false;
        }
        let single_dir = relative.len() == 1 && !drag.single_file;
        let entries = drag
            .paths
            .iter()
            .enumerate()
            .filter_map(|(index, path)| {
                let normalized = path.to_string_lossy().replace('\\', "/");
                let relative_path = normalized.trim_start_matches('/').to_owned();
                (!relative_path.is_empty()).then(|| WorkspaceEntry {
                    relative_path,
                    local_path: local_paths
                        .as_ref()
                        .and_then(|paths| paths.get(index))
                        .map(|p| p.to_string_lossy().into_owned()),
                    is_dir: single_dir,
                })
            })
            .collect();
        let before = self.reference_ids();
        let adding = self.session.add_workspace_entries(entries);
        self.report_adding(before, adding, window, cx);
        true
    }

    /// Stages HTML File Mode context: the page itself, an optional capture,
    /// and the request appended to the draft.
    pub fn stage_html_context(
        &mut self,
        workspace_rel_path: &str,
        png: Option<(String, Vec<u8>)>,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = (!workspace_rel_path.is_empty()).then(|| {
            self.session.add_workspace_entries(vec![WorkspaceEntry {
                relative_path: workspace_rel_path.to_owned(),
                local_path: None,
                is_dir: false,
            }])
        });
        let capture = png.map(|(name, bytes)| {
            self.session
                .add_files(vec![file_bytes(name, "image/png", bytes)])
        });
        let prompt = prompt.to_owned();
        self.focus_composer(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if let Some(page) = page {
                let _ = page.recv().await;
            }
            if let Some(capture) = capture {
                let _ = capture.recv().await;
            }
            // The composer shows the references first, so their chips stay
            // in the document the request is appended to; the draft change
            // their chips make lands before the request is added.
            let _ = this.update_in(cx, |this, window, cx| this.on_state_change(window, cx));
            let _ = this.update_in(cx, |this, window, cx| {
                if !prompt.is_empty() {
                    let (mut draft, mentions) = this.composer.read(cx).document(cx);
                    if !draft.is_empty() && !draft.ends_with([' ', '\n']) {
                        draft.push('\n');
                    }
                    draft.push_str(&prompt);
                    this.session.set_draft_document(draft, mentions);
                    this.on_state_change(window, cx);
                }
                this.focus_composer(window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// Tests: the draft and its references, by workspace path or name.
    #[cfg(test)]
    pub fn debug_staged_summary(&self) -> (String, Vec<String>) {
        let snapshot = self.session.snapshot();
        let references = snapshot
            .references
            .iter()
            .map(|r| {
                r.relative_path
                    .clone()
                    .unwrap_or_else(|| r.display_name.clone())
            })
            .collect();
        (snapshot.draft, references)
    }
}

pub(in crate::features::chat_session) fn same_root(a: &Path, b: &Path) -> bool {
    a == b
        || crate::platform::paths::canonical_user_path(a)
            .ok()
            .zip(crate::platform::paths::canonical_user_path(b).ok())
            .is_some_and(|(a, b)| a == b)
}

pub(in crate::features::chat_session) fn path_inside_root(root: &Path, path: &Path) -> bool {
    if path.starts_with(root) {
        return true;
    }
    crate::platform::paths::canonical_user_path(root)
        .ok()
        .zip(crate::platform::paths::canonical_user_path(path).ok())
        .is_some_and(|(root, path)| path.starts_with(root))
}
