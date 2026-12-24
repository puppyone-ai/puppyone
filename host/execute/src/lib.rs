//! Native non-interactive commands for an authorized Computer SSH endpoint.
//! The transport owns certificate checks, process supervision and revocation.
//! Tools are resolved by the user's shell. No CLI installation or wrappers.
use po_platform::platform;
use po_workspace::workspace::hosts::exec::{Execution, Prepared, Run};
use std::path::Path;

pub struct NativeShell;

impl Execution for NativeShell {
    fn prepare(&self, root: &Path, run: &Run) -> Result<Prepared, &'static str> {
        let Run::Scoped(command) = run else {
            return Err("not_allowed");
        };
        if !platform::process::unprivileged_user()
            || root != platform::paths::home_dir()
            || !root.is_dir()
        {
            return Err("not_allowed");
        }
        let (program, args) =
            platform::process::native_shell_command(command).ok_or("shell_unavailable")?;
        let env = [
            "PATH",
            "HOME",
            "USER",
            "LOGNAME",
            "LANG",
            "TMPDIR",
            "TEMP",
            "TMP",
            "SystemRoot",
            "windir",
            "COMPUTERNAME",
            "USERPROFILE",
            "USERNAME",
            "LOCALAPPDATA",
            "APPDATA",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramData",
            "ComSpec",
            "PATHEXT",
            "XDG_RUNTIME_DIR",
            "DISPLAY",
            "WAYLAND_DISPLAY",
        ]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok().map(|v| (key.to_owned(), v)))
        .collect();
        Ok(Prepared { program, args, env })
    }
}
