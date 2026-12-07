//! Local reference ingestion (drag-and-drop workspace paths, external files,
//! pasted clipboard images, HTML File Mode context staging, and L1
//! [`SeededSubmission`] auto-submit) for [`UnifiedChatConversation`].
use super::super::conversation::UnifiedChatConversation;
use crate::agent::contract::dto::{DraftReference, PromptMention, ReferenceStatus};
use crate::features::chat_session::{SeededAttachment, SeededPromptSegment, SeededSubmission, agent_prompt_mention_text, can_submit, is_agent_media_reference, mime_for};
use crate::features::desktop_agent::{AgentControllerPhase, AgentFile, AgentFileSource, create_agent_file_visual_preview};
use crate::localization::{t, tf};
use crate::ui::form_input::PastedFiles;
use crate::ui::resource_drag::ResourceDrag;
use gpui::*;
use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};

impl UnifiedChatConversation {
    fn local_reference_ids(&self) -> HashSet<String> {
        self.local()
            .map(|l| {
                l.controller
                    .get_snapshot()
                    .references
                    .iter()
                    .map(|r| r.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn announce_local(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        if let Some(local) = self.local_mut() {
            local.announcement = Some(text.into());
        }
        cx.notify();
    }

    fn announce_local_batch<E>(
        &mut self,
        before: HashSet<String>,
        batch: impl Future<Output = Result<usize, E>> + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let Ok(count) = batch.await else {
                return;
            };
            let _ = this.update(cx, |s, cx| {
                let failed = s
                    .local()
                    .map(|l| {
                        l.controller
                            .get_snapshot()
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
                s.announce_local(text, cx);
            });
        })
        .detach();
    }

    pub(in crate::features::chat_session) fn drop_local_resources(
        &mut self,
        drag: &ResourceDrag,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(root) = drag.workspace.as_ref().and_then(|w| w.local_root()) else {
            self.announce_local(t("agent.reference.resourceUnavailable"), cx);
            return false;
        };
        let Some(paths) = drag.local_paths().filter(|paths| !paths.is_empty()) else {
            self.announce_local(t("agent.reference.resourceUnavailable"), cx);
            return false;
        };
        let ws_root_str = self
            .local()
            .map(|l| l.controller.workspace_root().to_owned())
            .unwrap_or_default();
        let ws_root = Path::new(&ws_root_str);
        let admitted =
            same_root(root, ws_root) || paths.iter().all(|path| path_inside_root(ws_root, path));
        if !admitted {
            self.announce_local(t("agent.reference.workspaceMismatch"), cx);
            return false;
        }
        self.add_local_workspace_paths(paths, cx);
        true
    }

    pub(in crate::features::chat_session) fn add_local_external_paths(
        &mut self,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(controller) = self.local().map(|l| l.controller.clone()) else {
            return;
        };
        let mut files = Vec::new();
        for path in paths {
            if path.is_dir() {
                drop(controller.add_path_text_or_draft(&path.to_string_lossy()));
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let size = std::fs::metadata(&path)
                .map(|m| m.len() as f64)
                .unwrap_or(0.);
            files.push(AgentFile {
                mime: mime_for(&name).into(),
                name,
                size,
                source: AgentFileSource::Path(path.to_string_lossy().into_owned()),
            });
        }
        if !files.is_empty() {
            let before = self.local_reference_ids();
            let batch = controller.stage_external_files(files);
            self.announce_local_batch(before, batch, cx);
        }
        cx.notify();
    }

    pub(in crate::features::chat_session) fn paste_local_files(&mut self, pasted: &PastedFiles, cx: &mut Context<Self>) {
        let Some(controller) = self.local().map(|l| l.controller.clone()) else {
            return;
        };
        let files: Vec<AgentFile> = pasted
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
                AgentFile {
                    name: format!("pasted-image-{}.{extension}", index + 1),
                    mime: mime.into(),
                    size: image.bytes.len() as f64,
                    source: AgentFileSource::Bytes(std::rc::Rc::new(image.bytes.clone())),
                }
            })
            .collect();
        if !files.is_empty() {
            let before = self.local_reference_ids();
            let batch = controller.stage_external_files(files);
            self.announce_local_batch(before, batch, cx);
        }
        if !pasted.paths.is_empty() {
            self.add_local_external_paths(pasted.paths.clone(), cx);
        }
        cx.notify();
    }

    pub(in crate::features::chat_session) fn add_local_workspace_paths(
        &mut self,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(controller) = self.local().map(|l| l.controller.clone()) else {
            return;
        };
        let paths: Vec<String> = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let previews = paths
            .iter()
            .filter_map(|path| {
                let name = Path::new(path).file_name()?.to_string_lossy().into_owned();
                let file = AgentFile {
                    mime: mime_for(&name).into(),
                    name,
                    size: 0.,
                    source: AgentFileSource::Path(path.clone()),
                };
                Some((path.clone(), create_agent_file_visual_preview(&file)?))
            })
            .collect();
        let before = self.local_reference_ids();
        let batch = controller.add_workspace_paths(paths, previews);
        self.announce_local_batch(before, batch, cx);
        cx.notify();
    }

    pub(in crate::features::chat_session) fn pick_local_external_files(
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
                let _ = this.update(cx, |s, cx| s.add_local_external_paths(paths, cx));
            }
        })
        .detach();
    }

