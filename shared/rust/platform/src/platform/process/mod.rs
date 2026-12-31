//! Bounded, cancellable child processes, isolated process groups / Windows
//! Job Objects, and bootstrap pipes (`capabilities.md`). No process or pipe is
//! owned by a view.
/// Managed providers inherit this through shells. The per-turn client uses
/// its own endpoint and never opens the terminal user's Computer account.
pub const MANAGED_AGENT_ENV: &str = "PUPPYONE_MANAGED_AGENT";
pub const COMPUTER_CONTEXT_ENV: &str = "PUPPYONE_COMPUTER_CONTEXT";

/// iOS sessions cannot launch the per-chat CLI helper.
pub const fn supports_chat_cli() -> bool {
    !cfg!(target_os = "ios")
}

/// Supply a predictable executable search path for a cleared App environment.
pub fn set_app_path(command: &mut tokio::process::Command) {
    #[cfg(unix)]
    command.env("PATH", "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin");
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        command.env("PATH", std::path::PathBuf::from(root).join("System32"));
    }
}

/// Device-wide SSH commands must never inherit a privileged Server token.
pub fn unprivileged_user() -> bool {
    #[cfg(unix)]
    // SAFETY: geteuid and getuid do not take pointers or change process state.
    unsafe {
        libc::geteuid() != 0 && libc::geteuid() == libc::getuid()
    }
    #[cfg(windows)]
    windows::unprivileged_user()
}

mod pipes;
mod signals;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(all(unix, any(test, feature = "test-support")))]
pub use signals::{block_all_signals, blocked_signals};
pub use signals::{reset_signal_mask, stop_requested};

use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Environment variable naming an inheritable bootstrap handle on Windows
/// (Unix children receive the bootstrap read end on fd 3).
pub const WINDOWS_BOOTSTRAP_HANDLE_ENV: &str = "PUPPYONE_BOOTSTRAP_HANDLE";

/// OS-owned subtree containment handle (Win32 Job Object on Windows;
/// isolated process-group handle on Unix where `process_group(0)` already
/// isolates the subtree).
#[must_use = "dropping SubtreeGuard terminates the managed process subtree on Windows"]
pub struct SubtreeGuard {
    pid: Option<u32>,
    #[cfg(windows)]
    job: Option<windows::JobHandle>,
}

impl SubtreeGuard {
    /// Attaches a spawned child process to an OS subtree guard (Job Object on
    /// Windows; isolated process group on Unix) so terminating or dropping the
    /// guard reaps all descendants.
    pub fn attach_pid(pid: Option<u32>) -> Self {
        #[cfg(windows)]
        {
            Self {
                pid,
                job: pid.and_then(windows::attach_job),
            }
        }
        #[cfg(not(windows))]
        {
            Self { pid }
        }
    }

    /// Terminates the guarded process and its isolated descendants.
    ///
    /// On Windows, terminates the owning Job Object (falling back to the direct
    /// PID if job assignment did not succeed). On Unix, signals the isolated
    /// process group (`-pid`), falling back to `pid`.
    pub fn terminate(&self, force: bool) -> bool {
        #[cfg(windows)]
        {
            if let Some(job) = self.job.as_ref()
                && job.terminate()
            {
                return true;
            }
            self.pid
                .filter(|pid| *pid > 0)
                .is_some_and(|pid| windows::terminate_pid(pid, true, force))
        }
        #[cfg(unix)]
        {
            self.pid
                .filter(|pid| *pid > 0)
                .is_some_and(|pid| unix::terminate_pid(pid, true, force))
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (self.pid, force);
            false
        }
    }
}

/// Short-lived probes own their descendants even when the wrapper exits
/// successfully or the waiting future is dropped. Never fall back to a bare
/// PID after wait() has reaped the group leader.
#[must_use = "keep the probe group alive while collecting output"]
pub struct ProbeGroup {
    #[cfg(unix)]
    pgid: u32,
    #[cfg(windows)]
    _job: windows::JobHandle,
}

