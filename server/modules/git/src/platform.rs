//! Use the same executable search domain as FolderSandbox::prepare_program.
//! For WSL Git lives inside the configured distribution, not on the Windows PATH.
use po_workspace::workspace::hosts::exec::{FolderSandbox, Mechanism};

pub(super) fn available(sandbox: &FolderSandbox) -> bool {
    match &sandbox.mechanism {
        None => false,
        Some(Mechanism::Wsl(wsl)) => wsl.has_program("git"),
        Some(Mechanism::Seatbelt(_) | Mechanism::Bubblewrap(_)) => {
            std::env::split_paths(&sandbox.search_path).any(|dir| dir.join("git").is_file())
        }
    }
}
