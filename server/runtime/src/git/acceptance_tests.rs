//! Real repositories and the actual JSONL request boundary. All data is private.
use super::*;
use po_client::server_access::files::FilesClient;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use crate::process_channel::FolderSandbox;
use crate::{
    files::{FileService, Folders, Grant},
    files::channel::serve,
    protocol::{Capability, Request},
};
use std::sync::atomic::{AtomicBool, Ordering};

fn request(op: &str) -> GitRequest {
    GitRequest {
        op: op.into(),
        ..Default::default()
    }
}
fn invoke(git: &dyn Git, root: &Path, args: &[&str]) -> Vec<u8> {
    git.git(root, args, None).unwrap()
}
fn repository(root: &Path) {
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.name", "Host"],
        vec!["config", "user.email", "host@example.invalid"],
        vec!["config", "commit.gpgsign", "false"],
        vec!["config", "core.autocrlf", "false"],
    ] {
        invoke(&PlainGit, root, &args);
    }
}

#[path = "../../../../tests/regression/server/integration/po_server_runtime/git/acceptance_tests.rs"]
mod integration_tests;

#[cfg(all(target_os = "macos", feature = "native-probes"))]
#[path = "../../../../tests/regression/server/native/po_server_runtime/git/acceptance_tests.rs"]
mod e2e_native_tests;