#[cfg(unix)]
impl Drop for ProbeGroup {
    fn drop(&mut self) {
        unix::kill_probe_group(self.pgid);
    }
}

pub async fn spawn_probe(
    command: &mut tokio::process::Command,
) -> std::io::Result<(tokio::process::Child, ProbeGroup)> {
    command.kill_on_drop(true);
    #[cfg(windows)]
    {
        let (child, job) = windows::spawn_probe(command).await?;
        Ok((child, ProbeGroup { _job: job }))
    }
    #[cfg(unix)]
    {
        unix::isolate_tokio(command);
        let child = command.spawn()?;
        let pgid = child
            .id()
            .ok_or_else(|| std::io::Error::other("Missing child PID"))?;
        Ok((child, ProbeGroup { pgid }))
    }
    #[cfg(not(any(unix, windows)))]
    {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Cannot isolate probe",
        ))
    }
}

/// Platform bootstrap pipe handed to a managed child process at spawn time.
pub struct BootstrapPipe {
    #[cfg(unix)]
    inner: unix::BootstrapPipe,
    #[cfg(windows)]
    inner: windows::BootstrapPipe,
}

impl BootstrapPipe {
    /// Creates an OS bootstrap pipe and configures `command` so the child
    /// inherits the read end (fd 3 on Unix; inheritable handle + env var on Windows).
    pub fn attach_tokio(command: &mut tokio::process::Command) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            Ok(Self {
                inner: unix::attach_bootstrap_pipe(command)?,
            })
        }
        #[cfg(windows)]
        {
            Ok(Self {
                inner: windows::attach_bootstrap_pipe(command)?,
            })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = command;
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "A bootstrap pipe is unavailable on this platform.",
            ))
        }
    }

    /// Closes the parent's copy of the read end and writes `payload` to the
    /// child on a detached background thread, then closes the write end.
    pub fn deliver_async(self, payload: Vec<u8>) {
        #[cfg(unix)]
        self.inner.deliver_async(payload);
        #[cfg(windows)]
        self.inner.deliver_async(payload);
    }
}

/// A `std::process::Command` for `program` whose child is born with a clean
/// signal state whatever thread spawns it (a GCD worker thread blocks nearly
/// every signal; see `signals`). Every process PuppyOne starts is built here
/// or with [`tokio_command`]; `tools/check-platform-boundaries.py` rule P8
/// keeps `Command::new` out of production code beyond `platform/`.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    signals::clean_child_std(&mut command);
    command
}

/// [`command`] for a `tokio::process::Command`.
pub fn tokio_command(program: impl AsRef<std::ffi::OsStr>) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    signals::clean_child_tokio(&mut command);
    command
}

/// Configures a `std::process::Command` in its own isolated process group.
pub fn isolate(command: &mut Command) {
    #[cfg(unix)]
    unix::isolate_std(command);
    #[cfg(windows)]
    windows::isolate_std(command);
    #[cfg(not(any(unix, windows)))]
    let _ = command;
}

/// Configures a `tokio::process::Command` in its own isolated process group.
pub fn isolate_tokio(command: &mut tokio::process::Command) {
    #[cfg(unix)]
    unix::isolate_tokio(command);
    #[cfg(windows)]
    windows::isolate_tokio(command);
    #[cfg(not(any(unix, windows)))]
    let _ = command;
}

/// Suppresses console window flash on Windows (`CREATE_NO_WINDOW`); no-op elsewhere.
pub fn hide_console_window(command: &mut tokio::process::Command) {
    #[cfg(windows)]
    windows::hide_console_window(command);
    #[cfg(not(windows))]
    let _ = command;
}

/// Suppresses console window flash on a `std::process::Command` on Windows (`CREATE_NO_WINDOW`);
/// no-op elsewhere.
pub fn hide_console_std(command: &mut Command) {
    #[cfg(windows)]
    windows::hide_console_std(command);
    #[cfg(not(windows))]
    let _ = command;
}

