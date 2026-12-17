//! The draft's references: files, images and workspace entries the person
//! attaches before sending.
//!
//! The chat adds and removes them here the same way for every machine. A
//! machine that stages references itself (`AttachmentCapabilities::staging`)
//! gets each change as a [`SessionCommand`] and reports the references back
//! in its session state; for every other machine they are kept here and go
//! out inline with the turn (images as attachments, workspace entries as
//! mentions).
use super::client::UnifiedSessionController;
use crate::agent::contract::dto::{DraftReference, EntryType, ReferenceKind, ReferenceStatus};
use crate::agent::contract::protocol::StageFile;
use crate::agent::contract::session_port::{
    AttachmentKind, InlineAttachment, InputPart, MachineCapabilities, SessionCommand,
    SessionCommandOutcome, SessionPortError,
};
use base64::Engine as _;
use std::collections::{HashMap, HashSet};

/// The message for a file that is not one of the images a turn can carry.
const IMAGE_FORMATS: &str = "Supported image formats: PNG, JPEG, GIF, and WebP.";

/// A file or folder of the session's workspace, as the person picked it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceEntry {
    /// Its path inside the workspace (`docs/plan.md`).
    pub relative_path: String,
    /// Its path on this computer, when the workspace is here.
    pub local_path: Option<String>,
    pub is_dir: bool,
}

/// What adding references did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReferencesAdded {
    pub added: usize,
    /// Why some were refused, for the person.
    pub refused: Option<String>,
}

/// The outcome of adding references, once the machine has them.
pub type Adding = async_channel::Receiver<Result<ReferencesAdded, SessionPortError>>;

/// References kept here, for machines that take them inline with the turn.
#[derive(Default)]
pub(super) struct InlineReferences {
    pub list: Vec<DraftReference>,
    pub attachments: HashMap<String, InlineAttachment>,
    pub previews: HashMap<String, String>,
    next_id: u64,
}

impl InlineReferences {
    fn next_id(&mut self, kind: &str) -> String {
        self.next_id += 1;
        format!("unified-{kind}-{}", self.next_id)
    }

    fn remove(&mut self, id: &str) {
        self.list.retain(|r| r.id != id);
        self.attachments.remove(id);
        self.previews.remove(id);
    }

    /// Reserve the next id even while a refused submission may come back.
    fn take_draft(&mut self) -> Self {
        std::mem::replace(
            self,
            Self {
                next_id: self.next_id,
                ..Self::default()
            },
        )
    }

    /// Never combine a refused turn and a newer attachment-only draft.
    pub(super) fn restore_if_empty(&mut self, mut previous: Self) -> bool {
        if !self.list.is_empty() || self.next_id != previous.next_id {
            return false;
        }
        std::mem::swap(self, &mut previous);
        true
    }

    /// The draft emptied: mentions went with its text, images stay.
    pub(super) fn keep_images_only(&mut self) {
        let attachments = &self.attachments;
        self.list.retain(|r| attachments.contains_key(&r.id));
    }
}

fn ready<T>(value: T) -> async_channel::Receiver<T> {
    let (send, receive) = async_channel::bounded(1);
    let _ = send.try_send(value);
    receive
}

fn added(
    outcome: Result<SessionCommandOutcome, SessionPortError>,
) -> Result<ReferencesAdded, SessionPortError> {
    outcome.map(|outcome| ReferencesAdded {
        added: match outcome {
            SessionCommandOutcome::Added(count) => count,
            SessionCommandOutcome::Accepted(true) => 1,
            SessionCommandOutcome::Accepted(false) | SessionCommandOutcome::Done => 0,
        },
        refused: None,
    })
}

/// `file` as an inline image of a turn, with its preview.
fn inline_image(
    file: &StageFile,
    caps: &MachineCapabilities,
    staged: usize,
) -> Result<(InlineAttachment, String), String> {
    let mime = file.mime.trim().to_ascii_lowercase();
    if !crate::agent::contract::session_port::ALLOWED_IMAGE_MIMES.contains(&mime.as_str()) {
        return Err(IMAGE_FORMATS.into());
    }
    if staged >= caps.attachments.max_images {
        return Err(format!(
            "At most {} images can be attached per message.",
            caps.attachments.max_images
        ));
    }
    let bytes = match (&file.bytes, file.native_path()) {
        (Some(bytes), _) => (**bytes).clone(),
        (None, Some(path)) => std::fs::read(path).map_err(|e| e.to_string())?,
        (None, None) => return Err(IMAGE_FORMATS.into()),
    };
    let data_base64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let attachment = InlineAttachment {
        kind: AttachmentKind::Image,
        name: file.name.clone(),
        mime_type: mime.clone(),
        data_base64: data_base64.clone(),
    };
    attachment
        .validate_image(caps.attachments.max_image_bytes)
        .map_err(|err| err.message)?;
    Ok((attachment, format!("data:{mime};base64,{data_base64}")))
}

impl UnifiedSessionController {
    fn stages_references(&self) -> bool {
        self.capabilities().attachments.staging
    }

