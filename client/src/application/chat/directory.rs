//! Chat directory rules shared by native clients. The Server enforces the
//! real grant. Presentation uses the confirmed folder label, never a path.
mod reconcile;
pub use reconcile::{DirectoryStatus, SessionAnchor, SessionPlacement, reconcile};

use crate::agent::contract::{
    chat_directory::{ChatKey, DirectoryChanges, ProjectDirectory, ProjectEdit},
    session_port::SessionPortError,
};
use std::time::Duration;
use tokio::sync::watch::Receiver;

/// Each grant follows its own clock. A whole-computer subscription wakes
/// on a project change. A single folder never observes other projects, so
/// it also needs a bounded refresh while it is visible.
#[derive(Default)]
pub struct DirectoryRefresh {
    delay: Duration,
}

impl DirectoryRefresh {
    const MAX_WAIT: Duration = Duration::from_secs(30);

    pub fn loaded(&mut self, single_folder: bool) -> Option<Duration> {
        self.delay = Duration::ZERO;
        single_folder.then_some(Self::MAX_WAIT)
    }

    pub fn retry(&mut self) -> Duration {
        self.delay = (self.delay * 2).clamp(Duration::from_secs(1), Self::MAX_WAIT);
        self.delay
    }
}

/// The directory is available before any chat has been mounted. Keep the
/// small read/change contract separate from an active conversation's port.
pub(crate) trait DirectoryPort: Send + Sync {
    fn subscribe_projects(
        &self,
        home: bool,
        edits: Vec<ProjectEdit>,
    ) -> Result<(ProjectDirectory, Receiver<()>), SessionPortError>;

    fn membership(
        &self,
        edits: Vec<(ChatKey, bool)>,
        revision: i64,
    ) -> Result<DirectoryChanges, SessionPortError>;
}

/// The composition layer lends a port for one read. Only the checked
/// directory operations are available to the native callers.
pub struct DirectorySession<'a>(pub(crate) &'a dyn DirectoryPort);

#[derive(Clone)]
pub enum DirectoryGrant {
    Home,
    Folder(String),
}

impl DirectoryGrant {
    pub fn for_share(is_home: bool, label: String) -> Self {
        if is_home {
            Self::Home
        } else {
            Self::Folder(label)
        }
    }

    /// A folder never accepts project edits or adopts a computer-wide
    /// snapshot. The transport verifies the scope before returning.
    pub fn subscribe<'a>(
        &self,
        session: impl Into<DirectorySession<'a>>,
        edits: Vec<ProjectEdit>,
    ) -> Result<(ProjectDirectory, Receiver<()>), SessionPortError> {
        let (mut directory, changes) = session
            .into()
            .0
            .subscribe_projects(matches!(self, Self::Home), edits)?;
        if let Self::Folder(label) = self {
            let [workspace] = directory.projects.as_mut_slice() else {
                return Err(SessionPortError::permission_denied(
                    "Directory scope changed.",
                ));
            };
            workspace.name.clone_from(label);
        }
        Ok((directory, changes))
    }
}

/// Publish explicitly changed membership first. Install the change listener
/// before reading the baseline so an insertion cannot fall between the two.
pub fn sync_local<'a>(
    session: impl Into<DirectorySession<'a>>,
    membership: Vec<(ChatKey, bool)>,
    edits: Vec<ProjectEdit>,
    revision: i64,
) -> Result<(DirectoryChanges, ProjectDirectory, Receiver<()>), SessionPortError> {
    let session = session.into();
    let client = session.0;
    if !membership.is_empty() {
        client.membership(membership, revision)?;
    }
    let (index, watch) = DirectoryGrant::Home.subscribe(session, edits)?;
    let changes = client.membership(vec![], revision)?;
    Ok((changes, index, watch))
}

#[cfg(test)]
#[path = "../../../../tests/regression/chat/unit/po_client/application/chat/directory.rs"]
mod unit_tests;