/// Configures a long-lived background daemon `std::process::Command` so it
/// detaches from the parent console/process group on Windows without flashing
/// a console window; no-op elsewhere.
pub fn detach_daemon_std(command: &mut Command) {
    #[cfg(windows)]
    windows::detach_daemon_std(command);
    #[cfg(not(windows))]
    let _ = command;
}

/// Resolve the system shell and its non-interactive arguments without a PATH lookup.
pub fn native_shell_command(command: &str) -> Option<(std::path::PathBuf, Vec<String>)> {
    use std::path::PathBuf;

    #[cfg(windows)]
    let (program, mut args) = (
        PathBuf::from(std::env::var_os("SystemRoot")?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        vec![
            "-NoLogo".into(),
            "-NoProfile".into(),
            "-NonInteractive".into(),
            "-Command".into(),
        ],
    );
    #[cfg(unix)]
    let (program, mut args) = (
        PathBuf::from(if cfg!(target_os = "macos") {
            "/bin/zsh"
        } else {
            "/bin/sh"
        }),
        vec!["-c".into()],
    );
    if !program.is_absolute() || !program.is_file() {
        return None;
    }
    args.push(command.to_owned());
    Some((program, args))
}

/// Returns candidate executable paths for `name` inside `dir`, accounting for
/// Windows executable extensions (`.exe`, `.cmd`, `.bat`) when `name` has none.
pub fn executable_candidates(dir: &Path, name: &str) -> Vec<std::path::PathBuf> {
    #[cfg(windows)]
    {
        if Path::new(name).extension().is_some() {
            return vec![dir.join(name)];
        }
        vec![
            dir.join(format!("{name}.exe")),
            dir.join(format!("{name}.cmd")),
            dir.join(format!("{name}.bat")),
            dir.join(name),
        ]
    }
    #[cfg(not(windows))]
    {
        vec![dir.join(name)]
    }
}

/// Builds a `std::process::Command` for invoking an external CLI tool (`npm`,
/// `npx`, etc.) cross-platform: resolves `.exe`/`.cmd`/`.bat` on Windows (and
/// invokes `.cmd`/`.bat` via `cmd.exe /d /s /v:off /c`) while hiding console
/// windows.
pub fn tool_command(program: &str, args: &[String]) -> Command {
    #[cfg(windows)]
    {
        let resolved = if Path::new(program).components().count() > 1 {
            std::path::PathBuf::from(program)
        } else {
            super::environment::search_dirs()
                .into_iter()
                .flat_map(|dir| executable_candidates(&dir, program))
                .find(|candidate| candidate.is_file())
                .unwrap_or_else(|| std::path::PathBuf::from(program))
        };
        let (program, prefix) = batch_invocation(&resolved);
        let mut command = self::command(program);
        command.args(prefix).args(args);
        hide_console_std(&mut command);
        command
    }
    #[cfg(not(windows))]
    {
        let mut command = self::command(program);
        command.args(args);
        command
    }
}

/// Applies resolved process arguments to a `tokio::process::Command`.
///
/// When `verbatim` is true on Windows (for `.cmd`/`.bat` invocations wrapped
/// via `cmd.exe /d /s /v:off /c`), arguments are appended with `raw_arg` so
/// Rust's MSVC-style quoting does not escape the batch command string.
pub fn apply_tokio_args(command: &mut tokio::process::Command, args: &[String], verbatim: bool) {
    #[cfg(windows)]
    windows::apply_tokio_args(command, args, verbatim);
    #[cfg(not(windows))]
    {
        let _ = verbatim;
        command.args(args);
    }
}

/// Terminates a spawned child and its isolated descendants.
pub fn terminate(child: &mut std::process::Child) {
    #[cfg(unix)]
    unix::terminate_child(child);
    #[cfg(windows)]
    windows::terminate_child(child);
    #[cfg(not(any(unix, windows)))]
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Whether a process with this PID is running (one this user may not
/// signal still counts).
pub fn is_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        unix::is_alive(pid)
    }
    #[cfg(windows)]
    {
        windows::is_alive(pid)
    }
    #[cfg(not(any(unix, windows)))]
    {
        true
    }
}

/// Terminates a managed process by PID (and its process group when `grouped`).
pub fn terminate_pid(pid: u32, grouped: bool, force: bool) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        unix::terminate_pid(pid, grouped, force)
    }
    #[cfg(windows)]
    {
        windows::terminate_pid(pid, grouped, force)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (grouped, force);
        false
    }
}

