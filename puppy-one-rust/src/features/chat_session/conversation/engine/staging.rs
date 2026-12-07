//! Draft references the machine stages itself
//! (`AttachmentCapabilities::staging`): dropped workspace paths, external
//! files, pasted images, HTML File Mode context, and launcher
//! [`SeededSubmission`]s staged and sent once the session settles.
use super::super::UnifiedChatConversation;
use crate::agent::contract::dto::{DraftReference, PromptMention, ReferenceStatus};
use crate::agent::contract::protocol::StageFile;
use crate::agent::contract::session_port::{
    AgentControllerPhase, SessionCommand, SessionCommandOutcome, SessionPortError,
};
use crate::features::chat_session::{
    SeededAttachment, SeededPromptSegment, SeededSubmission, agent_prompt_mention_text,
    can_submit, is_agent_media_reference, mime_for,
};
use crate::localization::{t, tf};
use crate::ui::form_input::PastedFiles;
use crate::ui::resource_drag::ResourceDrag;
use futures_util::future::LocalBoxFuture;
use gpui::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

type Staging = LocalBoxFuture<'static, Result<SessionCommandOutcome, SessionPortError>>;

/// A file on this computer, to stage by its path.
fn file_at(path: &Path, name: String, mime: String) -> StageFile {
    StageFile {
        size: std::fs::metadata(path).map(|m| m.len() as f64).unwrap_or(0.),
        name,
        mime,
        path: Some(path.to_string_lossy().into_owned()),
        bytes: None,
    }
}

/// Bytes without a path (a pasted image, a capture).
fn file_bytes(name: String, mime: &str, bytes: Vec<u8>) -> StageFile {
    StageFile {
        name,
        mime: mime.into(),
        size: bytes.len() as f64,
        path: None,
        bytes: Some(Arc::new(bytes)),
    }
}

impl UnifiedChatConversation {
    fn staged_reference_ids(&self) -> HashSet<String> {
        self.engine_state()
            .map(|state| state.references.iter().map(|r| r.id.clone()).collect())
            .unwrap_or_default()
    }

    /// Runs a staging `command` on the engine session.
    fn stage(&self, command: SessionCommand) -> Option<Staging> {
        Some(self.engine_link()?.command(command))
    }

    fn announce(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.engine.announcement = Some(text.into());
        cx.notify();
    }

