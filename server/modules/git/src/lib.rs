//! Named Git operations for the Changes panel. No arbitrary command line.
mod operations;
mod platform;

pub use operations::{Git, GitService, PlainGit};
use po_platform::platform::sandbox::FolderSandbox;
use po_server_ports::git::GitServer;
use std::sync::Arc;

pub fn service(sandbox: Arc<FolderSandbox>) -> Option<Arc<dyn GitServer>> {
    platform::available(&sandbox).then(|| Arc::new(GitService::new(sandbox)) as Arc<dyn GitServer>)
}
