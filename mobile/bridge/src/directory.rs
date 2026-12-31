//! Wire types for one directory page. Reconciliation sends only identities
//! across the bridge, never transcript contents, view models or open handles.
use crate::ComputerKind;
use po_client::application::chat::directory;
pub use po_client::application::chat::directory::{
    DirectoryStatus, SessionAnchor, SessionPlacement,
};

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq, Hash)]
pub struct MachineTarget {
    /// Stable, opaque navigation key. Personal keys retain their persisted spelling.
    pub id: String,
    pub kind: ComputerKind,
    /// Rotates on sign-out, removal or replacement. Not an authorization token.
    pub admission: String,
}

impl MachineTarget {
    pub(crate) fn cloud(id: String, admission: &str) -> Self {
        Self {
            id,
            kind: ComputerKind::Cloud,
            admission: admission.into(),
        }
    }

    pub(crate) fn personal(device: &str, admission: &str) -> Self {
        Self {
            id: Self::personal_key(device),
            kind: ComputerKind::Device,
            admission: admission.into(),
        }
    }

    pub(crate) fn personal_key(device: &str) -> String {
        format!("device:{device}")
    }

    pub(crate) fn device_id(&self) -> Option<&str> {
        if self.kind != ComputerKind::Device {
            return None;
        }
        self.id.strip_prefix("device:").filter(|id| !id.is_empty())
    }
}

#[uniffi::remote(Enum)]
pub enum DirectoryStatus {
    Complete,
    Partial,
    Denied,
}

#[uniffi::remote(Record)]
pub struct SessionAnchor {
    pub local_id: String,
    pub admission: String,
    pub session_id: Option<String>,
    pub open: bool,
    pub has_draft: bool,
}

#[uniffi::remote(Record)]
pub struct SessionPlacement {
    pub local_id: String,
    pub index: Option<u32>,
    pub open: bool,
}

#[derive(uniffi::Record)]
pub struct ListedSession {
    pub computer_id: String,
    pub session_id: String,
}

#[uniffi::export]
pub fn reconcile_chat_directory(
    computer_id: String,
    admission: String,
    previous: Vec<SessionAnchor>,
    rows: Vec<ListedSession>,
    status: DirectoryStatus,
) -> Vec<SessionPlacement> {
    let ids = rows
        .into_iter()
        .map(|row| {
            if row.computer_id == computer_id {
                row.session_id
            } else {
                String::new()
            }
        })
        .collect::<Vec<_>>();
    directory::reconcile(&admission, &previous, &ids, status)
}
