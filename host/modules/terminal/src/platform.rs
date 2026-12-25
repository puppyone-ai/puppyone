//! An interactive login shell must stay inside the selected folder sandbox.
//! WSL uses its own sh, independent of the Windows user's SHELL variable.
use po_workspace::workspace::hosts::exec::{FolderSandbox, Mechanism, Prepared};
use std::path::{Path, PathBuf};

pub(super) fn login(sandbox: &FolderSandbox, root: &Path) -> Result<Prepared, &'static str> {
    let shell = match sandbox.mechanism {
        None => return Err("sandbox_unavailable"),
        Some(Mechanism::Wsl(_)) => PathBuf::from("/bin/sh"),
        Some(Mechanism::Seatbelt(_) | Mechanism::Bubblewrap(_)) => std::env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute() && path.is_file())
            .unwrap_or_else(|| "/bin/sh".into()),
    };
    sandbox.login_shell(root, &shell)
}