    /// Adds files from outside the workspace (picked, dropped or pasted).
    pub fn add_files(&self, files: Vec<StageFile>) -> Adding {
        if files.is_empty() {
            return ready(Ok(ReferencesAdded::default()));
        }
        if self.stages_references() {
            return self.command_then(SessionCommand::StageFiles { files }, added);
        }
        let caps = self.capabilities();
        if !caps.attachments.images {
            return ready(Ok(ReferencesAdded::default()));
        }
        let mut outcome = ReferencesAdded::default();
        {
            let mut inline = self.core.references.lock().unwrap();
            for file in &files {
                match inline_image(file, &caps, inline.attachments.len()) {
                    Ok((attachment, preview)) => {
                        let id = inline.next_id("img");
                        inline.list.push(DraftReference {
                            id: id.clone(),
                            kind: ReferenceKind::StagedAttachment,
                            display_name: file.name.clone(),
                            mime: Some(attachment.mime_type.clone()),
                            size: Some(file.size),
                            status: ReferenceStatus::Ready,
                            ..Default::default()
                        });
                        inline.attachments.insert(id.clone(), attachment);
                        inline.previews.insert(id, preview);
                        outcome.added += 1;
                    }
                    Err(reason) => {
                        outcome.refused.get_or_insert(reason);
                    }
                }
            }
        }
        self.core.wake.notify();
        ready(Ok(outcome))
    }

    /// Adds entries of the session's workspace; one already in the draft is
    /// skipped.
    pub fn add_workspace_entries(&self, entries: Vec<WorkspaceEntry>) -> Adding {
        let present: HashSet<String> = self
            .snapshot()
            .references
            .iter()
            .filter_map(|r| r.relative_path.clone())
            .collect();
        let mut seen = HashSet::new();
        let entries: Vec<WorkspaceEntry> = entries
            .into_iter()
            .filter(|e| !present.contains(&e.relative_path) && seen.insert(e.relative_path.clone()))
            .collect();
        if entries.is_empty() {
            return ready(Ok(ReferencesAdded::default()));
        }
        if self.stages_references() {
            let paths = entries
                .into_iter()
                .map(|e| e.local_path.unwrap_or(e.relative_path))
                .collect();
            return self.command_then(SessionCommand::AddWorkspacePaths { paths }, added);
        }
        let count = entries.len();
        {
            let mut inline = self.core.references.lock().unwrap();
            for entry in entries {
                let id = inline.next_id("ref");
                let display_name = entry
                    .relative_path
                    .rsplit('/')
                    .find(|name| !name.is_empty())
                    .unwrap_or(&entry.relative_path)
                    .to_owned();
                inline.list.push(DraftReference {
                    id,
                    kind: ReferenceKind::WorkspaceEntry,
                    entry_type: Some(if entry.is_dir {
                        EntryType::Directory
                    } else {
                        EntryType::File
                    }),
                    relative_path: Some(entry.relative_path),
                    display_name,
                    status: ReferenceStatus::Ready,
                    ..Default::default()
                });
            }
        }
        self.core.wake.notify();
        ready(Ok(ReferencesAdded {
            added: count,
            refused: None,
        }))
    }

    /// Adds a path the machine cannot attach as a file (a folder from
    /// outside the workspace) to the draft as text, where the machine does
    /// that.
    pub fn add_path_text(&self, text: String) -> Adding {
        if self.stages_references() {
            return self.command_then(SessionCommand::AddPathText { text }, added);
        }
        ready(Ok(ReferencesAdded {
            added: 0,
            refused: Some(IMAGE_FORMATS.into()),
        }))
    }

    pub fn remove_reference(&self, id: &str) {
        if self.stages_references() {
            drop(self.command(SessionCommand::RemoveReference { id: id.to_owned() }));
            return;
        }
        self.core.references.lock().unwrap().remove(id);
        self.core.wake.notify();
    }

    /// Tries a reference the machine failed to stage again.
    pub fn retry_reference(&self, id: &str) {
        if self.stages_references() {
            drop(self.command(SessionCommand::RetryReference { id: id.to_owned() }));
        }
    }

    /// The preview image of reference `id`.
    pub fn reference_preview(&self, id: &str) -> Option<String> {
        self.snapshot()
            .reference_previews
            .into_iter()
            .find(|(key, _)| key == id)
            .map(|(_, url)| url)
    }

    /// Copy inline images in composer order for a fresh private chat. Staged
    /// references are session-bound and must never be silently dropped.
    pub fn private_chat_images(&self) -> Option<Vec<InlineAttachment>> {
        let refs = self.core.references.lock().unwrap();
        refs.list
            .iter()
            .map(|r| refs.attachments.get(&r.id).cloned())
            .collect()
    }

    /// Inline images staged for the next turn.
    pub fn inline_image_count(&self) -> usize {
        self.core.references.lock().unwrap().attachments.len()
    }

    /// The draft's references as parts of the turn being sent; inline ones
    /// leave the draft with it.
    pub(super) fn take_reference_parts(&self) -> (Vec<InputPart>, Option<InlineReferences>) {
        if self.stages_references() {
            let parts = self
                .snapshot()
                .references
                .into_iter()
                .map(|r| InputPart::StagedReference { id: r.id })
                .collect();
            return (parts, None);
        }
        let inline = self.core.references.lock().unwrap().take_draft();
        let mut parts = Vec::new();
        for reference in &inline.list {
            if let Some(attachment) = inline.attachments.get(&reference.id) {
                parts.push(InputPart::Attachment(attachment.clone()));
            } else if let Some(relative_path) = &reference.relative_path {
                parts.push(InputPart::WorkspaceMention {
                    relative_path: relative_path.clone(),
                    display_name: Some(reference.display_name.clone()),
                });
            }
        }
        (parts, Some(inline))
    }
}
