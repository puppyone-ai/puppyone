//! Mobile working copies. A preview never grants a write. An edit retains the
//! actual document (including its opaque revision) and the lease that read it.
use crate::{
    FileContent, MachineTarget, Mobile, MobileError, Shared, SharedFolder, blocking, files,
};
pub use po_client::application::workspace::editor::FileEditorKind;
use po_client::application::workspace::editor::MobileEditor;
use po_client::cloud_access::account::model::Binding;
use po_client::{
    application::workspace::{Document, Workspace},
    server_access::protocol::Capability,
};
use po_contracts::formats;
use sha2::{Digest, Sha256};
mod watch;
use std::{
    path::Path,
    sync::{Arc, Mutex, Weak},
};
pub use watch::MobileFileWatch;

#[uniffi::remote(Enum)]
pub enum FileEditorKind {
    Preview,
    Markdown,
    Csv,
    Tsv,
    Text,
}

#[derive(uniffi::Record)]
pub struct MobileFilePreview {
    pub content: FileContent,
    pub editor: FileEditorKind,
    /// Maximum normalized UTF-8 size, independent of write authorization.
    pub max_bytes: u64,
    pub read_only_reason: Option<String>,
}

#[derive(uniffi::Enum, Debug)]
pub enum FileSaveResult {
    Saved { text: String },
    Conflict { current: String },
}

fn failed(reason: impl ToString) -> MobileError {
    MobileError::Failed {
        reason: reason.to_string(),
    }
}

// A personal preview uses a deliberately read-only transport. Whether a
// separate edit can be offered comes from the current folder grant. Check
// that after the potentially blocking read, never upgrade the preview lease.
fn preview(
    ws: &Workspace,
    path: &str,
    writable: impl FnOnce() -> bool,
) -> Result<MobileFilePreview, MobileError> {
    let policy = ws.mobile_editor(path);
    let editor = policy.kind();
    let max_bytes = policy.max_bytes() as u64;
    if editor == FileEditorKind::Preview {
        return Ok(MobileFilePreview {
            content: files::read_workspace(ws, path)?,
            editor,
            max_bytes,
            read_only_reason: Some("Preview only for this file type.".into()),
        });
    }
    let doc = ws.read(Path::new(path)).map_err(failed)?;
    let format = formats::of(path.rsplit('/').next().unwrap_or(path));
    Ok(MobileFilePreview {
        editor,
        max_bytes,
        read_only_reason: policy.read_only_reason(&doc, writable()).map(str::to_owned),
        content: FileContent::Text {
            text: doc.text,
            language: format.monaco_language.clone(),
            kind: format.semantic_kind().to_owned(),
        },
    })
}

enum Origin {
    Personal(Arc<SharedFolder>),
    Cloud(Weak<Shared>, Binding, MachineTarget),
}

impl Origin {
    // Keep the existing FilesState recovery path. Only the failed lease is
    // closed, so a late failure cannot tear down its replacement.
    fn problem(&self, ws: &Workspace, error: impl std::fmt::Display) -> MobileError {
        if let Self::Cloud(owner, _, target) = self
            && let Some(shared) = owner.upgrade()
        {
            return files::failed(&shared, target, ws, error);
        }
        failed(error)
    }

    fn check(&self, ws: &Arc<Workspace>, write: bool) -> Result<(), MobileError> {
        match self {
            Self::Personal(folder) => {
                folder.current(Capability::Read)?;
                if write {
                    folder.current(Capability::Write)?;
                }
            }
            Self::Cloud(owner, account, target) => {
                let stale = || failed("Reopen this computer’s files.");
                let shared = owner.upgrade().ok_or_else(stale)?;
                if shared.broker.signed_in_binding().as_ref() != Some(account)
                    || !files::workspace_handle(&shared, target)
                        .is_some_and(|w| Arc::ptr_eq(&w, ws))
                {
                    return Err(stale());
                }
            }
        }
        if ws.lost() || (write && !ws.capabilities().write) {
            return Err(self.problem(ws, "This file is no longer writable."));
        }
        Ok(())
    }
}

#[derive(uniffi::Object)]
pub struct MobileFileEdit {
    origin: Origin,
    ws: Arc<Workspace>,
    policy: MobileEditor,
    // A conflict or an indeterminate result consumes the old write authority.
    document: Mutex<Option<Document>>,
}

#[derive(uniffi::Record)]
pub struct OpenFileEdit {
    pub handle: Arc<MobileFileEdit>,
    pub max_bytes: u64,
    pub text: String,
}

