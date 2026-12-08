//! A launcher handoff with attachments: its references are staged on the
//! machine, the prompt is rebuilt around them with their mention chips, and
//! the turn goes out once the session is ready.
use super::super::UnifiedChatConversation;
use super::super::ingestion::{file_at, file_bytes};
use crate::agent::contract::dto::{DraftReference, PromptMention};
use crate::agent::contract::session_port::AgentControllerPhase;
use crate::features::chat_session::session::WorkspaceEntry;
use crate::features::chat_session::{
    SeededAttachment, SeededPromptSegment, SeededSubmission, agent_prompt_mention_text, can_submit,
    is_agent_media_reference,
};
use gpui::*;
use std::collections::HashSet;

impl UnifiedChatConversation {
    pub(in crate::features::chat_session) fn stage_and_submit_seeded(
        &mut self,
        submission: SeededSubmission,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.engine.staging_seeded_submission = true;
        let mut entries = Vec::new();
        let mut files = Vec::new();
        for attachment in &submission.attachments {
            match attachment {
                SeededAttachment::WorkspacePath {
                    path,
                    relative_path,
                } => entries.push(WorkspaceEntry {
                    relative_path: relative_path.clone(),
                    local_path: Some(path.to_string_lossy().into_owned()),
                    is_dir: false,
                }),
                SeededAttachment::ExternalFile {
                    path,
                    display_name,
                    mime,
                } => {
                    let mut file = file_at(path, display_name.clone());
                    file.mime = mime.clone();
                    files.push(file);
                }
                SeededAttachment::PastedImage { name, mime, bytes } => {
                    files.push(file_bytes(name.clone(), mime, (**bytes).clone()))
                }
            }
        }
        let workspace = self.session.add_workspace_entries(entries);
        let external = self.session.add_files(files);
        cx.spawn_in(window, async move |this, cx| {
            let _ = workspace.recv().await;
            let _ = external.recv().await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.engine.staging_seeded_submission = false;
                let Some(state) = this.engine_state() else {
                    return;
                };
                let (draft_text, draft_mentions) =
                    reconstruct_seeded_draft(&submission, &state.references);
                this.session.set_draft_document(draft_text, draft_mentions);
                if let Some((state, view)) = this.read_engine_state() {
                    this.sync_engine_composer(&state, &view, window, cx);
                    if can_submit(&state, &view)
                        && view.routing_ready
                        && state.phase == AgentControllerPhase::Ready
                        && !view.unavailable
                    {
                        this.engine.compute_access_prompt = false;
                        this.transcript.update(cx, |t, _| t.follow_latest());
                        let _ = this.session.submit_draft();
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
