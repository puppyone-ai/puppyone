//! Resolve the native shell and forward only its public environment.
use po_platform::platform;
use po_workspace::workspace::hosts::exec::Prepared;

pub(super) fn prepare(command: &str) -> Result<Prepared, &'static str> {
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