fn open(origin: Origin, ws: Arc<Workspace>, path: &str) -> Result<OpenFileEdit, MobileError> {
    let policy = ws.mobile_editor(path);
    if policy.kind() == FileEditorKind::Preview {
        return Err(failed("Preview only."));
    }
    origin.check(&ws, true)?;
    let doc = ws
        .read(Path::new(path))
        .map_err(|e| origin.problem(&ws, e))?;
    origin.check(&ws, true)?;
    if let Some(reason) = policy.read_only_reason(&doc, ws.capabilities().write) {
        return Err(failed(reason));
    }
    Ok(OpenFileEdit {
        max_bytes: policy.max_bytes() as u64,
        text: doc.text.clone(),
        handle: Arc::new(MobileFileEdit {
            origin,
            ws,
            policy,
            document: Mutex::new(Some(doc)),
        }),
    })
}

impl MobileFileEdit {
    fn submit(&self, base: &str, text: String) -> Result<FileSaveResult, MobileError> {
        let mut slot = self
            .document
            .try_lock()
            .map_err(|_| failed("Already saving."))?;
        let doc = slot
            .as_ref()
            .ok_or_else(|| failed("Check the file before trying again."))?;
        self.origin.check(&self.ws, true)?;
        if doc.text != base {
            return Err(failed("The edit is out of date."));
        }
        if text == base {
            return Ok(FileSaveResult::Saved { text });
        }
        if !self.policy.accepts(&text) {
            return Err(failed(
                "This edit exceeds the file limits or contains invalid characters.",
            ));
        }
        let doc = slot.take().unwrap();
        let outcome = self
            .ws
            .save(&doc, &text)
            .map_err(|e| self.origin.problem(&self.ws, e))?;
        self.origin.check(&self.ws, true)?;
        if outcome.updated {
            return Ok(FileSaveResult::Conflict {
                current: outcome.document.text,
            });
        }
        let text = outcome.document.text.clone();
        *slot = Some(outcome.document);
        Ok(FileSaveResult::Saved { text })
    }
}

#[uniffi::export]
impl MobileFileEdit {
    pub async fn save(
        self: Arc<Self>,
        base: String,
        text: String,
    ) -> Result<FileSaveResult, MobileError> {
        blocking(move || self.submit(&base, text)).await
    }
}

#[uniffi::export]
impl SharedFolder {
    pub async fn file_preview(
        self: Arc<Self>,
        path: String,
    ) -> Result<MobileFilePreview, MobileError> {
        blocking(move || {
            let ws = self.file_workspace(false)?;
            let value = preview(&ws, &path, || self.current(Capability::Write).is_ok())?;
            self.current(Capability::Read)?;
            Ok(value)
        })
        .await
    }

    pub async fn edit_file(self: Arc<Self>, path: String) -> Result<OpenFileEdit, MobileError> {
        blocking(move || {
            let ws = self.file_workspace(true)?;
            open(Origin::Personal(self), ws, &path)
        })
        .await
    }
}

fn cloud(
    shared: &Arc<Shared>,
    target: MachineTarget,
) -> Result<(Origin, Arc<Workspace>), MobileError> {
    let account = shared
        .broker
        .signed_in_binding()
        .ok_or_else(|| failed("Signed out."))?;
    let ws = files::workspace_handle(shared, &target)
        .ok_or_else(|| failed("Reopen this computer’s files."))?;
    Ok((Origin::Cloud(Arc::downgrade(shared), account, target), ws))
}

#[uniffi::export]
impl Mobile {
    pub fn file_account_scope(&self) -> Option<String> {
        let binding = self.shared.broker.signed_in_binding()?;
        Some(hex::encode(Sha256::digest(format!(
            "{}\0{}",
            binding.environment.api(),
            binding.user
        ))))
    }

    pub async fn file_preview(
        &self,
        target: MachineTarget,
        path: String,
    ) -> Result<MobileFilePreview, MobileError> {
        let shared = self.shared.clone();
        blocking(move || {
            let (origin, ws) = cloud(&shared, target.clone())?;
            origin.check(&ws, false)?;
            let value = preview(&ws, &path, || ws.capabilities().write)
                .map_err(|e| files::failed(&shared, &target, &ws, e))?;
            origin.check(&ws, false)?;
            Ok(value)
        })
        .await
    }

    pub async fn edit_file(
        &self,
        target: MachineTarget,
        path: String,
    ) -> Result<OpenFileEdit, MobileError> {
        let shared = self.shared.clone();
        blocking(move || {
            let (origin, ws) = cloud(&shared, target)?;
            open(origin, ws, &path)
        })
        .await
    }
}

#[cfg(test)]
#[path = "../../../tests/regression/workspace/unit/po_mobile/file_edit.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../tests/regression/workspace/integration/po_mobile/file_edit.rs"]
mod integration_tests;
