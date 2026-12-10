//! Single-Working-Copy state machine (`DP-40`, `DP-41`, `DP-42`, `DP-43`, `DP-44`).
//!
//! Owns ONLY one Working Copy: its [`DocumentEditingSession`], snapshot
//! handshake, deadline-driven autosave/timeout timers (zero `100ms` periodic
//! polling), bounded storage I/O dispatch, 3-way external reconciliation, and
//! crash-safe unflushable draft journaling. Workspace folder opening, Cloud
//! opening progress and directory tree listings stay outside `WorkingCopy`.

use super::{
    ASSET_RETRIES, ClientMessage, HostMessage, Intent, OBSERVATION_QUIET_RETRY,
    OBSERVATION_RETRIES, Phase, PresentationKey, Resource, SAVED_STATUS_DURATION, SaveStatus,
    WATCH_RETRIES, WorkspaceAssets, auto_save,
    drafts::{self, DraftCoordinator, RecoveryPlan},
    io::{self, IoLane},
    read_budget, reconcile,
};
use crate::{
    file_bench::{
        document_session::{
            document_editing_session::DocumentEditingSession,
            models::DocumentModels,
            types::{
                Completion, ConflictState, SessionError, Snapshot, StorageObservation,
                WriteOutcome as SessionWriteOutcome,
            },
        },
        engines::text::buffer::Buffer,
    },
    platform::{
        draft_journal::{DraftEntry, DraftJournal},
        tasks::Owner,
    },
    wake::Wake,
    workspace::{self, Document, MAX_TEXT_BYTES, Workspace},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant},
};

/// Exact snapshot handshake timeout (`DP-42`); registered once as a real
/// deadline on [`Wake::after`] rather than polled every `100ms`.
pub const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(5);

const MARKDOWN_ASSET_MAX_BYTES: u64 = 32 * 1024 * 1024;

pub(super) enum CopyCompleted {
    File {
        result: workspace::Result<(Document, Option<DraftEntry>)>,
        sniffed: Option<&'static crate::formats::FileFormat>,
    },
    Resource {
        relative: PathBuf,
        result: workspace::Result<workspace::PreviewResource>,
        sniffed: Option<&'static crate::formats::FileFormat>,
    },
    ReadOnlyLarge {
        relative: PathBuf,
        text: String,
        size_bytes: u64,
        edit_limit_bytes: u64,
        sniffed: Option<&'static crate::formats::FileFormat>,
    },
    Oversized {
        relative: PathBuf,
        size_bytes: u64,
        limit_bytes: u64,
        can_reveal_in_finder: bool,
        sniffed: Option<&'static crate::formats::FileFormat>,
    },
    Save {
        id: String,
        sequence: u64,
        result: workspace::Result<workspace::WriteOutcome>,
    },
    Observed {
        id: String,
        generation: u64,
        result: workspace::Result<Document>,
    },
    ObservationDeferred {
        id: String,
        generation: u64,
    },
    Rebound {
        id: String,
        generation: u64,
        result: workspace::Result<Document>,
    },
    ResourceRebound {
        id: String,
        generation: u64,
        relative: PathBuf,
        result: workspace::Result<workspace::PreviewResource>,
    },
    ResourceObserved {
        id: String,
        generation: u64,
        result: workspace::Result<workspace::PreviewResource>,
    },
    ConflictCopy {
        id: String,
        result: workspace::Result<PathBuf>,
    },
    DraftPersisted,
}

/// Bounded read-only text document opened above editable budget (`RG-03`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadOnlyLargeText {
    pub id: String,
    pub relative: PathBuf,
    pub text: String,
    pub size_bytes: u64,
    pub edit_limit_bytes: u64,
}

/// Oversized file admitted as an in-pane explanation card without reading the body (`RG-02`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OversizedFile {
    pub id: String,
    pub relative: PathBuf,
    pub size_bytes: u64,
    pub limit_bytes: u64,
    pub can_reveal_in_finder: bool,
}

pub struct WorkingCopy {
    /// Window/task admission scope (`EditorTaskOwner.scope`).
    pub task_scope: String,
    /// Unique Working Copy instance prefix so independent copies never collide on `Owner`.
    owner_id: String,
    /// Replaced provider leases must not queue behind an old provider's blocked read.
    provider_epoch: u64,
    /// Terminal close fence shared with saves waiting in the bounded pool.
    abandoned: Arc<AtomicBool>,
    pub workspace: Option<Arc<Workspace>>,
    pub document: Option<Document>,
    /// Open non-text preview resource (mutually exclusive with `document`).
    pub resource: Option<Resource>,
    /// Open bounded read-only large text (`RG-03`).
    pub read_only_large: Option<ReadOnlyLargeText>,
    /// Open oversized explanation state (`RG-02`).
    pub oversized: Option<OversizedFile>,
    /// Sniffed format when extension/MIME resolved to `unknown` (`RG-01`).
    pub sniffed_format: Option<&'static crate::formats::FileFormat>,
    pub dirty: bool,
    pub revision: u64,
    pub phase: Phase,
    pub error: Option<String>,
    /// What kind of failure the last read of a file to open was, until a
    /// read succeeds.
    pub read_error: Option<workspace::ErrorKind>,
    /// Last autosave failure detail; typed category is in `save_error_kind` (`DP-43`).
    pub save_error: Option<String>,
    pub save_error_kind: Option<workspace::ErrorKind>,
    /// Non-blocking neutral notice counter for `DP-04` local disk overwrites.
    pub local_overwrite_notice: Option<u64>,
    /// Non-blocking notice counter when an unflushable draft was restored from
    /// [`DraftJournal`] on open (`DP-11`).
    pub recovered_draft_notice: Option<u64>,
    /// Set when `Save As Copy` (`DP-05` Exit 4) creates `<stem> (conflict copy).<ext>`.
    pub conflict_copy_created: Option<PathBuf>,
    pub status: String,
    pub allow_quit: bool,
    pub outgoing: Vec<HostMessage>,
    pub file_window: bool,
    /// The open document instance's retained view models (undo history
    /// that survives a destroyed view), keyed by its editing-instance id.
    pub(super) models: Option<(String, DocumentModels)>,
    /// Models handed over for the next document instance this copy opens
    /// (a hidden document coming back after its live copy was released).
    inherited_models: Option<DocumentModels>,

    pub(super) deferred_document: Option<Document>,
    /// How many writes of this copy's text completed: a workspace index of
    /// document contents (backlinks) reads the saved text when it changes.
    pub saves: u64,
    pub(super) saved_at: Option<Instant>,
    pub(super) saving_since: Option<Instant>,
    pub(super) save_announced: bool,
    pub(super) auto_save: auto_save::Scheduler,
    pub(super) drafts: DraftCoordinator,
    pub(super) serial: u64,
    pub(super) notice_serial: u64,
    pub(super) session: Option<DocumentEditingSession>,
    pub(super) autosave_request: Option<(u64, u64, Instant)>,
    pub(super) observing: Option<(String, u64)>,
    pub(super) resource_observing: Option<(String, u64)>,
    pub(super) read_generation: u64,
    pub(super) watch: Option<workspace::Subscription>,
    pub(super) observation_pending: bool,
    pub(super) observation_retry: Option<Instant>,
    pub(super) observation_failures: usize,
    /// The file being read in, and a read the provider refused because its
    /// lease ended: the runtime opens it again once the project reconnects.
    pub(super) reading: Option<PathBuf>,
    pub lease_refused: Option<PathBuf>,
    /// When a change subscription that ended subscribes again.
    pub(super) watch_retry: Option<Instant>,
    pub(super) watch_failures: usize,
    pub(super) copy_tx: Sender<CopyCompleted>,
    pub(super) copy_rx: Receiver<CopyCompleted>,
    /// A file chosen while another transition was under way; it opens once
    /// the copy is free, so the newest choice is the one that stays.
    pub(super) next_open: Option<Intent>,
    /// The referenced path (and fragment) a background probe found to exist
    /// among a link's candidates, tagged with the request it answers.
    pub(super) found_reference: FoundReference,
    reference_serial: u64,
}

/// What [`first_existing_file`] found for the newest link a document asked
/// to open: `(serial, path, fragment)`.
pub(crate) type FoundReference = Arc<std::sync::Mutex<Option<(u64, Option<PathBuf>, Option<String>)>>>;

/// `resolveWorkspaceCandidatesOnOpen`: the first of a link's candidate paths
/// that is a file in `workspace` (blocking: run it off the UI thread).
pub(crate) fn first_existing_file(workspace: &Workspace, paths: &[PathBuf]) -> Option<PathBuf> {
    paths
        .iter()
        .find(|path| match workspace.stat_entry(path) {
            Ok(stat) => stat.is_file,
            Err(error) if error.kind == workspace::ErrorKind::Unsupported => {
                workspace.entry_exists(path).unwrap_or(false)
            }
            Err(_) => false,
        })
        .cloned()
}

/// A link's candidate paths as workspace-relative paths (`/x.md` is
/// `x.md`); anything that is not a plain relative path is dropped.
pub(crate) fn reference_paths(paths: &[String]) -> Vec<PathBuf> {
    paths
        .iter()
        .map(|p| PathBuf::from(p.trim_start_matches('/')))
        .filter(|p| {
            p.components().next().is_some()
                && p.components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
        })
        .collect()
}

impl Default for WorkingCopy {
    fn default() -> Self {
        let (copy_tx, copy_rx) = mpsc::channel();
        let id = uuid::Uuid::new_v4();
        Self {
            task_scope: format!("documents-{id}"),
            owner_id: id.to_string(),
            provider_epoch: 0,
            abandoned: Arc::new(AtomicBool::new(false)),
            workspace: None,
            document: None,
            resource: None,
            read_only_large: None,
            oversized: None,
            sniffed_format: None,
            dirty: false,
            revision: 0,
            phase: Phase::Idle,
            error: None,
            read_error: None,
            save_error: None,
            save_error_kind: None,
            local_overwrite_notice: None,
            recovered_draft_notice: None,
            conflict_copy_created: None,
            status: "Open a folder to start".into(),
            allow_quit: false,
            outgoing: Vec::new(),
            file_window: false,
            models: None,
            inherited_models: None,
            deferred_document: None,
            saves: 0,
            saved_at: None,
            saving_since: None,
            save_announced: false,
            auto_save: Default::default(),
            drafts: DraftCoordinator::default(),
            serial: 0,
            notice_serial: 0,
            session: None,
            autosave_request: None,
            observing: None,
            resource_observing: None,
            read_generation: 0,
            watch: None,
            observation_pending: false,
            observation_retry: None,
            observation_failures: 0,
            reading: None,
            lease_refused: None,
            watch_retry: None,
            watch_failures: 0,
            copy_tx,
            copy_rx,
            next_open: None,
            found_reference: FoundReference::default(),
            reference_serial: 0,
        }
    }
}

impl WorkingCopy {
    pub fn in_workspace(workspace: Arc<Workspace>) -> Self {
        Self {
            workspace: Some(workspace),
            ..Self::default()
        }
    }

    fn task_owner(&self, target: impl std::fmt::Display, generation: u64) -> Owner {
        Owner::new(
            self.task_scope.clone(),
            format!("{}:{}:{target}", self.owner_id, self.provider_epoch),
            generation,
        )
    }

    /// Releases the open document's retained models (and any not yet
    /// claimed) to whoever keeps the document open without this copy.
    pub fn take_document_models(&mut self) -> DocumentModels {
        let inherited = self.inherited_models.take();
        self.models
            .take()
            .map(|(_, models)| models)
            .or(inherited)
            .unwrap_or_default()
    }