/// Returns a live non-helper child PID under `shell_pid` on Windows (or
/// `shell_pid` when idle), matching Unix `tcgetpgrp` foreground-job checks.
#[cfg(windows)]
pub(crate) fn foreground_child_pid(shell_pid: u32) -> i32 {
    windows::foreground_child_pid(shell_pid)
}

/// Best-effort termination of live non-helper descendants of `root_pid`.
#[cfg(windows)]
pub(crate) fn terminate_descendants(root_pid: u32) {
    windows::terminate_descendants(root_pid);
}

/// The Node name of a POSIX terminating signal (`"SIGTERM"`).
pub fn signal_name(signal: i32) -> String {
    #[cfg(unix)]
    {
        unix::signal_name(signal)
    }
    #[cfg(not(unix))]
    {
        format!("SIG{signal}")
    }
}

/// Returns the Node.js `process.platform` identifier (`"darwin"`, `"win32"`, or `"linux"`).
pub const fn node_platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(windows) {
        "win32"
    } else {
        "linux"
    }
}

/// Returns the terminating POSIX signal name of `status` on Unix (`None` on Windows).
pub fn exit_signal_name(status: &std::process::ExitStatus) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal().map(unix::signal_name)
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

mod wsl;
pub use wsl::{WslSandbox, scoped_shell_args};

/// Folder-execution sandbox available on this OS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SandboxTool {
    Seatbelt(std::path::PathBuf),
    Bubblewrap(std::path::PathBuf),
    Wsl(WslSandbox),
}

/// Probe the same namespaces and mount isolation that guest commands use.
pub const BUBBLEWRAP_BASE: &[&str] = &[
    "--ro-bind",
    "/",
    "/",
    "--dev",
    "/dev",
    "--unshare-user",
    "--disable-userns",
    "--unshare-pid",
    "--unshare-ipc",
    "--unshare-uts",
    "--cap-drop",
    "ALL",
    "--new-session",
    "--proc",
    "/proc",
    "--tmpfs",
    "/tmp",
    "--tmpfs",
    "/run",
    "--die-with-parent",
];

/// Detects an actually working OS execution sandbox (`sandbox-exec` on macOS,
/// `bwrap` on Linux, explicitly configured WSL with bubblewrap on Windows).
pub fn detect_sandbox() -> Option<SandboxTool> {
    let works = |program: &Path, args: &[&str]| {
        self::command(program)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    #[cfg(target_os = "macos")]
    {
        let seatbelt = std::path::PathBuf::from("/usr/bin/sandbox-exec");
        (seatbelt.exists()
            && works(
                &seatbelt,
                &["-p", "(version 1)(allow default)", "/usr/bin/true"],
            ))
        .then_some(SandboxTool::Seatbelt(seatbelt))
    }
    #[cfg(target_os = "linux")]
    {
        let bwrap = ["/usr/bin/bwrap", "/usr/local/bin/bwrap", "/bin/bwrap"]
            .iter()
            .map(std::path::PathBuf::from)
            .find(|p| p.exists())?;
        // Unprivileged user namespaces may be off; then bubblewrap cannot run.
        let mut flags = BUBBLEWRAP_BASE.to_vec();
        flags.extend(["--", "/bin/true"]);
        works(&bwrap, &flags).then_some(SandboxTool::Bubblewrap(bwrap))
    }
    #[cfg(windows)]
    {
        let _ = works;
        WslSandbox::probe().map(SandboxTool::Wsl)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = works;
        None
    }
}

pub fn bounded_read(mut reader: impl Read, max: usize) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut buf = [0; 8192];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            return Ok(bytes);
        }
        if bytes.len() + n > max {
            return Err(std::io::Error::other("Process output exceeded its limit"));
        }
        bytes.extend_from_slice(&buf[..n]);
    }
}