    pub(in crate::features::chat_session) fn stage_local_html_context(
        &mut self,
        workspace_rel_path: &str,
        png: Option<(String, Vec<u8>)>,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(controller) = self.local().map(|l| l.controller.clone()) else {
            return;
        };
        let ws_task = if !workspace_rel_path.is_empty() {
            let already = controller
                .get_snapshot()
                .references
                .iter()
                .any(|r| r.relative_path.as_deref() == Some(workspace_rel_path));
            (!already).then(|| {
                controller.add_workspace_paths(vec![workspace_rel_path.to_owned()], Vec::new())
            })
        } else {
            None
        };
        let png_task = png.map(|(name, bytes)| {
            controller.stage_external_files(vec![AgentFile {
                name,
                mime: "image/png".into(),
                size: bytes.len() as f64,
                source: AgentFileSource::Bytes(std::rc::Rc::new(bytes)),
            }])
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
                if let Some((state, view)) = this.read_local_state() {
                    this.sync_local_composer(&state, &view, window, cx);
                }
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if !prompt.is_empty() {
                    let (mut draft_text, mentions) = this.composer.read(cx).document(cx);
                    if !draft_text.is_empty() && !draft_text.ends_with([' ', '\n']) {
                        draft_text.push('\n');
                    }
                    draft_text.push_str(&prompt);
                    if let Some(local) = this.local() {
                        local.controller.set_draft_document(&draft_text, &mentions);
                    }
                    if let Some((state, view)) = this.read_local_state() {
                        this.sync_local_composer(&state, &view, window, cx);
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
        let Some(controller) = self.local_mut().map(|l| {
            l.staging_seeded_submission = true;
            l.controller.clone()
        }) else {
            return;
        };

        let mut ws_paths = Vec::new();
        let mut ws_previews = Vec::new();
        let mut ext_files = Vec::new();
        for attachment in &submission.attachments {
            match attachment {
                SeededAttachment::WorkspacePath { path, .. } => {
                    let path_str = path.to_string_lossy().into_owned();
                    if let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) {
                        let file = AgentFile {
                            mime: mime_for(&name).into(),
                            name,
                            size: 0.,
                            source: AgentFileSource::Path(path_str.clone()),
                        };
                        if let Some(preview) = create_agent_file_visual_preview(&file) {
                            ws_previews.push((path_str.clone(), preview));
                        }
                    }
                    if !ws_paths.contains(&path_str) {
                        ws_paths.push(path_str);
                    }
                }
                SeededAttachment::ExternalFile {
                    path,
                    display_name,
                    mime,
                } => {
                    let size = std::fs::metadata(path)
                        .map(|m| m.len() as f64)
                        .unwrap_or(0.);
                    ext_files.push(AgentFile {
                        name: display_name.clone(),
                        mime: mime.clone(),
                        size,
                        source: AgentFileSource::Path(path.to_string_lossy().into_owned()),
                    });
                }
                SeededAttachment::PastedImage { name, mime, bytes } => {
                    ext_files.push(AgentFile {
                        name: name.clone(),
                        mime: mime.clone(),
                        size: bytes.len() as f64,
                        source: AgentFileSource::Bytes(std::rc::Rc::new((**bytes).clone())),
                    });
                }
            }
        }

        let ws_task =
            (!ws_paths.is_empty()).then(|| controller.add_workspace_paths(ws_paths, ws_previews));
        let ext_task = (!ext_files.is_empty()).then(|| controller.stage_external_files(ext_files));

        cx.spawn_in(window, async move |this, cx| {
            if let Some(task) = ws_task {
                let _ = task.await;
            }
            if let Some(task) = ext_task {
                let _ = task.await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(controller) = this.local_mut().map(|l| {
                    l.staging_seeded_submission = false;
                    l.controller.clone()
                }) else {
                    return;
                };
                let state = controller.get_snapshot();
                let (draft_text, draft_mentions) =
                    reconstruct_seeded_draft(&submission, &state.references);
                controller.set_draft_document(&draft_text, &draft_mentions);
                if let Some((state, view)) = this.read_local_state() {
                    this.sync_local_composer(&state, &view, window, cx);
                    if can_submit(&state, &view)
                        && view.routing_ready
                        && state.phase == AgentControllerPhase::Ready
                        && !view.unavailable
                    {
                        if let Some(local) = this.local_mut() {
                            local.compute_access_prompt = false;
                        }
                        this.transcript.update(cx, |t, _| t.follow_latest());
                        drop(controller.submit(&state.draft));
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
        if let Some(local) = self.local() {
            let snap = local.controller.get_snapshot();
            let refs = snap
                .references
                .iter()
                .map(|r| {
                    r.relative_path
                        .clone()
                        .unwrap_or_else(|| r.display_name.clone())
                })
                .collect();
            return (snap.draft, refs);
        }
        let draft = self.port_controller().map(|c| c.snapshot().draft).unwrap_or_default();
        let refs = self
            .draft_references
            .iter()
            .map(|r| {
                r.relative_path
                    .clone()
                    .unwrap_or_else(|| r.display_name.clone())
            })
            .collect();
        (draft, refs)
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