    /// Announces how many references `batch` added, and how many of the new
    /// ones failed.
    fn announce_batch(&mut self, before: HashSet<String>, batch: Staging, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let Ok(SessionCommandOutcome::Added(count)) = batch.await else {
                return;
            };
            let _ = this.update(cx, |s, cx| {
                let failed = s
                    .engine_state()
                    .map(|state| {
                        state
                            .references
                            .iter()
                            .filter(|r| {
                                r.status == ReferenceStatus::Error && !before.contains(&r.id)
                            })
                            .count()
                    })
                    .unwrap_or(0);
                let text = if failed > 0 {
                    tf(
                        "agent.reference.batchPartial",
                        &[("count", count.into()), ("failed", failed.into())],
                    )
                } else {
                    tf("agent.reference.batchResult", &[("count", count.into())])
                };
                s.announce(text, cx);
            });
        })
        .detach();
    }

    pub(in crate::features::chat_session) fn drop_staged_resources(
        &mut self,
        drag: &ResourceDrag,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(root) = drag.workspace.as_ref().and_then(|w| w.local_root()) else {
            self.announce(t("agent.reference.resourceUnavailable"), cx);
            return false;
        };
        let Some(paths) = drag.local_paths().filter(|paths| !paths.is_empty()) else {
            self.announce(t("agent.reference.resourceUnavailable"), cx);
            return false;
        };
        let ws_root_str = self
            .engine_link()
            .map(|link| link.workspace_root())
            .unwrap_or_default();
        let ws_root = Path::new(&ws_root_str);
        let admitted =
            same_root(root, ws_root) || paths.iter().all(|path| path_inside_root(ws_root, path));
        if !admitted {
            self.announce(t("agent.reference.workspaceMismatch"), cx);
            return false;
        }
        self.add_staged_workspace_paths(paths, cx);
        true
    }

    pub(in crate::features::chat_session) fn add_staged_external_paths(
        &mut self,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.engine_link() else {
            return;
        };
        let mut files = Vec::new();
        for path in paths {
            if path.is_dir() {
                link.send(SessionCommand::AddPathText {
                    text: path.to_string_lossy().into_owned(),
                });
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mime = mime_for(&name).to_owned();
            files.push(file_at(&path, name, mime));
        }
        if !files.is_empty() {
            let before = self.staged_reference_ids();
            if let Some(batch) = self.stage(SessionCommand::StageFiles { files }) {
                self.announce_batch(before, batch, cx);
            }
        }
        cx.notify();
    }

    pub(in crate::features::chat_session) fn paste_staged_files(
        &mut self,
        pasted: &PastedFiles,
        cx: &mut Context<Self>,
    ) {
        let files: Vec<StageFile> = pasted
            .images
            .iter()
            .enumerate()
            .map(|(index, image)| {
                let (extension, mime) = match image.format {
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
            let before = self.staged_reference_ids();
            if let Some(batch) = self.stage(SessionCommand::StageFiles { files }) {
                self.announce_batch(before, batch, cx);
            }
        }
        if !pasted.paths.is_empty() {
            self.add_staged_external_paths(pasted.paths.clone(), cx);
        }
        cx.notify();
    }

    pub(in crate::features::chat_session) fn add_staged_workspace_paths(
        &mut self,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let paths: Vec<String> = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let before = self.staged_reference_ids();
        if let Some(batch) = self.stage(SessionCommand::AddWorkspacePaths { paths }) {
            self.announce_batch(before, batch, cx);
        }
        cx.notify();
    }

    pub(in crate::features::chat_session) fn pick_staged_files(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t("agent.reference.addFromComputer").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = prompt.await {
                let _ = this.update(cx, |s, cx| s.add_staged_external_paths(paths, cx));
            }
        })
        .detach();
    }

    pub(in crate::features::chat_session) fn stage_engine_html_context(
        &mut self,
        workspace_rel_path: &str,
        png: Option<(String, Vec<u8>)>,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.engine_link() else {
            return;
        };
        let ws_task = if !workspace_rel_path.is_empty() {
            let already = link.state().is_some_and(|state| {
                state
                    .references
                    .iter()
                    .any(|r| r.relative_path.as_deref() == Some(workspace_rel_path))
            });
            (!already).then(|| {
                link.command(SessionCommand::AddWorkspacePaths {
                    paths: vec![workspace_rel_path.to_owned()],
                })
            })
        } else {
            None
        };
        let png_task = png.map(|(name, bytes)| {
            link.command(SessionCommand::StageFiles {
                files: vec![file_bytes(name, "image/png", bytes)],
            })
        });
        let prompt = prompt.to_owned();
        self.composer.update(cx, |c, cx| c.focus(window, cx));
        cx.spawn_in(window, async move |this, cx| {
            if let Some(task) = ws_task {
                let _ = task.await;
            }
            if let Some(task) = png_task {
                let _ = task.await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some((state, view)) = this.read_engine_state() {
                    this.sync_engine_composer(&state, &view, window, cx);
                }
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if !prompt.is_empty() {
                    let (mut draft_text, mentions) = this.composer.read(cx).document(cx);
                    if !draft_text.is_empty() && !draft_text.ends_with([' ', '\n']) {
                        draft_text.push('\n');
                    }
                    draft_text.push_str(&prompt);
                    link.set_draft(&draft_text, &mentions);
                    if let Some((state, view)) = this.read_engine_state() {
                        this.sync_engine_composer(&state, &view, window, cx);
                    }
                }
                this.composer.update(cx, |c, cx| c.focus(window, cx));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::features::chat_session) fn stage_and_submit_seeded(
        &mut self,
        submission: SeededSubmission,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.engine_link() else {
            return;
        };
        self.engine.staging_seeded_submission = true;

        let mut ws_paths = Vec::new();
        let mut ext_files = Vec::new();
        for attachment in &submission.attachments {
            match attachment {
                SeededAttachment::WorkspacePath { path, .. } => {
                    let path_str = path.to_string_lossy().into_owned();
                    if !ws_paths.contains(&path_str) {
                        ws_paths.push(path_str);
                    }
                }
                SeededAttachment::ExternalFile {
                    path,
                    display_name,
                    mime,
                } => ext_files.push(file_at(path, display_name.clone(), mime.clone())),
                SeededAttachment::PastedImage { name, mime, bytes } => {
                    ext_files.push(file_bytes(name.clone(), mime, (**bytes).clone()))
                }
            }
        }

        let ws_task = (!ws_paths.is_empty())
            .then(|| link.command(SessionCommand::AddWorkspacePaths { paths: ws_paths }));
        let ext_task = (!ext_files.is_empty())
            .then(|| link.command(SessionCommand::StageFiles { files: ext_files }));

        cx.spawn_in(window, async move |this, cx| {
            if let Some(task) = ws_task {
                let _ = task.await;
            }
            if let Some(task) = ext_task {
                let _ = task.await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.engine.staging_seeded_submission = false;
                let Some(state) = link.state() else {
                    return;
                };
                let (draft_text, draft_mentions) =
                    reconstruct_seeded_draft(&submission, &state.references);
                link.set_draft(&draft_text, &draft_mentions);
                if let Some((state, view)) = this.read_engine_state() {
                    this.sync_engine_composer(&state, &view, window, cx);
                    if can_submit(&state, &view)
                        && view.routing_ready
                        && state.phase == AgentControllerPhase::Ready
                        && !view.unavailable
                    {
                        this.engine.compute_access_prompt = false;
                        this.transcript.update(cx, |t, _| t.follow_latest());
                        link.submit(&state.draft);
                    } else {
                        this.composer.update(cx, |c, cx| c.focus(window, cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    #[cfg(test)]
    pub fn debug_staged_summary(&self) -> (String, Vec<String>) {
        let name = |r: &DraftReference| {
            r.relative_path
                .clone()
                .unwrap_or_else(|| r.display_name.clone())
        };
        if let Some(state) = self.engine_state() {
            return (state.draft, state.references.iter().map(name).collect());
        }
        let draft = self
            .port_controller()
            .map(|c| c.snapshot().draft)
            .unwrap_or_default();
        (draft, self.draft_references.iter().map(name).collect())
    }
}

fn reconstruct_seeded_draft(
    submission: &SeededSubmission,
    references: &[DraftReference],
) -> (String, Vec<PromptMention>) {
    let mut matched_by_index: Vec<Option<&DraftReference>> =
        vec![None; submission.attachments.len()];
    let mut used_ids: HashSet<&str> = HashSet::new();

    for (idx, attachment) in submission.attachments.iter().enumerate() {
        let found = match attachment {
            SeededAttachment::WorkspacePath {
                path,
                relative_path,
            } => {
                let path_str = path.to_string_lossy();
                let file_name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                references.iter().find(|r| {
                    !used_ids.contains(r.id.as_str())
                        && (r.relative_path.as_deref() == Some(relative_path.as_str())
                            || r.relative_path.as_deref() == Some(path_str.as_ref())
                            || (!file_name.is_empty() && r.display_name == file_name))
                })
            }
            SeededAttachment::ExternalFile { display_name, .. } => references
                .iter()
                .find(|r| !used_ids.contains(r.id.as_str()) && r.display_name == *display_name),
            SeededAttachment::PastedImage { name, .. } => references
                .iter()
                .find(|r| !used_ids.contains(r.id.as_str()) && r.display_name == *name),
        };
        if let Some(reference) = found {
            used_ids.insert(reference.id.as_str());
            matched_by_index[idx] = Some(reference);
        }
    }

    let mut text = String::new();
    let mut mentions = Vec::new();
    let mut emitted_mention_ids: HashSet<&str> = HashSet::new();

    if submission.segments.is_empty() {
        text.push_str(crate::text::trim(&submission.text));
    } else {
        for segment in &submission.segments {
            match segment {
                SeededPromptSegment::Text(piece) => text.push_str(piece),
                SeededPromptSegment::Mention(idx) => {
                    if let Some(Some(reference)) = matched_by_index.get(*idx) {
                        if !is_agent_media_reference(reference) {
                            let label = agent_prompt_mention_text(reference);
                            let start = crate::text::len16(&text);
                            text.push_str(&label);
                            let end = crate::text::len16(&text);
                            mentions.push(PromptMention {
                                reference_id: reference.id.clone(),
                                start,
                                end,
                            });
                            emitted_mention_ids.insert(reference.id.as_str());
                        }
                    } else if let Some(att) = submission.attachments.get(*idx) {
                        let fallback = match att {
                            SeededAttachment::WorkspacePath { relative_path, .. } => {
                                format!("@{relative_path}")
                            }
                            SeededAttachment::ExternalFile { display_name, .. } => {
                                format!("@{display_name}")
                            }
                            SeededAttachment::PastedImage { .. } => String::new(),
                        };
                        text.push_str(&fallback);
                    }
                }
            }
        }
    }

    for reference in references {
        if !is_agent_media_reference(reference)
            && !emitted_mention_ids.contains(reference.id.as_str())
        {
            if !text.is_empty() && !text.ends_with([' ', '\n']) {
                text.push(' ');
            }
            let label = agent_prompt_mention_text(reference);
            let start = crate::text::len16(&text);
            text.push_str(&label);
            let end = crate::text::len16(&text);
            mentions.push(PromptMention {
                reference_id: reference.id.clone(),
                start,
                end,
            });
            emitted_mention_ids.insert(reference.id.as_str());
        }
    }

    (text, mentions)
}

fn same_root(a: &Path, b: &Path) -> bool {
    a == b
        || crate::platform::paths::canonical_user_path(a)
            .ok()
            .zip(crate::platform::paths::canonical_user_path(b).ok())
            .is_some_and(|(a, b)| a == b)
}

fn path_inside_root(root: &Path, path: &Path) -> bool {
    if path.starts_with(root) {
        return true;
    }
    crate::platform::paths::canonical_user_path(root)
        .ok()
        .zip(crate::platform::paths::canonical_user_path(path).ok())
        .is_some_and(|(root, path)| path.starts_with(root))
}