pub fn run(
    executable: &Path,
    args: &[&str],
    root: &Path,
    input: Option<&[u8]>,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    run_output(
        executable,
        args,
        root,
        input,
        timeout,
        cancel,
        OutputLimits {
            stdout: 8 * 1024 * 1024,
            stderr: 256 * 1024,
        },
    )
    .map(|output| output.stdout)
}

/// Captured streams share the same child/pipe lifetime and cancellation owner.
/// Callers such as Office need successful stderr warnings as well as stdout.
pub struct Output {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}
#[derive(Clone, Copy)]
pub struct OutputLimits {
    pub stdout: usize,
    pub stderr: usize,
}
/// Per-command overrides are applied only to the child, never to this process.
pub struct OutputOptions<'a> {
    pub limits: OutputLimits,
    pub environment: &'a [(&'a str, &'a str)],
}
pub fn run_output(
    executable: &Path,
    args: &[&str],
    root: &Path,
    input: Option<&[u8]>,
    timeout: Duration,
    cancel: &AtomicBool,
    limits: OutputLimits,
) -> Result<Output, String> {
    run_output_with(
        executable,
        args,
        root,
        input,
        timeout,
        cancel,
        OutputOptions {
            limits,
            environment: &[],
        },
    )
}
pub fn run_output_with(
    executable: &Path,
    args: &[&str],
    root: &Path,
    input: Option<&[u8]>,
    timeout: Duration,
    cancel: &AtomicBool,
    options: OutputOptions<'_>,
) -> Result<Output, String> {
    run_observed(
        executable, args, root, input, timeout, cancel, options, None,
    )
}
/// What a person's program needs to find itself and its files, and none of this
/// process's own secrets.
pub fn clean_environment() -> Vec<(String, String)> {
    const SAFE: &[&str] = &[
        "LANG",
        "SYSTEMROOT",
        "WINDIR",
        "COMSPEC",
        "PATHEXT",
        "HOMEDRIVE",
        "HOMEPATH",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "COMMONPROGRAMFILES",
        "COMMONPROGRAMFILES(X86)",
        "SYSTEMDRIVE",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "OS",
    ];
    let path = super::environment::search_path();
    let mut env = vec![("PATH".to_owned(), path.to_string_lossy().into_owned())];
    let home = super::paths::home_dir().to_string_lossy().into_owned();
    if !home.is_empty() {
        if cfg!(windows) {
            env.push(("USERPROFILE".into(), home.clone()));
        }
        env.push(("HOME".into(), home));
    }
    env.extend(std::env::vars().filter(|(k, _)| SAFE.contains(&k.to_ascii_uppercase().as_str())));
    env
}
/// How `program` is started: a Windows batch file (what npm installs) only runs
/// through the command interpreter.
pub fn batch_invocation(program: &Path) -> (std::path::PathBuf, Vec<String>) {
    let batch = cfg!(windows)
        && program
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"));
    if !batch {
        return (program.to_path_buf(), Vec::new());
    }
    let mut args: Vec<String> = ["/d", "/s", "/v:off", "/c"].map(str::to_owned).into();
    args.push(program.to_string_lossy().into_owned());
    ("cmd.exe".into(), args)
}
/// A stream's chunks as they arrive, on the thread that reads it.
pub type OnChunk<'a> = dyn FnMut(&[u8]) + Send + 'a;
/// Runs a user-approved shell command inside `root` with a sanitized,
/// credential-stripped environment (`env -i` + `/bin/bash -c` on Unix;
/// allowlisted environment + PowerShell/cmd on Windows), bounded output,
/// timeout, cancellation, and OS subtree reaping.
pub fn run_sanitized_shell_command(
    command: &str,
    root: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    run_chat_shell_command(command, root, timeout, cancel, None)
}

