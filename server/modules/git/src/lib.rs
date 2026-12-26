//! Named operations for the Changes panel. This endpoint never accepts a shell command.
mod platform;
use po_workspace::workspace::hosts::{exec::FolderSandbox, git::GitService};
use std::sync::Arc;

pub fn service(sandbox: Arc<FolderSandbox>) -> Option<Arc<GitService>> {
    platform::available(&sandbox).then(|| Arc::new(GitService::new(sandbox)))
}