    /// The next document instance this copy opens continues `models`.
    pub fn inherit_document_models(&mut self, models: DocumentModels) {
        self.inherited_models = Some(models);
    }

    pub fn set_draft_journal(&mut self, journal: Option<DraftJournal>) {
        self.drafts.journal = journal;
    }

    pub fn draft_journal(&self) -> Option<&DraftJournal> {
        self.drafts.journal.as_ref()
    }

    pub fn draft_saving(&self) -> bool {
        self.drafts.inflight > 0
    }

    pub fn has_unflushable_draft(&self) -> bool {
        self.draft_saving() || self.drafts.has_entry_on_disk
    }

    /// Background persistence does not block keyboard input or native commands.
    pub fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::AwaitComposition { .. })
    }

    /// The open file's session id and workspace-relative path, text or not.
    pub fn opened(&self) -> Option<(&str, &Path)> {
        if let Some(doc) = &self.document {
            Some((&doc.id, &doc.relative))
        } else if let Some(ro) = &self.read_only_large {
            Some((&ro.id, &ro.relative))
        } else if let Some(resource) = &self.resource {
            Some((&resource.id, &resource.relative))
        } else if let Some(oversized) = &self.oversized {
            Some((&oversized.id, &oversized.relative))
        } else {
            None
        }
    }

    /// `EditorSaveButton`'s status for the open document.
    pub fn save_status(&self) -> SaveStatus {
        let conflict = self.cloud_conflict();
        if self.save_error.is_some() && !conflict {
            SaveStatus::Failed
        } else if self.save_announced && self.session.as_ref().is_some_and(|s| s.has_active_write())
        {
            SaveStatus::Saving
        } else if !self.dirty
            && self
                .saved_at
                .is_some_and(|at| at.elapsed() < SAVED_STATUS_DURATION)
        {
            SaveStatus::Saved
        } else {
            SaveStatus::Clean
        }
    }

    /// The window schedules its repaint from the current confirmation's
    /// deadline, including when another save replaces an earlier confirmation.
    pub fn save_status_expiry(&self) -> Option<Instant> {
        if self.save_status() == SaveStatus::Saved {
            self.saved_at.map(|at| at + SAVED_STATUS_DURATION)
        } else {
            None
        }
    }

    /// The Save failed chip: write the current input again.
    pub fn retry_save(&mut self, ctx: &Wake) {
        if self.abandoned.load(Ordering::Acquire) {
            return;
        }
        if self.session.as_mut().is_some_and(|s| s.retry()) {
            self.save_error = None;
            self.save_error_kind = None;
            self.auto_save.cancel();
            self.drafts.sync_schedule(
                self.document.as_ref(),
                self.session.as_ref(),
                Instant::now(),
            );
            ctx.notify();
        }
    }

    /// Window blur/hidden: flush pending typing in place without freezing input.
    pub fn flush_pending_auto_save(&mut self, ctx: &Wake) {
        if self.auto_save.flush() {
            self.poll_copy(ctx, Instant::now());
        }
    }

    /// Flushes any pending unflushable draft to [`DraftJournal`] immediately
    /// (for example when closing with unsaved unflushable changes).
    pub fn flush_unflushable_draft(&mut self) {
        if let (Some(doc), Some(session)) = (&self.document, &self.session)
            && let Some((journal, entry)) =
                self.drafts
                    .take_due_entry(doc, session, Instant::now(), true)
        {
            let _ = journal.write_entry(&entry);
        }
    }

    /// Terminal "Close Anyway": journal any unflushable draft, then prevent
    /// queued saves and late host messages from starting another storage write.
    /// A provider call that already started may still commit; it is not undone.
    pub fn abandon_unsaved(&mut self) {
        self.flush_unflushable_draft();
        self.abandoned.store(true, Ordering::Release);
        self.auto_save.cancel();
        self.autosave_request = None;
        self.session = None;
        self.watch = None;
        self.clear_observation_retry();
        self.phase = Phase::Idle;
        self.dirty = false;
        self.allow_quit = true;
        self.outgoing.clear();
    }

    pub fn saving(&self) -> bool {
        self.session.as_ref().is_some_and(|s| !s.drained()) || self.autosave_request.is_some()
    }

    fn retire_conflict_snapshot(&mut self) {
        self.auto_save.cancel();
        self.autosave_request = None;
        self.outgoing
            .retain(|m| !matches!(m, HostMessage::Snapshot { freeze: false, .. }));
    }
    pub fn cloud_conflict(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.conflicted())
    }

    /// Returns the structured conflict state `(base, ours, theirs)` when a
    /// hosted conflict is pending (`DP-05` `Compare` exit).
    pub fn conflict_state(&self) -> Option<&ConflictState> {
        self.session.as_ref()?.conflict.as_ref()
    }

    /// Exit 3 (`Accept Remote` / `Command::ReloadCloudBaseline`): adopts the
    /// newer remote baseline as an undoable external step and clears conflict (`DP-05`).
    pub fn reload_cloud_baseline(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(remote_text) = session.reload_external() else {
            return;
        };
        if let Some(mut doc) = self.deferred_document.take() {
            doc.text = remote_text.as_str().to_owned();
            self.document = Some(doc);
        } else if let Some(doc) = &mut self.document {
            doc.text = remote_text.as_str().to_owned();
        }
        if let Some(doc) = self.document.clone() {
            self.remove_draft_entry(&doc);
        }
        self.error = None;
        self.save_error = None;
        self.save_error_kind = None;
        self.sync_state();
        self.show_storage_update(None);
    }

    /// Exit 2 (`Keep Mine` / `Command::KeepLocalCloudDraft`): rebases `ours`
    /// onto `remote_version` (`deferred_document`) and dispatches a conditional
    /// write immediately (`DP-05`).
    pub fn keep_local_cloud_draft(&mut self, ctx: &Wake) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(ours) = session.keep_local() else {
            return;
        };
        if let Some(mut remote_doc) = self.deferred_document.take() {
            let remote_baseline = remote_doc.text.clone();
            remote_doc.text = ours.as_str().to_owned();
            let doc_id = remote_doc.id.clone();
            self.document = Some(remote_doc);
            self.outgoing.push(HostMessage::Saved {
                id: doc_id,
                revision: 0,
                text: remote_baseline,
            });
        }
        self.error = None;
        self.save_error = None;
        self.save_error_kind = None;
        self.sync_state();
        self.pump(ctx);
        if self.autosave_request.is_none()
            && self
                .session
                .as_ref()
                .is_some_and(|s| s.needs_snapshot && !s.has_active_write())
        {
            self.request_autosave_snapshot(Instant::now(), ctx);
        }
        ctx.notify();
    }

    /// Exit 4 (`Save As Copy` / `Command::SaveConflictCopy`): writes `ours` to
    /// `<stem> (conflict copy).<ext>` in the workspace and reloads the original
    /// document to `theirs` (`DP-05`).
    pub fn save_conflict_copy(&mut self, ctx: &Wake) {
        if !self.cloud_conflict() {
            return;
        }
        let (Some(ws), Some(doc), Some(session)) =
            (self.workspace.clone(), self.document.clone(), &self.session)
        else {
            return;
        };
        let ours = session.latest_draft_buffer();
        let parent = doc.relative.parent().map(PathBuf::from).unwrap_or_default();
        let file_name = doc
            .relative
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "untitled".into());
        let id = doc.id.clone();
        let tx = self.copy_tx.clone();
        let wake = ctx.clone();
        let owner = self.task_owner(
            format!("conflict-copy:{}", doc.relative.to_string_lossy()),
            self.read_generation,
        );
        let max_bytes = (ws.text_limit() as u64).max(1);
        let input_bytes = (ours.len() as u64).min(max_bytes);

        io::submit_admitted(
            owner,
            "document-conflict-copy",
            input_bytes,
            max_bytes,
            IoLane::Save,
            move |lease_res| {
                let lease = match lease_res {
                    Ok(lease) => lease,
                    Err(rejection) => {
                        let err = workspace::Error::new(
                            workspace::ErrorKind::Unsupported,
                            rejection.to_string(),
                        );
                        let _ = tx.send(CopyCompleted::ConflictCopy {
                            id,
                            result: Err(err),
                        });
                        wake.notify();
                        return;
                    }
                };
                if lease.cancelled() {
                    return;
                }
                let text = ours.as_str();
                let mut result = Err(workspace::Error::new(
                    workspace::ErrorKind::AlreadyExists,
                    crate::localization::t("native.workspace.nameExhausted"),
                ));
                for index in 1..=100 {
                    let candidate_name = reconcile::conflict_copy_filename(&file_name, index);
                    let candidate_rel = if parent.as_os_str().is_empty() {
                        PathBuf::from(&candidate_name)
                    } else {
                        parent.join(&candidate_name)
                    };
                    if matches!(ws.entry_exists(&candidate_rel), Ok(true)) {
                        continue;
                    }
                    match ws.create_entry(&parent, &candidate_name, false, text) {
                        Ok(created) => {
                            result = Ok(created);
                            break;
                        }
                        Err(err) if err.kind == workspace::ErrorKind::AlreadyExists => continue,
                        Err(err) => {
                            result = Err(err);
                            break;
                        }
                    }
                }
                drop(lease);
                let _ = tx.send(CopyCompleted::ConflictCopy { id, result });
                wake.notify();
            },
        );
    }

    /// `DP-31`: normalizes mixed or lone-`CR` line endings on the open document
    /// to the dominant uniform discipline (`LF` or `CRLF`), thaws the editor to
    /// read-write, and schedules saving the normalized bytes.
    pub fn normalize_open_line_endings(&mut self, ctx: &Wake) {
        let Some(doc) = &mut self.document else {
            return;
        };
        if !doc.requires_line_ending_normalization() {
            return;
        }
        doc.normalize_line_endings();
        let doc_id = doc.id.clone();
        let lossy = doc.is_lossy_readonly();
        self.ensure_session(ctx);
        if let Some(session) = &mut self.session {
            session.mark_line_ending_normalized();
        }
        self.save_error = None;
        self.save_error_kind = None;
        let now = Instant::now();
        self.auto_save.schedule(now);
        self.sync_state();
        self.outgoing.push(HostMessage::Policy {
            id: doc_id,
            lossy_readonly: lossy,
            requires_line_ending_normalization: false,
        });
        self.thaw();
        self.schedule_deadlines(ctx, now);
        ctx.notify();
    }

    pub fn dismiss_local_overwrite_notice(&mut self) {
        self.local_overwrite_notice = None;
    }

    pub fn dismiss_recovered_draft_notice(&mut self) {
        self.recovered_draft_notice = None;
    }

    pub fn take_conflict_copy_created(&mut self) -> Option<PathBuf> {
        self.conflict_copy_created.take()
    }

    pub fn clear_hosted_drafts(&self) -> usize {
        self.drafts.clear_hosted_entries()
    }

    pub(super) fn clear_observation_retry(&mut self) {
        self.observation_retry = None;
        self.observation_failures = 0;
    }
    fn clear_watch_retry(&mut self) {
        self.watch_retry = None;
        self.watch_failures = 0;
    }
    /// A change subscription that ended or could not start is never the
    /// person's error. A lease that ended waits for the project to reconnect
    /// and rebind this copy; anything else subscribes again later.
    fn watch_failed(&mut self, error: &workspace::Error, ctx: &Wake) {
        self.watch = None;
        let retry = (error.kind != workspace::ErrorKind::StaleLease).then(|| {
            let delay = WATCH_RETRIES[self.watch_failures.min(WATCH_RETRIES.len() - 1)];
            self.watch_failures += 1;
            delay
        });
        self.watch_retry = retry.map(|delay| Instant::now() + delay);
        if let Some(delay) = retry {
            ctx.after(delay);
        }
        crate::platform::diagnostics::warn(
            "[cloud-recovery] document watch ended",
            serde_json::json!({
                "kind": format!("{:?}", error.kind),
                "retry_ms": retry.map(|d| d.as_millis() as u64),
            }),
        );
    }
    /// A background read (a re-read after a change, a rebind) that failed:
    /// a lease that ended or a fault in transit says nothing (the project
    /// reconnects, the next change or retry reads again); what needs the
    /// person, such as a file that is gone, is said.
    fn background_failed(&mut self, what: &str, error: workspace::Error) -> bool {
        let quiet = matches!(
            error.kind,
            workspace::ErrorKind::StaleLease | workspace::ErrorKind::Io
        );
        if quiet {
            crate::platform::diagnostics::warn(
                "[cloud-recovery] background read failed",
                serde_json::json!({ "read": what, "kind": format!("{:?}", error.kind) }),
            );
        } else {
            self.error = Some(error.to_string());
        }
        quiet
    }
    pub(crate) fn ensure_session(&mut self, ctx: &Wake) {
        if let Some(doc) = &self.document {
            if self.session.as_ref().is_none_or(|s| s.id != doc.id) {
                let mut session =
                    DocumentEditingSession::new(doc.id.clone(), doc.text.as_str(), self.revision);
                session.cloud = self
                    .workspace
                    .as_ref()
                    .is_some_and(|ws| ws.local_root().is_none());
                self.session = Some(session);
                self.clear_observation_retry();
                self.clear_watch_retry();
                self.auto_save.cancel();
                self.drafts.reset();
                self.saving_since = None;
                self.save_announced = false;
                self.saved_at = None;
                self.autosave_request = None;
                self.read_generation += 1;
                self.observing = None;
                self.observation_pending = false;
                self.watch = None;
                self.start_watch(ctx);
            }
        } else {
            self.session = None;
            self.auto_save.cancel();
            self.drafts.reset();
            self.autosave_request = None;
            // A preview keeps its own re-read and subscription retries.
            if self.resource.is_none() {
                self.clear_observation_retry();
                self.clear_watch_retry();
                self.watch = None;
                self.resource_observing = None;
                self.observation_pending = false;
            }
        }
    }

    pub(crate) fn start_watch(&mut self, ctx: &Wake) {
        if let Some(ws) = &self.workspace
            && ws.capabilities().watch
            && !self.allow_quit
        {
            let wake = ctx.clone();
            let notify: workspace::ports::Notify = Arc::new(move || wake.notify());
            let subscription = match (&self.document, &self.resource) {
                (Some(doc), _) => ws.watch(doc, notify),
                // Binary resources have no text revision. A provider's root
                // change stream still carries scoped hints, filtered below.
                (_, Some(_)) => ws.watch_root(notify),
                _ => return,
            };
            match subscription {
                Ok(watch) => self.watch = Some(watch),
                Err(error) => self.watch_failed(&error, ctx),
            }
        }
    }

    pub fn observe_publication(&mut self) {
        self.revalidate();
    }

    pub fn revalidate(&mut self) {
        if self.document.is_some() || self.resource.is_some() {
            self.read_generation += 1;
            self.observation_pending = true;
        }
    }

    pub fn pause_watch(&mut self) {
        self.clear_observation_retry();
        self.clear_watch_retry();
        self.watch = None;
        self.observing = None;
        self.resource_observing = None;
        self.observation_pending = false;
        self.read_generation += 1;
    }

    pub fn resume_watch(&mut self, ctx: &Wake) {
        if self.watch.is_none()
            && ((self.document.is_some() && self.session.is_some()) || self.resource.is_some())
        {
            self.revalidate();
            self.start_watch(ctx);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn watching(&self) -> bool {
        self.watch.is_some()
    }

    /// Read-only protocol probe: distinguishes a window-triggered snapshot
    /// from a later idle timer without imposing a wall-clock timing assertion.
    #[cfg(any(test, feature = "test-support"))]
    pub fn snapshot_request_serial(&self) -> u64 {
        self.serial
    }

    pub fn operation_ready(&self) -> bool {
        matches!(self.phase, Phase::Prepared)
    }

    pub fn can_prepare_operation(&self) -> bool {
        matches!(self.phase, Phase::Idle)
    }

    pub fn release_operation(&mut self, ctx: &Wake) {
        self.clear_observation_retry();
        self.phase = Phase::Idle;
        self.read_generation += 1;
        self.observation_pending = false;
        self.autosave_request = None;
        self.outgoing
            .retain(|m| !matches!(m, HostMessage::Snapshot { freeze: true, .. }));
        self.thaw();
        self.start_watch(ctx);
    }

    /// Rebinds this retained Working Copy to a new lease of the same storage (`DP-01`, `DP-05`).
    pub fn rebind_workspace(&mut self, ws: Arc<Workspace>, ctx: &Wake) {
        if self
            .workspace
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &ws))
        {
            return;
        }
        self.workspace = Some(ws.clone());
        self.provider_epoch += 1;
        self.clear_observation_retry();
        self.clear_watch_retry();
        self.resource_observing = None;
        self.watch = None;
        self.observing = None;
        self.observation_pending = false;
        self.read_generation += 1;
        let tx = self.copy_tx.clone();
        let wake = ctx.clone();
        if let (Some(doc), Some(session)) = (self.document.clone(), self.session.as_ref()) {
            let id = session.id.clone();
            let generation = self.read_generation;
            let owner = self.task_owner(doc.relative.to_string_lossy(), generation);
            let budget = read_budget(&doc.relative.to_string_lossy(), &ws);
            io::submit_admitted(
                owner,
                "document-rebind",
                0,
                budget,
                IoLane::InteractiveOpen,
                move |lease_res| {
                    let Ok(lease) = lease_res else {
                        return;
                    };
                    if lease.cancelled() {
                        return;
                    }
                    let result = ws.adopt(&doc);
                    if lease.cancelled() {
                        return;
                    }
                    drop(lease);
                    let _ = tx.send(CopyCompleted::Rebound {
                        id,
                        generation,
                        result,
                    });
                    wake.notify();
                },
            );
        } else if let Some(resource) = &self.resource {
            let id = resource.id.clone();
            let generation = self.read_generation;
            let relative = resource.relative.clone();
            let owner = self.task_owner(relative.to_string_lossy(), self.read_generation);
            io::submit_admitted(
                owner,
                "resource-rebind",
                0,
                1,
                IoLane::InteractiveOpen,
                move |lease_res| {
                    let Ok(lease) = lease_res else {
                        return;
                    };
                    if lease.cancelled() {
                        return;
                    }
                    let result = ws.resource(&relative);
                    if lease.cancelled() {
                        return;
                    }
                    drop(lease);
                    let _ = tx.send(CopyCompleted::ResourceRebound {
                        id,
                        generation,
                        relative,
                        result,
                    });
                    wake.notify();
                },
            );
        }
    }

    pub fn rebind_document(&mut self, document: Document) {
        debug_assert!(self.operation_ready());
        debug_assert_eq!(self.document.as_ref().map(|d| &d.id), Some(&document.id));
        self.outgoing.push(HostMessage::Rebind {
            id: document.id.clone(),
            name: document.relative.to_string_lossy().into_owned(),
            resource: None,
        });
        self.document = Some(document);
    }

    pub fn rebind_resource(&mut self, relative: PathBuf, preview: workspace::PreviewResource) {
        if let Some(resource) = &mut self.resource {
            self.revision += 1;
            resource.relative = relative;
            resource.preview = preview.clone();
            self.outgoing.push(HostMessage::Rebind {
                id: resource.id.clone(),
                name: resource.relative.to_string_lossy().into_owned(),
                resource: Some(preview),
            });
        } else if let Some(oversized) = &mut self.oversized {
            oversized.relative = relative;
            self.outgoing.push(HostMessage::Rebind {
                id: oversized.id.clone(),
                name: oversized.relative.to_string_lossy().into_owned(),
                resource: None,
            });
        } else if let Some(ro) = &mut self.read_only_large {
            ro.relative = relative;
            self.outgoing.push(HostMessage::Rebind {
                id: ro.id.clone(),
                name: ro.relative.to_string_lossy().into_owned(),
                resource: None,
            });
        }
    }

    pub fn remove_after_operation(&mut self, ctx: &Wake) {
        self.execute_copy(Intent::CloseFile, ctx);
    }

    pub fn cancel_quit(&mut self, ctx: &Wake) {
        if self.abandoned.load(Ordering::Acquire) {
            return;
        }
        let pending_quit = matches!(
            &self.phase,
            Phase::Snapshot {
                intent: Intent::Quit,
                ..
            } | Phase::AwaitComposition {
                intent: Intent::Quit
            } | Phase::Draining {
                intent: Intent::Quit
            }
        );
        if self.allow_quit || pending_quit {
            self.allow_quit = false;
            self.phase = Phase::Idle;
            self.outgoing
                .retain(|m| !matches!(m, HostMessage::Snapshot { freeze: true, .. }));
            self.thaw();
            if self.watch.is_none() {
                self.start_watch(ctx);
            }
        }
    }

    pub(crate) fn sync_state(&mut self) {
        if let Some(s) = &self.session {
            self.dirty = s.dirty;
            self.revision = s.revision;
        }
    }

    pub(super) fn begin_with<F>(&mut self, intent: Intent, ctx: &Wake, open_folder: F)
    where
        F: FnOnce(&mut Self, Intent, &Wake),
    {
        if self.abandoned.load(Ordering::Acquire) {
            return;
        }
        if !matches!(self.phase, Phase::Idle) {
            self.defer_open(intent);
            return;
        }
        self.ensure_session(ctx);
        if let (Intent::OpenFile(path), Some((_, open))) = (&intent, self.opened())
            && path == open
        {
            return;
        }
        if self.document.is_none() {
            if matches!(intent, Intent::OpenFolder(_) | Intent::OpenSingleFile(_)) {
                open_folder(self, intent, ctx);
            } else {
                self.execute_copy(intent, ctx);
            }
            return;
        }
        self.request_barrier_snapshot(intent, ctx);
    }

    /// `onActivePathChange`: a file chosen while the copy is busy. A switch
    /// still draining the current file takes the newer target at once; one
    /// already reading (or a save) opens it next. Closing, quitting and
    /// folder changes keep the choice from outliving them.
    fn defer_open(&mut self, intent: Intent) {
        if !matches!(intent, Intent::OpenFile(_)) {
            return;
        }
        match &mut self.phase {
            Phase::Snapshot {
                intent: pending, ..
            }
            | Phase::AwaitComposition { intent: pending }
            | Phase::Draining { intent: pending } => match pending {
                Intent::OpenFile(_) => *pending = intent,
                Intent::Save | Intent::Reload => self.next_open = Some(intent),
                _ => {}
            },
            Phase::Working => self.next_open = Some(intent),
            Phase::Idle | Phase::Prepared => {}
        }
    }

    fn request_barrier_snapshot(&mut self, intent: Intent, ctx: &Wake) {
        self.autosave_request = None;
        self.serial += 1;
        self.auto_save.cancel();
        let now = Instant::now();
        self.outgoing.push(HostMessage::Snapshot {
            request: self.serial,
            freeze: true,
        });
        self.phase = Phase::Snapshot {
            request: self.serial,
            intent,
            since: now,
        };
        // `DP-42`: schedule only the exact 5s snapshot deadline, never a 100ms ticker.
        ctx.after(SNAPSHOT_TIMEOUT);
    }

    /// Builds per-instance [`crate::file_bench::registry::DocumentContext`] (`RG-10`, `RG-11`)
    /// without mutating global or thread-local tables.
    pub fn build_context(&self, relative: &Path) -> crate::file_bench::registry::DocumentContext {
        let folder = self
            .workspace
            .as_ref()
            .filter(|ws| ws.local_root().is_some())
            .and_then(|ws| ws.absolute(relative).ok())
            .and_then(|p| p.parent().map(PathBuf::from));

        let web_source = self
            .workspace
            .as_ref()
            .filter(|ws| ws.local_root().is_none() && ws.capabilities().preview)
            .map(|ws| {
                crate::platform::webview::Source(Arc::new(WorkspaceAssets {
                    workspace: ws.clone(),
                    base: relative.parent().map(PathBuf::from).unwrap_or_default(),
                    retries: if cfg!(test) { &[] } else { &ASSET_RETRIES },
                }))
            });

        let assets = self
            .workspace
            .as_ref()
            .filter(|ws| ws.capabilities().preview)
            .and_then(|ws| {
                let root = ws.resource_id(Path::new("")).ok()?;
                let ws = ws.clone();
                Some(crate::file_bench::registry::DocumentAssets {
                    workspace: crate::file_bench::workbench::catalog::resource_key(&root),
                    document: relative.to_path_buf(),
                    read: Arc::new(move |path: &Path| {
                        ws.markdown_asset_bytes(path, MARKDOWN_ASSET_MAX_BYTES).ok()
                    }),
                })
            });

        let source_kind = self
            .workspace
            .as_ref()
            .map_or(crate::file_bench::registry::SourceKind::Local, |ws| {
                crate::file_bench::registry::SourceKind::from_workspace(ws)
            });

        crate::file_bench::registry::DocumentContext {
            folder,
            web_source,
            assets,
            source_kind,
            sniffed_format: self.sniffed_format,
            models: Default::default(),
        }
    }

    fn push_context(&mut self, id: &str, relative: &Path) {
        let mut context = self.build_context(relative);
        let (_, models) = match self.models.take() {
            Some(current) if current.0 == id => self.models.insert(current),
            _ => {
                let inherited = self.inherited_models.take().unwrap_or_default();
                self.models.insert((id.to_owned(), inherited))
            }
        };
        context.models = models.handle();
        self.outgoing.push(HostMessage::Context {
            id: id.to_owned(),
            context,
        });
    }

    fn open_message(&self, doc: &Document, shown_text: &str, external: bool) -> HostMessage {
        HostMessage::Open {
            id: doc.id.clone(),
            name: doc.relative.to_string_lossy().into_owned(),
            text: shown_text.to_owned(),
            revision: self.revision,
            external,
        }
    }

    fn push_policy_if_needed(&mut self, doc: &Document) {
        let lossy = doc.is_lossy_readonly();
        let norm = doc.requires_line_ending_normalization();
        if lossy || norm {
            self.outgoing.push(HostMessage::Policy {
                id: doc.id.clone(),
                lossy_readonly: lossy,
                requires_line_ending_normalization: norm,
            });
        }
    }

    pub(crate) fn show_document(&mut self) {
        if let Some(doc) = self.document.clone() {
            self.push_context(&doc.id, &doc.relative);
            let msg = self.open_message(&doc, &doc.text, false);
            self.outgoing.push(msg);
            self.push_policy_if_needed(&doc);
        } else if let Some(ro) = self.read_only_large.clone() {
            self.push_context(&ro.id, &ro.relative);
            self.outgoing.push(HostMessage::Open {
                id: ro.id.clone(),
                name: ro.relative.to_string_lossy().into_owned(),
                text: ro.text,
                revision: 0,
                external: false,
            });
            self.outgoing.push(HostMessage::ReadOnlyLarge {
                id: ro.id,
                size_bytes: ro.size_bytes,
                edit_limit_bytes: ro.edit_limit_bytes,
            });
        } else if let Some(resource) = self.resource.clone() {
            self.push_context(&resource.id, &resource.relative);
            self.outgoing.push(HostMessage::OpenResource {
                id: resource.id,
                name: resource.relative.to_string_lossy().into_owned(),
                path: resource.preview,
            });
        } else if let Some(oversized) = self.oversized.clone() {
            self.push_context(&oversized.id, &oversized.relative);
            self.outgoing.push(HostMessage::Oversized {
                id: oversized.id,
                name: oversized.relative.to_string_lossy().into_owned(),
                size_bytes: oversized.size_bytes,
                limit_bytes: oversized.limit_bytes,
                can_reveal_in_finder: oversized.can_reveal_in_finder,
            });
        } else {
            self.models = None;
            self.outgoing.push(HostMessage::Clear);
        }
    }

    fn show_storage_update(&mut self, baseline_override: Option<String>) {
        self.saved_at = None;
        self.saving_since = None;
        self.save_announced = false;
        self.autosave_request = None;
        self.read_generation += 1;
        self.outgoing
            .retain(|m| !matches!(m, HostMessage::Snapshot { .. } | HostMessage::Saved { .. }));
        if let Some(doc) = &self.document {
            let doc_clone = doc.clone();
            self.push_context(&doc_clone.id, &doc_clone.relative);
            let message = self.open_message(&doc_clone, &doc_clone.text, true);
            self.outgoing.push(message);
            if let Some(base_text) = baseline_override {
                self.outgoing.push(HostMessage::Saved {
                    id: doc_clone.id.clone(),
                    revision: self.revision,
                    text: base_text,
                });
            }
            self.push_policy_if_needed(&doc_clone);
        }
    }

    /// `openWorkspaceCandidates` / `openWorkspaceCandidateAt`: open the
    /// first of a link's candidate paths that exists (one candidate opens
    /// at once; several are probed off the UI thread, [`Self::open_found_reference`]),
    /// then reveal `fragment` in it once it is shown.
    fn open_reference<F>(
        &mut self,
        paths: &[String],
        fragment: Option<String>,
        ctx: &Wake,
        open_folder: F,
    ) where
        F: FnOnce(&mut Self, Intent, &Wake),
    {
        let Some(workspace) = self.workspace.clone() else {
            return;
        };
        self.reference_serial += 1;
        match reference_paths(paths).as_slice() {
            [] => {}
            [path] => self.open_reference_path(path.clone(), fragment, ctx, open_folder),
            candidates => {
                let (serial, candidates) = (self.reference_serial, candidates.to_vec());
                let (found, ctx) = (self.found_reference.clone(), ctx.clone());
                io::submit_serialized(None, IoLane::InteractiveOpen, move || {
                    let path = first_existing_file(&workspace, &candidates);
                    *found.lock().unwrap() = Some((serial, path, fragment));
                    ctx.notify();
                });
            }
        }
    }

    fn open_reference_path<F>(
        &mut self,
        path: PathBuf,
        fragment: Option<String>,
        ctx: &Wake,
        open_folder: F,
    ) where
        F: FnOnce(&mut Self, Intent, &Wake),
    {
        self.begin_with(Intent::OpenFile(path.clone()), ctx, open_folder);
        if let Some(fragment) = fragment.filter(|f| !f.is_empty()) {
            self.outgoing.push(HostMessage::Reveal {
                name: path.to_string_lossy().into_owned(),
                fragment,
            });
        }
    }

    /// The newest link's probe came back: open what it found (nothing when
    /// no candidate exists, or a newer link superseded it).
    pub(super) fn open_found_reference<F>(&mut self, ctx: &Wake, open_folder: F)
    where
        F: FnOnce(&mut Self, Intent, &Wake),
    {
        let found = self.found_reference.lock().unwrap().take();
        if let Some((serial, Some(path), fragment)) = found
            && serial == self.reference_serial
        {
            self.open_reference_path(path, fragment, ctx, open_folder);
        }
    }

    pub(super) fn client_with<F>(&mut self, message: ClientMessage, ctx: &Wake, open_folder: F)
    where
        F: FnOnce(&mut Self, Intent, &Wake),
    {
        if self.abandoned.load(Ordering::Acquire) {
            return;
        }
        self.ensure_session(ctx);
        let now = Instant::now();
        match message {
            ClientMessage::RetryInput { id } => {
                if self.opened().is_some_and(|(current, _)| current == id) {
                    self.revalidate();
                    ctx.notify();
                }
            }
            // The workbench reads a failed pane's file again itself.
            ClientMessage::RetryRead => {}
            ClientMessage::LiveBuffer { id, revision, text } => {
                if let Some(s) = &mut self.session
                    && s.id == id
                    && revision >= s.revision
                {
                    s.record_live_buffer(revision, text);
                    self.drafts
                        .sync_schedule(self.document.as_ref(), self.session.as_ref(), now);
                    self.schedule_deadlines(ctx, now);
                }
            }
            ClientMessage::Dirty {
                id,
                revision,
                dirty,
            } => {
                if let Some(s) = &mut self.session
                    && s.id == id
                    && revision >= s.revision
                {
                    if dirty || revision > self.revision {
                        self.saved_at = None;
                    }
                    s.local_edit(revision, dirty);
                    if s.needs_snapshot {
                        self.auto_save.schedule(now);
                    } else {
                        self.auto_save.cancel();
                    }
                    self.sync_state();
                    self.drafts
                        .sync_schedule(self.document.as_ref(), self.session.as_ref(), now);
                    if let Phase::AwaitComposition { intent } = &self.phase {
                        let intent = intent.clone();
                        self.phase = Phase::Idle;
                        self.begin_with(intent, ctx, open_folder);
                        return;
                    }
                    self.schedule_deadlines(ctx, now);
                    ctx.notify();
                }
            }
            ClientMessage::NormalizeLineEndings { id } => {
                if self.document.as_ref().is_some_and(|d| d.id == id) {
                    self.normalize_open_line_endings(ctx);
                }
            }
            ClientMessage::Deferred { request, id } => {
                if !self.document.as_ref().is_some_and(|d| d.id == id) {
                    return;
                }
                if matches!(&self.phase, Phase::Snapshot { request: expected, .. } if request == *expected)
                {
                    let Phase::Snapshot { intent, .. } =
                        std::mem::replace(&mut self.phase, Phase::Idle)
                    else {
                        unreachable!()
                    };
                    self.phase = Phase::AwaitComposition { intent };
                    self.thaw();
                } else if self
                    .autosave_request
                    .is_some_and(|(expected, _, _)| expected == request)
                {
                    self.autosave_request = None;
                    if let Some(s) = &mut self.session {
                        s.needs_snapshot = false;
                    }
                }
            }
            ClientMessage::Snapshot {
                request,
                id,
                revision,
                text,
            } => {
                if !self.document.as_ref().is_some_and(|d| d.id == id) {
                    return;
                }
                let barrier = matches!(&self.phase, Phase::Snapshot { request: expected, .. } if request == *expected);
                let automatic = self.autosave_request.is_some_and(|(expected, epoch, _)| {
                    expected == request && self.session.as_ref().is_some_and(|s| s.epoch == epoch)
                });
                if !barrier && !automatic {
                    return;
                }
                let limit = self
                    .workspace
                    .as_ref()
                    .map_or(MAX_TEXT_BYTES, |ws| ws.text_limit());
                let has_forbidden = text
                    .chunks_in(0..text.len())
                    .any(|chunk| chunk.contains(['\0', '\r']));
                if text.len() > limit || has_forbidden {
                    self.fail(crate::localization::t("native.editor.invalidSnapshot").into());
                    return;
                }
                if revision < self.revision {
                    if automatic {
                        self.autosave_request = None;
                        ctx.notify();
                    } else {
                        self.fail(crate::localization::t("native.editor.outdatedSnapshot").into());
                    }
                    return;
                }
                let snapshot = Snapshot { revision, text };
                let was_conflicted = self.cloud_conflict();
                self.session.as_mut().unwrap().enqueue(snapshot);
                if was_conflicted && !self.cloud_conflict() {
                    self.document = self.deferred_document.take().or(self.document.take());
                    self.error = None;
                    self.sync_state();
                    self.show_storage_update(None);
                }
                self.auto_save.cancel();
                self.sync_state();
                self.drafts
                    .sync_schedule(self.document.as_ref(), self.session.as_ref(), now);
                if automatic {
                    self.autosave_request = None;
                }
                if barrier {
                    let Phase::Snapshot { intent, .. } =
                        std::mem::replace(&mut self.phase, Phase::Idle)
                    else {
                        unreachable!()
                    };
                    self.phase = Phase::Draining { intent };
                }
                self.pump_with(ctx, open_folder);
            }
            ClientMessage::Loaded { id } => {
                if self.document.as_ref().is_some_and(|d| d.id == id) {
                    self.pump_with(ctx, open_folder);
                }
            }
            ClientMessage::OpenPaths { paths } => {
                self.open_reference(&paths, None, ctx, open_folder);
            }
            ClientMessage::OpenPathsAt { paths, fragment } => {
                self.open_reference(&paths, Some(fragment), ctx, open_folder);
            }
            ClientMessage::Fault { message } => {
                let message = crate::localization::tf(
                    "native.editor.fault",
                    &[(
                        "detail",
                        message.chars().take(300).collect::<String>().into(),
                    )],
                );
                if self.busy() {
                    self.fail(message);
                } else {
                    self.error = Some(message);
                    self.autosave_request = None;
                }
            }
            ClientMessage::Action { .. } => {}
        }
    }

    pub(crate) fn thaw(&mut self) {
        self.outgoing.push(HostMessage::Thaw);
    }

    pub(crate) fn fail(&mut self, message: String) {
        self.error = Some(message);
        self.phase = Phase::Idle;
        self.autosave_request = None;
        self.status = "Unable to save · input retained".into();
        self.thaw();
    }

    fn pump(&mut self, ctx: &Wake) {
        self.pump_with(ctx, |_, _, _| {});
    }

    pub(super) fn pump_with<F>(&mut self, ctx: &Wake, open_folder: F)
    where
        F: FnOnce(&mut Self, Intent, &Wake),
    {
        if let Some(s) = &mut self.session {
            if let (Some(ws), Some(doc)) = (&self.workspace, &self.document)
                && let Some(commit) = s.next_commit()
            {
                let (ws, doc, tx, wake) =
                    (ws.clone(), doc.clone(), self.copy_tx.clone(), ctx.clone());
                let snapshot_buf = commit.snapshot.text.clone();
                let abandoned = self.abandoned.clone();
                let sequence = commit.sequence;
                let doc_id = doc.id.clone();
                let owner = Owner::new(
                    self.task_scope.clone(),
                    format!(
                        "{}:{}:{}",
                        self.owner_id,
                        self.provider_epoch,
                        doc.relative.to_string_lossy()
                    ),
                    self.read_generation,
                );
                let max_bytes = (ws.text_limit() as u64).max(1);
                let input_bytes = (snapshot_buf.len() as u64).min(max_bytes);

                self.status = "Saving…".into();
                self.saving_since = Some(Instant::now());
                self.saved_at = None;
                self.save_announced = matches!(
                    self.phase,
                    Phase::Draining {
                        intent: Intent::Save
                    }
                );
                if !self.save_announced {
                    ctx.after(auto_save::SLOW_SAVE);
                }

                // `DP-41` & `DP-44`: save runs on the bounded admitted I/O pool
                // sharing the `$O(1)$` `Buffer` snapshot without cloning `String`.
                io::submit_admitted(
                    owner,
                    "document-save",
                    input_bytes,
                    max_bytes,
                    IoLane::Save,
                    move |lease_res| {
                        let lease = match lease_res {
                            Ok(lease) => lease,
                            Err(rejection) => {
                                let err = workspace::Error::new(
                                    workspace::ErrorKind::Io,
                                    rejection.to_string(),
                                );
                                let _ = tx.send(CopyCompleted::Save {
                                    id: doc_id,
                                    sequence,
                                    result: Err(err),
                                });
                                wake.notify();
                                return;
                            }
                        };
                        if lease.cancelled() || abandoned.load(Ordering::Acquire) {
                            let err = workspace::Error::new(
                                workspace::ErrorKind::Io,
                                crate::platform::tasks::Rejection::Cancelled.to_string(),
                            );
                            let _ = tx.send(CopyCompleted::Save {
                                id: doc_id,
                                sequence,
                                result: Err(err),
                            });
                            wake.notify();
                            return;
                        }
                        let result = io::catch_save(|| ws.save(&doc, snapshot_buf.as_str()));
                        drop(lease);
                        let _ = tx.send(CopyCompleted::Save {
                            id: doc_id,
                            sequence,
                            result,
                        });
                        wake.notify();
                    },
                );
            }
            if let Some(snapshot) = s.take_receipt() {
                self.outgoing.push(HostMessage::Saved {
                    id: s.id.clone(),
                    revision: snapshot.revision,
                    text: snapshot.text.as_str().to_owned(),
                });
            }
        }
        self.sync_state();
        if let Phase::Draining { intent } = &self.phase {
            if self
                .session
                .as_ref()
                .is_none_or(DocumentEditingSession::drained)
            {
                let intent = intent.clone();
                if matches!(intent, Intent::OpenFolder(_) | Intent::OpenSingleFile(_)) {
                    open_folder(self, intent, ctx);
                } else {
                    self.execute_copy(intent, ctx);
                }
            } else if let Some(s) = &self.session
                && !s.has_active_write()
            {
                if let Some(error) = &s.error {
                    let msg = error.message.clone();
                    self.fail(msg);
                } else if s.conflicted() {
                    self.fail(crate::localization::t("editor.session.cloudConflict").into());
                } else if s.needs_snapshot {
                    // A late revision can arrive while the first frozen
                    // snapshot is writing. Preserve the original intent and
                    // re-snapshot immediately, without entering idle autosave
                    // or releasing the close barrier early.
                    self.request_barrier_snapshot(intent.clone(), ctx);
                }
            }
        }
    }

    pub(super) fn execute_copy(&mut self, intent: Intent, ctx: &Wake) {
        if !matches!(intent, Intent::Save) {
            self.clear_observation_retry();
        }
        match intent {
            Intent::OpenFolder(_) | Intent::OpenSingleFile(_) => {}
            Intent::OpenFile(_) | Intent::Reload => {
                let Some(ws) = self.workspace.clone() else {
                    self.fail(crate::localization::t("native.editor.fixtureReadonly").into());
                    return;
                };
                let path = match intent {
                    Intent::OpenFile(path) => path,
                    _ => match self.opened() {
                        Some((_, relative)) => relative.to_path_buf(),
                        None => return,
                    },
                };
                self.phase = Phase::Working;
                self.status = "Reading file…".into();
                self.reading = Some(path.clone());
                let tx = self.copy_tx.clone();
                let wake = ctx.clone();
                let admission_ceiling = read_budget(&path.to_string_lossy(), &ws)
                    .max(crate::file_bench::registry::READ_ONLY_TEXT_MAX_BYTES)
                    .max(1);
                let journal = self.drafts.journal.clone();
                let owner = self.task_owner(path.to_string_lossy(), self.read_generation);
                io::submit_admitted(
                    owner,
                    "document-read",
                    0,
                    admission_ceiling,
                    IoLane::InteractiveOpen,
                    move |lease_res| {
                        let lease = match lease_res {
                            Ok(lease) => lease,
                            Err(rejection) => {
                                let error = workspace::Error::new(
                                    workspace::ErrorKind::Unsupported,
                                    rejection.to_string(),
                                );
                                let _ = tx.send(CopyCompleted::File {
                                    result: Err(error),
                                    sniffed: None,
                                });
                                wake.notify();
                                return;
                            }
                        };
                        if lease.cancelled() {
                            return;
                        }

                        // 1. Stat-first metadata probe (`RG-02`). Providers without `stat_entry`
                        // (`ErrorKind::Unsupported`) fall through to bounded read checks.
                        let stat_size = match ws.stat_entry(&path) {
                            Ok(stat) => Some(stat.size),
                            Err(err) if err.kind == workspace::ErrorKind::Unsupported => None,
                            Err(err) => {
                                drop(lease);
                                let _ = tx.send(CopyCompleted::File {
                                    result: Err(err),
                                    sniffed: None,
                                });
                                wake.notify();
                                return;
                            }
                        };

                        // 2. Format resolution + bounded head-byte content sniffing when
                        // extension/name resolves to `unknown` (`RG-01`).
                        let path_str = path.to_string_lossy().into_owned();
                        let doc_meta = crate::file_bench::registry::EditorDocument::for_workspace(
                            &path_str,
                            Some(&ws),
                        );
                        let by_name = crate::formats::resolve(Some(&path_str), None);
                        let mut sniffed: Option<&'static crate::formats::FileFormat> = None;
                        let resolved = if by_name.id == "unknown" {
                            let head = if stat_size == Some(0) {
                                Some(Vec::new())
                            } else {
                                ws.read_head(&path, crate::formats::SNIFF_HEAD_BYTES).ok()
                            };
                            let res = crate::file_bench::registry::resolve_with_head(
                                &doc_meta,
                                head.as_deref(),
                            );
                            if res.format.id != "unknown" {
                                sniffed = Some(res.format);
                            }
                            res
                        } else {
                            crate::file_bench::registry::resolve_with_format(&doc_meta, by_name)
                        };

                        let can_reveal =
                            ws.capabilities().local_actions && ws.local_root().is_some();
                        let can_preview_large = ws.capabilities().preview;
                        let manifest_budget =
                            resolved.viewer.definition.resource_policy.max_source_bytes;
                        let edit_budget = if resolved.viewer.source().reads_content() {
                            manifest_budget.min(ws.text_limit() as u64)
                        } else {
                            manifest_budget
                        };

                        // 3. Stat-first admission (`RG-02` oversized card, `RG-03` read-only large text).
                        if let Some(size_bytes) = stat_size {
                            match crate::file_bench::registry::admission::decide(
                                &resolved,
                                size_bytes,
                                Some(ws.text_limit() as u64),
                                can_preview_large,
                            ) {
                                crate::file_bench::registry::Admission::Oversized {
                                    size_bytes,
                                    limit_bytes,
                                } => {
                                    drop(lease);
                                    let _ = tx.send(CopyCompleted::Oversized {
                                        relative: path,
                                        size_bytes,
                                        limit_bytes,
                                        can_reveal_in_finder: can_reveal,
                                        sniffed,
                                    });
                                    wake.notify();
                                    return;
                                }
                                crate::file_bench::registry::Admission::ReadOnlyText {
                                    size_bytes,
                                    edit_limit_bytes,
                                } => {
                                    let completed = match ws.resource(&path) {
                                        Ok(preview) => match preview
                                            .bytes(crate::file_bench::registry::READ_ONLY_TEXT_MAX_BYTES)
                                        {
                                            Some(raw) => {
                                                let decoded = String::from_utf8(raw).unwrap_or_else(
                                                    |err| {
                                                        String::from_utf8_lossy(&err.into_bytes())
                                                            .into_owned()
                                                    },
                                                );
                                                let normalized = if decoded.contains('\r') {
                                                    decoded.replace("\r\n", "\n").replace('\r', "\n")
                                                } else {
                                                    decoded
                                                };
                                                CopyCompleted::ReadOnlyLarge {
                                                    relative: path,
                                                    text: normalized,
                                                    size_bytes,
                                                    edit_limit_bytes,
                                                    sniffed,
                                                }
                                            }
                                            None => CopyCompleted::Oversized {
                                                relative: path,
                                                size_bytes: size_bytes.max(
                                                    crate::file_bench::registry::READ_ONLY_TEXT_MAX_BYTES
                                                        + 1,
                                                ),
                                                limit_bytes:
                                                    crate::file_bench::registry::READ_ONLY_TEXT_MAX_BYTES,
                                                can_reveal_in_finder: can_reveal,
                                                sniffed,
                                            },
                                        },
                                        Err(error) => CopyCompleted::File {
                                            result: Err(error),
                                            sniffed,
                                        },
                                    };
                                    drop(lease);
                                    let _ = tx.send(completed);
                                    wake.notify();
                                    return;
                                }
                                crate::file_bench::registry::Admission::Admit => {}
                            }
                        }

                        if lease.cancelled() {
                            return;
                        }

                        let content = resolved.viewer.source().reads_content();
                        let completed = if content {
                            match ws.read(&path) {
                                Ok(doc) if doc.text.len() as u64 > edit_budget => {
                                    CopyCompleted::Oversized {
                                        relative: path,
                                        size_bytes: doc.text.len() as u64,
                                        limit_bytes: edit_budget,
                                        can_reveal_in_finder: can_reveal,
                                        sniffed,
                                    }
                                }
                                Ok(doc) => {
                                    let entry = journal.as_ref().and_then(|j| {
                                        let (ws_key, res_key) = drafts::journal_keys(&doc);
                                        j.read_entry(&ws_key, &res_key).ok().flatten()
                                    });
                                    CopyCompleted::File {
                                        result: Ok((doc, entry)),
                                        sniffed,
                                    }
                                }
                                Err(error) => CopyCompleted::File {
                                    result: Err(error),
                                    sniffed,
                                },
                            }
                        } else {
                            let result = ws.resource(&path);
                            if resolved.viewer.source() != crate::file_bench::registry::Source::None
                                && let Ok(ref preview) = result
                                && let Ok(workspace::PreviewData::Bytes { bytes, .. }) =
                                    preview.data()
                                && bytes.len() as u64 > edit_budget
                            {
                                CopyCompleted::Oversized {
                                    relative: path,
                                    size_bytes: bytes.len() as u64,
                                    limit_bytes: edit_budget,
                                    can_reveal_in_finder: can_reveal,
                                    sniffed,
                                }
                            } else {
                                CopyCompleted::Resource {
                                    relative: path,
                                    result,
                                    sniffed,
                                }
                            }
                        };
                        if lease.cancelled() {
                            return;
                        }
                        drop(lease);
                        let _ = tx.send(completed);
                        wake.notify();
                    },
                );
            }
            Intent::CloseFile => {
                self.watch = None;
                self.observation_pending = false;
                self.document = None;
                self.deferred_document = None;
                self.resource = None;
                self.read_only_large = None;
                self.oversized = None;
                self.sniffed_format = None;
                self.dirty = false;
                self.revision = 0;
                self.phase = Phase::Idle;
                self.session = None;
                self.save_error = None;
                self.save_error_kind = None;
                self.local_overwrite_notice = None;
                self.recovered_draft_notice = None;
                self.drafts.reset();
                self.show_document();
                self.status = "Select a text file".into();
            }
            Intent::Quit => {
                self.flush_unflushable_draft();
                self.allow_quit = true;
                self.phase = Phase::Idle;
            }
            Intent::Save => {
                self.phase = Phase::Idle;
                self.thaw();
            }
            Intent::PrepareOperation => {
                self.watch = None;
                self.read_generation += 1;
                self.observation_pending = false;
                self.phase = Phase::Prepared;
            }
        }
    }

    fn apply_opened_document(&mut self, doc: Document, entry: Option<DraftEntry>, ctx: &Wake) {
        let had_journal_entry = entry.is_some();
        let plan = drafts::plan_recovery(&doc, entry);
        let hosted = self
            .workspace
            .as_ref()
            .is_some_and(|ws| ws.local_root().is_none());

        self.resource = None;
        self.read_only_large = None;
        self.oversized = None;
        self.session = None;
        self.deferred_document = None;
        self.save_error = None;
        self.save_error_kind = None;
        self.local_overwrite_notice = None;
        self.recovered_draft_notice = None;
        self.phase = Phase::Idle;
        self.error = None;
        self.drafts.has_entry_on_disk = had_journal_entry;

        match plan {
            RecoveryPlan::None => {
                self.document = Some(doc);
                self.dirty = false;
                self.revision = 0;
                self.ensure_session(ctx);
                self.drafts.has_entry_on_disk = had_journal_entry;
                self.status = "Opened".into();
                self.show_document();
            }
            RecoveryPlan::AlreadyConverged => {
                self.remove_draft_entry(&doc);
                self.document = Some(doc);
                self.dirty = false;
                self.revision = 0;
                self.ensure_session(ctx);
                self.drafts.has_entry_on_disk = had_journal_entry;
                self.status = "Opened".into();
                self.show_document();
            }
            RecoveryPlan::RestoreMatchingBaseline { draft_text, .. } => {
                let baseline_text = doc.text.clone();
                let mut shown_doc = doc;
                shown_doc.text = draft_text.clone();
                let doc_id = shown_doc.id.clone();
                self.document = Some(shown_doc);
                self.revision = 1;
                self.dirty = true;
                self.ensure_session(ctx);
                self.drafts.has_entry_on_disk = had_journal_entry;
                if let Some(session) = &mut self.session {
                    // Reset session baseline to authoritative storage `baseline_text`
                    // while staging `draft_text` as unsaved working copy!
                    let mut restored =
                        DocumentEditingSession::new(doc_id.clone(), baseline_text.as_str(), 1);
                    restored.cloud = hosted;
                    restored.local_edit(1, true);
                    restored.needs_snapshot = false;
                    restored.record_live_buffer(1, Buffer::new(draft_text));
                    *session = restored;
                }
                self.sync_state();
                self.notice_serial += 1;
                self.recovered_draft_notice = Some(self.notice_serial);
                self.status = "Opened".into();
                self.show_document();
                self.outgoing.push(HostMessage::Saved {
                    id: doc_id,
                    revision: 0,
                    text: baseline_text,
                });
            }
            RecoveryPlan::StorageDiverged { draft_text, .. } => {
                if hosted {
                    // `DP-05` / `DP-11`: hosted storage moved while closed -> enter
                    // 4-exit conflict with `ours = draft_text`, `theirs = doc.text`.
                    let remote_doc = doc.clone();
                    let remote_text = doc.text.clone();
                    let mut shown_doc = doc;
                    shown_doc.text = draft_text.clone();
                    let doc_id = shown_doc.id.clone();
                    self.deferred_document = Some(remote_doc);
                    self.document = Some(shown_doc);
                    self.revision = 1;
                    self.dirty = true;
                    self.ensure_session(ctx);
                    self.drafts.has_entry_on_disk = had_journal_entry;
                    if let Some(session) = &mut self.session {
                        let mut conflicted =
                            DocumentEditingSession::new(doc_id, remote_text.as_str(), 1);
                        conflicted.cloud = true;
                        conflicted.enter_conflict(
                            remote_text.as_str(),
                            draft_text.as_str(),
                            remote_text.as_str(),
                            None,
                        );
                        *session = conflicted;
                    }
                    self.sync_state();
                    self.notice_serial += 1;
                    self.recovered_draft_notice = Some(self.notice_serial);
                    self.error =
                        Some(crate::localization::t("editor.session.cloudConflict").into());
                    self.status = "Opened".into();
                    self.start_watch(ctx);
                    self.show_document();
                } else {
                    // `DP-04` / `DP-11`: local disk moved while closed -> disk wins,
                    // seed undo step with `draft_text` and show neutral undo notice!
                    let doc_id = doc.id.clone();
                    self.remove_draft_entry(&doc);
                    self.document = Some(doc);
                    self.dirty = false;
                    self.revision = 1;
                    self.ensure_session(ctx);
                    self.drafts.has_entry_on_disk = had_journal_entry;
                    self.notice_serial += 1;
                    self.local_overwrite_notice = Some(self.notice_serial);
                    self.status = "Opened".into();
                    self.show_document();
                    self.outgoing.push(HostMessage::ExternalUndoSeed {
                        id: doc_id,
                        previous_text: draft_text,
                    });
                }
            }
        }
    }

    fn apply_adopted_storage(
        &mut self,
        mut remote_doc: Document,
        merged: Buffer,
        had_local_unmerged: bool,
        overwrote_local_overlap: bool,
        now: Instant,
        ctx: &Wake,
    ) {
        let storage_baseline = remote_doc.text.clone();
        remote_doc.text = merged.as_str().to_owned();
        if !had_local_unmerged {
            self.remove_draft_entry(&remote_doc);
            self.auto_save.cancel();
        }
        self.document = Some(remote_doc);
        self.deferred_document = None;
        self.error = None;
        self.save_error = None;
        self.save_error_kind = None;
        if overwrote_local_overlap {
            self.notice_serial += 1;
            self.local_overwrite_notice = Some(self.notice_serial);
        }
        self.sync_state();
        let baseline_override = had_local_unmerged.then_some(storage_baseline);
        self.show_storage_update(baseline_override);

        if had_local_unmerged {
            if matches!(self.phase, Phase::Draining { .. }) {
                if let Some(s) = &mut self.session {
                    let rev = s.revision;
                    s.enqueue(Snapshot {
                        revision: rev,
                        text: merged,
                    });
                }
            } else {
                self.auto_save.schedule(now);
                self.schedule_deadlines(ctx, now);
            }
        }
    }

    fn remove_draft_entry(&mut self, doc: &Document) {
        if let Some((journal, ws_key, res_key)) = self.drafts.take_removal(doc) {
            let _ = journal.remove_entry(&ws_key, &res_key);
        }
    }

    fn dispatch_due_draft(&mut self, now: Instant, ctx: &Wake) {
        let (Some(doc), Some(session)) = (&self.document, &mut self.session) else {
            return;
        };
        if drafts::classify_unflushable(session).is_some()
            && session.has_unsnapshotted_edits()
            && self.autosave_request.is_none()
            && matches!(self.phase, Phase::Idle)
        {
            // Request an up-to-date snapshot from the host before persisting.
            self.serial += 1;
            self.autosave_request = Some((self.serial, session.epoch, now));
            self.outgoing.push(HostMessage::Snapshot {
                request: self.serial,
                freeze: false,
            });
            ctx.after(SNAPSHOT_TIMEOUT);
        }
        let Some(session_ref) = self.session.as_ref() else {
            return;
        };
        if let Some((journal, entry)) = self.drafts.take_due_entry(doc, session_ref, now, false) {
            let lock = (self.task_scope.clone(), entry.resource_key.clone());
            self.drafts.inflight += 1;
            let tx = self.copy_tx.clone();
            let wake = ctx.clone();
            io::submit_serialized(Some(lock), IoLane::Journal, move || {
                let _ = journal.write_entry(&entry);
                let _ = tx.send(CopyCompleted::DraftPersisted);
                wake.notify();
            });
        }
    }

    fn request_autosave_snapshot(&mut self, now: Instant, ctx: &Wake) {
        if let Some(s) = &mut self.session {
            self.serial += 1;
            self.autosave_request = Some((self.serial, s.epoch, now));
            s.needs_snapshot = false;
            self.outgoing.push(HostMessage::Snapshot {
                request: self.serial,
                freeze: false,
            });
            ctx.after(SNAPSHOT_TIMEOUT);
        }
    }

    /// Registers ONLY real upcoming deadlines on `ctx` (`DP-42`) — never a
    /// periodic `100ms` wakeup ticker.
    pub(crate) fn schedule_deadlines(&self, ctx: &Wake, now: Instant) {
        if self.allow_quit {
            return;
        }
        if let Phase::Snapshot { since, .. } = &self.phase {
            let elapsed = now.saturating_duration_since(*since);
            ctx.after(SNAPSHOT_TIMEOUT.saturating_sub(elapsed));
        }
        if let Some((_, _, since)) = self.autosave_request {
            let elapsed = now.saturating_duration_since(since);
            ctx.after(SNAPSHOT_TIMEOUT.saturating_sub(elapsed));
        }
        if !self.save_announced
            && self.session.as_ref().is_some_and(|s| s.has_active_write())
            && let Some(since) = self.saving_since
        {
            let elapsed = now.saturating_duration_since(since);
            ctx.after(auto_save::SLOW_SAVE.saturating_sub(elapsed));
        }
        if let Some(delay) = self.auto_save.delay(now) {
            ctx.after(delay);
        }
        if let Some(retry_at) = self.observation_retry {
            ctx.after(retry_at.saturating_duration_since(now));
        }
        if let Some(retry_at) = self.watch_retry {
            ctx.after(retry_at.saturating_duration_since(now));
        }
        if let Some(delay) = self.drafts.delay(now) {
            ctx.after(delay);
        }
    }

    pub fn notice_state_key(
        &self,
    ) -> (bool, Option<u64>, Option<u64>, Option<workspace::ErrorKind>) {
        (
            self.cloud_conflict(),
            self.local_overwrite_notice,
            self.recovered_draft_notice,
            self.save_error_kind,
        )
    }

    pub fn status_key(
        &self,
    ) -> (
        Option<String>,
        u64,
        bool,
        bool,
        String,
        Option<String>,
        SaveStatus,
    ) {
        (
            self.opened().map(|(id, _)| id.to_owned()),
            self.revision,
            self.dirty,
            self.busy(),
            self.status.clone(),
            self.error.clone(),
            self.save_status(),
        )
    }

    pub fn presentation_key(&self) -> PresentationKey {
        let identity = self
            .document
            .as_ref()
            .map(|d| (d.id.clone(), blake3::hash(d.text.as_bytes())))
            .or_else(|| {
                self.read_only_large.as_ref().map(|ro| {
                    (
                        ro.id.clone(),
                        blake3::hash(ro.relative.as_os_str().as_encoded_bytes()),
                    )
                })
            })
            .or_else(|| {
                self.resource.as_ref().map(|r| {
                    (
                        r.id.clone(),
                        blake3::hash(r.relative.as_os_str().as_encoded_bytes()),
                    )
                })
            })
            .or_else(|| {
                self.oversized.as_ref().map(|o| {
                    (
                        o.id.clone(),
                        blake3::hash(o.relative.as_os_str().as_encoded_bytes()),
                    )
                })
            });
        (
            identity,
            self.revision,
            self.dirty,
            self.busy(),
            self.status.clone(),
            self.error.clone(),
            self.save_status(),
        )
    }

    fn consume_watch(&mut self, ctx: &Wake) {
        if let Some(event) = self.watch.as_ref().and_then(workspace::Subscription::next) {
            match event {
                workspace::ports::WatchEvent::Invalidated => self.revalidate(),
                workspace::ports::WatchEvent::Changed(paths) => {
                    self.watch_failures = 0;
                    if self.opened().is_some_and(|(_, current)| {
                        paths.iter().any(|p| current.starts_with(p.as_path()))
                    }) {
                        self.revalidate();
                    }
                }
                workspace::ports::WatchEvent::Failed(error) => self.watch_failed(&error, ctx),
            }
        }
    }

    pub(super) fn poll_copy(&mut self, ctx: &Wake, now: Instant) {
        self.poll_copy_with(ctx, now, |_, _, _| {});
    }

    pub(super) fn poll_copy_with<F>(&mut self, ctx: &Wake, now: Instant, mut open_folder: F)
    where
        F: FnMut(&mut Self, Intent, &Wake),
    {
        if self.abandoned.load(Ordering::Acquire) {
            return;
        }
        if self
            .saving_since
            .is_some_and(|at| now.saturating_duration_since(at) >= auto_save::SLOW_SAVE)
        {
            self.save_announced = true;
        }
        self.ensure_session(ctx);
        self.consume_watch(ctx);
        if matches!(
            &self.phase,
            Phase::Snapshot { since, .. } if now.saturating_duration_since(*since) >= SNAPSHOT_TIMEOUT
        ) {
            self.fail(crate::localization::t("native.editor.noAck").into());
        }
        if self
            .autosave_request
            .is_some_and(|(_, _, since)| now.saturating_duration_since(since) >= SNAPSHOT_TIMEOUT)
        {
            self.fail(crate::localization::t("native.editor.noSaveSnapshot").into());
            if let Some(s) = &mut self.session {
                s.needs_snapshot = false;
            }
        }

        while let Ok(message) = self.copy_rx.try_recv() {
            match message {
                CopyCompleted::File {
                    result: Ok((doc, entry)),
                    sniffed,
                } => {
                    self.read_error = None;
                    self.sniffed_format = sniffed;
                    self.apply_opened_document(doc, entry, ctx);
                }
                CopyCompleted::File {
                    result: Err(error), ..
                }
                | CopyCompleted::Resource {
                    result: Err(error), ..
                } => {
                    if error.kind == workspace::ErrorKind::StaleLease {
                        self.lease_refused = self.reading.take();
                    }
                    self.read_error = Some(error.kind);
                    self.fail(error.to_string());
                }
                CopyCompleted::Resource {
                    relative,
                    result: Ok(preview),
                    sniffed,
                } => {
                    self.read_error = None;
                    self.document = None;
                    self.deferred_document = None;
                    self.read_only_large = None;
                    self.oversized = None;
                    self.sniffed_format = sniffed;
                    self.resource = Some(Resource {
                        id: uuid::Uuid::new_v4().to_string(),
                        relative,
                        preview,
                    });
                    self.watch = None;
                    self.resource_observing = None;
                    self.session = None;
                    self.dirty = false;
                    self.revision = 0;
                    self.phase = Phase::Idle;
                    self.error = None;
                    self.save_error = None;
                    self.save_error_kind = None;
                    self.local_overwrite_notice = None;
                    self.recovered_draft_notice = None;
                    self.drafts.reset();
                    self.status = "Opened".into();
                    self.start_watch(ctx);
                    self.show_document();
                }
                CopyCompleted::ReadOnlyLarge {
                    relative,
                    text,
                    size_bytes,
                    edit_limit_bytes,
                    sniffed,
                } => {
                    self.document = None;
                    self.deferred_document = None;
                    self.resource = None;
                    self.oversized = None;
                    self.sniffed_format = sniffed;
                    self.read_only_large = Some(ReadOnlyLargeText {
                        id: uuid::Uuid::new_v4().to_string(),
                        relative,
                        text,
                        size_bytes,
                        edit_limit_bytes,
                    });
                    self.watch = None;
                    self.session = None;
                    self.dirty = false;
                    self.revision = 0;
                    self.phase = Phase::Idle;
                    self.error = None;
                    self.save_error = None;
                    self.save_error_kind = None;
                    self.local_overwrite_notice = None;
                    self.recovered_draft_notice = None;
                    self.drafts.reset();
                    self.status = "Opened".into();
                    self.show_document();
                }
                CopyCompleted::Oversized {
                    relative,
                    size_bytes,
                    limit_bytes,
                    can_reveal_in_finder,
                    sniffed,
                } => {
                    self.document = None;
                    self.deferred_document = None;
                    self.resource = None;
                    self.read_only_large = None;
                    self.sniffed_format = sniffed;
                    self.oversized = Some(OversizedFile {
                        id: uuid::Uuid::new_v4().to_string(),
                        relative,
                        size_bytes,
                        limit_bytes,
                        can_reveal_in_finder,
                    });
                    self.watch = None;
                    self.session = None;
                    self.dirty = false;
                    self.revision = 0;
                    self.phase = Phase::Idle;
                    self.error = None;
                    self.save_error = None;
                    self.save_error_kind = None;
                    self.local_overwrite_notice = None;
                    self.recovered_draft_notice = None;
                    self.drafts.reset();
                    self.status = "Opened".into();
                    self.show_document();
                }
                CopyCompleted::Save {
                    id,
                    sequence,
                    result,
                } => {
                    if !self.session.as_ref().is_some_and(|s| s.id == id) {
                        continue;
                    }
                    self.read_generation += 1;
                    let typed_outcome = match &result {
                        Ok(out) if out.updated => Ok(SessionWriteOutcome::Conflict {
                            remote_text: Buffer::new(out.document.text.clone()),
                            remote_revision: None,
                        }),
                        Ok(out) => Ok(SessionWriteOutcome::Written {
                            text: Buffer::new(out.document.text.clone()),
                            revision: None,
                        }),
                        Err(err) => Err(SessionError::new(err.kind, err.to_string())),
                    };
                    let completion = self
                        .session
                        .as_mut()
                        .unwrap()
                        .complete(sequence, typed_outcome);
                    match completion {
                        Completion::Saved => {
                            let saved_doc = result.unwrap().document;
                            self.remove_draft_entry(&saved_doc);
                            self.document = Some(saved_doc);
                            self.saves += 1;
                            self.deferred_document = None;
                            self.error = None;
                            self.save_error = None;
                            self.save_error_kind = None;
                            self.saved_at = self.save_announced.then_some(now);
                            self.saving_since = None;
                            self.status = "Saved".into();
                        }
                        Completion::Adopted {
                            text,
                            had_local_unmerged,
                            overwrote_local_overlap,
                        } => {
                            let remote_doc = result.unwrap().document;
                            self.apply_adopted_storage(
                                remote_doc,
                                text,
                                had_local_unmerged,
                                overwrote_local_overlap,
                                now,
                                ctx,
                            );
                        }
                        Completion::Failed(error) => {
                            self.saving_since = None;
                            self.save_error_kind = Some(error.kind);
                            self.save_error = Some(error.message);
                            self.drafts.sync_schedule(
                                self.document.as_ref(),
                                self.session.as_ref(),
                                now,
                            );
                        }
                        Completion::Deferred(_) => {
                            self.retire_conflict_snapshot();
                            self.saving_since = None;
                            self.deferred_document = result.ok().map(|r| r.document);
                            self.save_error = None;
                            self.save_error_kind = None;
                            self.error =
                                Some(crate::localization::t("editor.session.cloudConflict").into());
                            self.drafts.sync_schedule(
                                self.document.as_ref(),
                                self.session.as_ref(),
                                now,
                            );
                        }
                        Completion::Retired => {}
                    }
                }
                CopyCompleted::ObservationDeferred { id, generation } => {
                    if self.observing.as_ref() != Some(&(id.clone(), generation)) {
                        continue;
                    }
                    self.observing = None;
                    let current = self.session.as_ref().is_some_and(|s| s.id == id);
                    if current {
                        if generation != self.read_generation || !matches!(self.phase, Phase::Idle)
                        {
                            self.observation_pending = true;
                        } else {
                            let delay = OBSERVATION_RETRIES[0];
                            self.observation_retry = Some(now + delay);
                            ctx.after(delay);
                        }
                    }
                }
                CopyCompleted::Observed {
                    id,
                    generation,
                    result,
                } => {
                    // A retired provider/read cannot clear the newer read's
                    // ownership, even when the retained document id is equal.
                    if self.observing.as_ref() != Some(&(id.clone(), generation)) {
                        continue;
                    }
                    self.observing = None;
                    let current = self.session.as_ref().is_some_and(|s| s.id == id);
                    if generation != self.read_generation
                        || !matches!(self.phase, Phase::Idle)
                        || !current
                    {
                        self.observation_pending |= current;
                        continue;
                    }
                    let result = match result {
                        // Lost in transit: the text stays and it reads again,
                        // soon at first, then every 30 seconds while it is open.
                        Err(error)
                            if error.kind == workspace::ErrorKind::Io
                                || error.detail
                                    == crate::localization::t(
                                        "native.workspace.changedWhileReading",
                                    ) =>
                        {
                            let delay = OBSERVATION_RETRIES
                                .get(self.observation_failures)
                                .copied()
                                .unwrap_or(OBSERVATION_QUIET_RETRY);
                            if self.observation_failures == OBSERVATION_RETRIES.len() {
                                crate::platform::diagnostics::warn(
                                    "[cloud-recovery] document re-read keeps failing",
                                    serde_json::json!({ "detail": error.detail }),
                                );
                            }
                            self.observation_failures += 1;
                            self.observation_retry = Some(now + delay);
                            ctx.after(delay);
                            continue;
                        }
                        result => {
                            self.observation_failures = 0;
                            self.observation_retry = None;
                            result
                        }
                    };
                    match result {
                        Ok(doc) => {
                            let obs = self
                                .session
                                .as_mut()
                                .unwrap()
                                .observe_with_revision(Buffer::new(doc.text.clone()), None);
                            match obs {
                                StorageObservation::OwnWrite => {}
                                StorageObservation::Baseline => {
                                    self.document = Some(doc);
                                }
                                StorageObservation::Adopted {
                                    text,
                                    had_local_unmerged,
                                    overwrote_local_overlap,
                                } => {
                                    self.apply_adopted_storage(
                                        doc,
                                        text,
                                        had_local_unmerged,
                                        overwrote_local_overlap,
                                        now,
                                        ctx,
                                    );
                                }
                                StorageObservation::Deferred(_) => {
                                    self.retire_conflict_snapshot();
                                    self.deferred_document = Some(doc);
                                    self.error = Some(
                                        crate::localization::t("editor.session.cloudConflict")
                                            .into(),
                                    );
                                    self.drafts.sync_schedule(
                                        self.document.as_ref(),
                                        self.session.as_ref(),
                                        now,
                                    );
                                }
                            }
                        }
                        Err(error) => {
                            self.background_failed("observation", error);
                        }
                    }
                }
                CopyCompleted::Rebound {
                    id,
                    generation,
                    result,
                } => {
                    if generation != self.read_generation
                        || !self.session.as_ref().is_some_and(|s| s.id == id)
                    {
                        continue;
                    }
                    match result {
                        Ok(doc) => {
                            let obs = self
                                .session
                                .as_mut()
                                .unwrap()
                                .observe_with_revision(Buffer::new(doc.text.clone()), None);
                            match obs {
                                StorageObservation::Deferred(_) => {
                                    self.retire_conflict_snapshot();
                                    self.deferred_document = Some(doc);
                                    self.error = Some(
                                        crate::localization::t("editor.session.cloudConflict")
                                            .into(),
                                    );
                                    self.drafts.sync_schedule(
                                        self.document.as_ref(),
                                        self.session.as_ref(),
                                        now,
                                    );
                                }
                                StorageObservation::Adopted {
                                    text,
                                    had_local_unmerged,
                                    overwrote_local_overlap,
                                } => {
                                    self.apply_adopted_storage(
                                        doc,
                                        text,
                                        had_local_unmerged,
                                        overwrote_local_overlap,
                                        now,
                                        ctx,
                                    );
                                    self.start_watch(ctx);
                                }
                                StorageObservation::OwnWrite | StorageObservation::Baseline => {
                                    self.document = Some(doc);
                                    self.start_watch(ctx);
                                }
                            }
                        }
                        // The new lease reads it again like any change.
                        Err(error) => {
                            if self.background_failed("rebind", error) {
                                self.revalidate();
                                self.start_watch(ctx);
                            }
                        }
                    }
                }
                CopyCompleted::ResourceRebound {
                    id,
                    generation,
                    relative,
                    result,
                } => {
                    if generation == self.read_generation
                        && self
                            .resource
                            .as_ref()
                            .is_some_and(|r| r.id == id && r.relative == relative)
                    {
                        match result {
                            Ok(preview) => {
                                self.rebind_resource(relative, preview);
                                self.error = None;
                                self.start_watch(ctx);
                                self.revalidate();
                            }
                            Err(error) => {
                                if self.background_failed("resource rebind", error) {
                                    self.revalidate();
                                    self.start_watch(ctx);
                                }
                            }
                        }
                    }
                }
                CopyCompleted::ResourceObserved {
                    id,
                    generation,
                    result,
                } => {
                    if self.resource_observing.as_ref() != Some(&(id.clone(), generation)) {
                        continue;
                    }
                    self.resource_observing = None;
                    let current = self.resource.as_ref().is_some_and(|r| r.id == id);
                    if !current {
                        continue;
                    }
                    if generation != self.read_generation || !matches!(self.phase, Phase::Idle) {
                        self.observation_pending = true;
                        continue;
                    }
                    match result {
                        Ok(preview) => {
                            let path = self.resource.as_ref().unwrap().relative.clone();
                            self.rebind_resource(path, preview);
                            self.error = None;
                            self.observation_failures = 0;
                        }
                        // The committed preview stays; it refreshes again on
                        // its own, as a document's re-read does.
                        Err(error) => {
                            if self.background_failed("resource observation", error) {
                                let delay = OBSERVATION_RETRIES
                                    .get(self.observation_failures)
                                    .copied()
                                    .unwrap_or(OBSERVATION_QUIET_RETRY);
                                self.observation_failures += 1;
                                self.observation_retry = Some(now + delay);
                                ctx.after(delay);
                            }
                        }
                    }
                }
                CopyCompleted::ConflictCopy { id, result } => {
                    if !self.session.as_ref().is_some_and(|s| s.id == id) {
                        continue;
                    }
                    match result {
                        Ok(created) => {
                            self.conflict_copy_created = Some(created);
                            self.reload_cloud_baseline();
                        }
                        Err(error) => {
                            self.save_error_kind = Some(error.kind);
                            self.save_error = Some(error.to_string());
                        }
                    }
                }
                CopyCompleted::DraftPersisted => {
                    self.drafts.inflight = self.drafts.inflight.saturating_sub(1);
                }
            }
        }

        if self.observation_retry.is_some_and(|at| now >= at) {
            self.observation_retry = None;
            self.observation_pending = true;
        }
        if self.watch_retry.is_some_and(|at| now >= at) {
            self.watch_retry = None;
            if self.watch.is_none() {
                self.revalidate();
                self.start_watch(ctx);
            }
        }
        self.pump_with(ctx, &mut open_folder);
        if self.allow_quit {
            self.watch = None;
        }
        if matches!(self.phase, Phase::Idle) {
            if self.autosave_request.is_none()
                && self.session.as_ref().is_some_and(|s| s.needs_snapshot)
                && (self.auto_save.delay(now).is_none() || self.auto_save.take_due(now))
            {
                self.request_autosave_snapshot(now, ctx);
            }
            if self.resource_observing.is_none()
                && self.observation_pending
                && let (Some(ws), Some(resource)) = (&self.workspace, &self.resource)
            {
                let ws = ws.clone();
                let resource = resource.clone();
                let generation = self.read_generation;
                self.resource_observing = Some((resource.id.clone(), generation));
                self.observation_pending = false;
                let owner = self.task_owner(resource.relative.to_string_lossy(), generation);
                let tx = self.copy_tx.clone();
                let wake = ctx.clone();
                io::submit_admitted(
                    owner,
                    "resource-observe",
                    0,
                    1,
                    IoLane::Observation,
                    move |admission| {
                        let result = match admission {
                            Ok(lease) if !lease.cancelled() => ws.resource(&resource.relative),
                            _ => Err(workspace::Error::new(
                                workspace::ErrorKind::Io,
                                "Resource observation was cancelled",
                            )),
                        };
                        let _ = tx.send(CopyCompleted::ResourceObserved {
                            id: resource.id,
                            generation,
                            result,
                        });
                        wake.notify();
                    },
                );
            }
            if self.observing.is_none()
                && self.observation_pending
                && let (Some(ws), Some(doc)) = (&self.workspace, &self.document)
            {
                let (ws, doc, tx, wake, generation) = (
                    ws.clone(),
                    doc.clone(),
                    self.copy_tx.clone(),
                    ctx.clone(),
                    self.read_generation,
                );
                let doc_id = doc.id.clone();
                let budget = read_budget(&doc.relative.to_string_lossy(), &ws);
                let owner = self.task_owner(doc.relative.to_string_lossy(), generation);
                self.observing = Some((doc_id.clone(), generation));
                self.observation_pending = false;
                // `DP-41`: background observations run on the `Observation`
                // (`Priority::Background`) lane of the bounded I/O pool.
                io::submit_admitted(
                    owner,
                    "document-observe",
                    0,
                    budget,
                    IoLane::Observation,
                    move |lease_res| {
                        let Ok(lease) = lease_res else {
                            let _ = tx.send(CopyCompleted::ObservationDeferred {
                                id: doc_id,
                                generation,
                            });
                            wake.notify();
                            return;
                        };
                        if lease.cancelled() {
                            drop(lease);
                            let _ = tx.send(CopyCompleted::ObservationDeferred {
                                id: doc_id,
                                generation,
                            });
                            wake.notify();
                            return;
                        }
                        // A copy kept from an earlier lease of the same storage
                        // (its rebind read was superseded) reads afresh here.
                        let result = match ws.observe(&doc) {
                            Err(error) if error.kind == workspace::ErrorKind::ForeignResource => {
                                ws.adopt(&doc)
                            }
                            result => result,
                        };
                        drop(lease);
                        let _ = tx.send(CopyCompleted::Observed {
                            id: doc_id,
                            generation,
                            result,
                        });
                        wake.notify();
                    },
                );
            }
        }
        self.dispatch_due_draft(now, ctx);
        self.schedule_deadlines(ctx, now);
    }
}