/// Only the managed CLI locator crosses the native kernel's sanitized shell
/// boundary. Do not restore the provider environment or its API credentials.
pub fn run_chat_shell_command(
    command: &str,
    root: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
    computer_context: Option<&str>,
) -> Result<Vec<u8>, String> {
    let path = super::environment::search_path();
    let path = if computer_context.is_some() {
        super::environment::computer_cli_path(&path).ok_or("PuppyOne CLI unavailable")?
    } else {
        path
    };
    let limits = OutputLimits {
        stdout: 8 * 1024 * 1024,
        stderr: 256 * 1024,
    };
    let cwd = super::paths::process_cwd(root);
    #[cfg(windows)]
    {
        let mut owned_env = vec![(MANAGED_AGENT_ENV.to_owned(), "1".to_owned())];
        owned_env.extend(clean_environment());
        // Later entries win: `path` may carry the computer CLI.
        owned_env.push(("PATH".into(), path.to_string_lossy().into_owned()));
        if let Some(dir) = computer_context {
            owned_env.push((COMPUTER_CONTEXT_ENV.into(), dir.into()));
        }
        let env_refs: Vec<(&str, &str)> = owned_env
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let (shell, _default_args) = super::terminal::shell::default_interactive_shell();
        let shell_name = shell
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let output = if shell_name == "pwsh.exe" || shell_name == "powershell.exe" {
            let script = format!(
                "$OutputEncoding = [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n{command}"
            );
            run_observed_inner(
                &shell,
                &[
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    &script,
                ],
                &cwd,
                None,
                timeout,
                cancel,
                OutputOptions {
                    limits,
                    environment: &env_refs,
                },
                true,
                None,
            )?
        } else {
            run_observed_inner(
                &shell,
                &["/D", "/C", command],
                &cwd,
                None,
                timeout,
                cancel,
                OutputOptions {
                    limits,
                    environment: &env_refs,
                },
                true,
                None,
            )?
        };
        Ok(output.stdout)
    }
    #[cfg(not(windows))]
    {
        // env -i strips provider credentials from child commands; the API key is never in this process environment.
        let path = format!("PATH={}", path.to_string_lossy());
        let context = format!(
            "{COMPUTER_CONTEXT_ENV}={}",
            computer_context.unwrap_or_default()
        );
        let home = format!("HOME={}", super::paths::home_dir().to_string_lossy());
        run_output(
            Path::new("/usr/bin/env"),
            &[
                "-i",
                &path,
                &home,
                &format!("{MANAGED_AGENT_ENV}=1"),
                &context,
                "LANG=en_US.UTF-8",
                "/bin/bash",
                "-c",
                command,
            ],
            &cwd,
            None,
            timeout,
            cancel,
            limits,
        )
        .map(|output| output.stdout)
    }
}

/// [`run_output_with`], handing stderr to `on_stderr` as it arrives (a
/// command's own progress), from the thread that reads it.
#[allow(clippy::too_many_arguments)]
pub fn run_observed(
    executable: &Path,
    args: &[&str],
    root: &Path,
    input: Option<&[u8]>,
    timeout: Duration,
    cancel: &AtomicBool,
    options: OutputOptions<'_>,
    on_stderr: Option<&mut OnChunk<'_>>,
) -> Result<Output, String> {
    run_observed_inner(
        executable, args, root, input, timeout, cancel, options, false, on_stderr,
    )
}

