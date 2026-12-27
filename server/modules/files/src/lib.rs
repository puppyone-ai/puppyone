//! Revocable, root-confined file operations and change subscriptions.
mod operations;
mod platform;

pub use operations::FileService;
use po_server_ports::files::FilesModule;
use std::sync::Arc;

pub fn module() -> FilesModule {
    FilesModule {
        available: platform::available,
        open: |folders| Arc::new(FileService::new(folders)),
    }
}
