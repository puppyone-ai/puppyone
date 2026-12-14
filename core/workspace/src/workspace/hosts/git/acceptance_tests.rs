//! Real repositories and the actual JSONL request boundary. All data is private.
use super::*;
use crate::workspace::hosts::{
    files::{FileService, Folders, Grant},
    lines::{FilesClient, serve},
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

#[path = "../../../../../../tests/regression/hosts/integration/po_workspace/hosts/git/acceptance_tests.rs"]
mod integration_tests;

#[cfg(all(target_os = "macos", feature = "native-probes"))]
#[path = "../../../../../../tests/regression/hosts/native/po_workspace/hosts/git/acceptance_tests.rs"]
mod e2e_native_tests;