/// Invoke a fixed tool without inheriting the application's credentials.
pub(super) fn run_clean(
    executable: &Path,
    args: &[&str],
    root: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
    environment: &[(&str, &str)],
) -> Result<Output, String> {
    run_observed_inner(
        executable,
        args,
        root,
        None,
        timeout,
        cancel,
        OutputOptions {
            limits: OutputLimits {
                stdout: 256 * 1024,
                stderr: 256 * 1024,
            },
            environment,
        },
        true,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_observed_inner(
    executable: &Path,
    args: &[&str],
    root: &Path,
    input: Option<&[u8]>,
    timeout: Duration,
    cancel: &AtomicBool,
    options: OutputOptions<'_>,
    clear_environment: bool,
    on_stderr: Option<&mut OnChunk<'_>>,
) -> Result<Output, String> {
    let limits = options.limits;
    const CANCELLED: &str = "Command cancelled, timed out, or exceeded its output limit";
    if cancel.load(Ordering::Acquire) || timeout.is_zero() {
        return Err(CANCELLED.into());
    }
    let started = Instant::now();
    let cwd = super::paths::process_cwd(root);
    let mut command = self::command(executable);
    if clear_environment {
        command.env_clear();
    }
    command
        .args(args)
        .current_dir(&cwd)
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .envs(options.environment.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    isolate(&mut command);
    let child = command.spawn().map_err(|e| e.to_string())?;
    let subtree = SubtreeGuard::attach_pid(Some(child.id()));
    thread::scope(move |scope| {
        // The owner lives inside the scope: any worker-start failure terminates
        // the child before scoped threads are joined, including blocked stdin.
        let stop = Arc::new(AtomicBool::new(false));
        let overflow = Arc::new(AtomicBool::new(false));
        let mut owner = ProcessOwner {
            child,
            subtree,
            stop: stop.clone(),
            settled: false,
        };
        let stdin = owner.child.stdin.take().expect("piped stdin");
        let stdout = owner.child.stdout.take().expect("piped stdout");
        let stderr = owner.child.stderr.take().expect("piped stderr");
        let stdin_ready = pipes::nonblocking(&stdin).map_err(|e| e.to_string())?;
        let stdout_ready = pipes::nonblocking(&stdout).map_err(|e| e.to_string())?;
        let stderr_ready = pipes::nonblocking(&stderr).map_err(|e| e.to_string())?;
        let out_stop = stop.clone();
        let out_limit = overflow.clone();
        let out = thread::Builder::new()
            .name("command-stdout".into())
            .spawn_scoped(scope, move || {
                let result = pipes::read(stdout, stdout_ready, limits.stdout, &out_stop, None);
                if result.is_err() {
                    out_limit.store(true, Ordering::Release);
                }
                result
            })
            .map_err(|e| e.to_string())?;
        let err_stop = stop.clone();
        let err_limit = overflow.clone();
        let err = thread::Builder::new()
            .name("command-stderr".into())
            .spawn_scoped(scope, move || {
                let result = pipes::read(stderr, stderr_ready, limits.stderr, &err_stop, on_stderr);
                if result.is_err() {
                    err_limit.store(true, Ordering::Release);
                }
                result
            })
            .map_err(|e| e.to_string())?;
        let mut writer = Some(
            thread::Builder::new()
                .name("command-stdin".into())
                .spawn_scoped(scope, move || {
                    pipes::write(stdin, stdin_ready, input.unwrap_or_default(), &stop)
                })
                .map_err(|e| e.to_string())?,
        );
        let mut written = None;
        let mut exited = None;
        let mut result = loop {
            if cancel.load(Ordering::Acquire)
                || overflow.load(Ordering::Acquire)
                || started.elapsed() >= timeout
            {
                break Err(CANCELLED.to_owned());
            }
            if writer.as_ref().is_some_and(|writer| writer.is_finished()) {
                written = Some(
                    writer
                        .take()
                        .unwrap()
                        .join()
                        .map_err(|_| "Input writer failed".to_owned())
                        .and_then(|r| r.map_err(|e| e.to_string())),
                );
            }
            if let Some(Err(error)) = &written {
                break Err(error.clone());
            }
            if exited.is_none() {
                match owner.child.try_wait() {
                    Ok(status) => exited = status,
                    Err(error) => break Err(error.to_string()),
                }
            }
            // A reaped parent is not completion while descendants hold a pipe.
            if writer.is_none()
                && out.is_finished()
                && err.is_finished()
                && let Some(status) = exited
            {
                break Ok(status);
            }
            thread::sleep(Duration::from_millis(10));
        };
        if let Err(reason) = &result {
            if let Err(error) = owner.terminate() {
                result = Err(format!("{reason}; process cleanup failed: {error}"));
            }
        } else {
            owner.settled = true;
        }
        let output = out.join().map_err(|_| "Output reader failed".to_owned());
        let errors = err.join().map_err(|_| "Error reader failed".to_owned());
        if let Some(writer) = writer {
            let _ = writer.join();
        }
        let status = result?;
        let output = output?.map_err(|e| e.to_string())?;
        let errors = errors?.map_err(|e| e.to_string())?;
        if status.success() {
            Ok(Output {
                stdout: output,
                stderr: errors,
            })
        } else {
            let error = String::from_utf8_lossy(&errors).trim().to_owned();
            Err(if error.is_empty() {
                String::from_utf8_lossy(&output).trim().to_owned()
            } else {
                error
            })
        }
    })
}

struct ProcessOwner {
    child: std::process::Child,
    subtree: SubtreeGuard,
    stop: Arc<AtomicBool>,
    settled: bool,
}
impl ProcessOwner {
    fn terminate(&mut self) -> Result<(), String> {
        if self.settled {
            return Ok(());
        }
        self.stop.store(true, Ordering::Release);
        #[cfg(windows)]
        {
            let _ = self.subtree.terminate(true);
        }
        #[cfg(not(windows))]
        {
            let _ = &self.subtree;
        }
        terminate(&mut self.child);
        self.settled = true;
        #[cfg(unix)]
        {
            unix::wait_process_group_gone(self.child.id())
        }
        #[cfg(not(unix))]
        Ok(())
    }
}
impl Drop for ProcessOwner {
    fn drop(&mut self) {
        let _ = self.terminate();
    }
}

#[cfg(any(test, feature = "test-support"))]
fn python_works(program: &std::ffi::OsStr, prefix_args: &[&str]) -> bool {
    Command::new(program)
        .args(prefix_args)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Resolves a working Python 3 interpreter for tests, skipping Windows's
/// `WindowsApps` Microsoft Store execution alias stubs (which exit 9009).
#[cfg(any(test, feature = "test-support"))]
pub fn python_command_for_test() -> Command {
    if let Some(explicit) = std::env::var_os("PUPPYONE_PYTHON")
        && python_works(&explicit, &[])
    {
        return Command::new(explicit);
    }
    for candidate in ["python3", "python"] {
        if python_works(std::ffi::OsStr::new(candidate), &[]) {
            return Command::new(candidate);
        }
    }
    #[cfg(windows)]
    {
        if python_works(std::ffi::OsStr::new("py"), &["-3"]) {
            let mut cmd = Command::new("py");
            cmd.arg("-3");
            return cmd;
        }
        let mut fallback_roots: Vec<std::path::PathBuf> = Vec::new();
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let programs = std::path::PathBuf::from(local)
                .join("Programs")
                .join("Python");
            if let Ok(entries) = std::fs::read_dir(programs) {
                for entry in entries.flatten() {
                    fallback_roots.push(entry.path().join("python.exe"));
                }
            }
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let runtimes = std::path::PathBuf::from(profile)
                .join(".cache")
                .join("codex-runtimes");
            if let Ok(entries) = std::fs::read_dir(runtimes) {
                for entry in entries.flatten() {
                    fallback_roots.push(
                        entry
                            .path()
                            .join("dependencies")
                            .join("python")
                            .join("python.exe"),
                    );
                }
            }
        }
        for path in fallback_roots {
            if path.is_file() && python_works(path.as_os_str(), &[]) {
                return Command::new(path);
            }
        }
        Command::new("python")
    }
    #[cfg(not(windows))]
    {
        Command::new("python3")
    }
}

/// Spawns a quiet OS child process that stays alive for roughly `seconds` so
/// cross-process lease/PID tests do not depend on POSIX `sleep` on Windows.
#[cfg(any(test, feature = "test-support"))]
pub fn spawn_sleep_for_test(seconds: u64) -> std::io::Result<std::process::Child> {
    #[cfg(windows)]
    {
        Command::new("ping")
            .args(["-n", &seconds.saturating_add(1).to_string(), "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    }
    #[cfg(not(windows))]
    {
        Command::new("sleep")
            .arg(seconds.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/integration/po_platform/process/tests.rs"]
mod integration_tests;
