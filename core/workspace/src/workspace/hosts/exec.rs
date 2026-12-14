//! Running in a shared folder for the owner's other computers
//! (`host-exec-service.mjs`, `sandbox.mjs`): terminals, Agents and single
//! commands, each inside an operating-system sandbox for the folder.
//!
//! Writes are confined to the folder, temporary directories, tool caches
//! and the Agent's own state; credentials (SSH and GPG keys, the keychain,
//! cloud CLI credentials, browser data, this app's data) can be neither read
//! nor written. System directories and tool chains stay readable, and every
//! child inherits the sandbox (Git hooks and package scripts included).
//! macOS uses Seatbelt. Linux and a configured Windows WSL guest use bubblewrap. Without an
//! available sandbox, guest execution is disabled.
use super::files::Folders;
use russh::{Channel, ChannelMsg, server::Msg};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::{mpsc, watch};

/// What a client asked to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    /// The person's own shell, with a pty.
    Shell,
    /// `puppyone-agent <launcher>`, with a pty.
    Agent(String),
    /// One command for `/bin/sh -c`, binary safe, without a pty.
    Command(String),
    /// `puppyone-agent <launcher> --sign-in`, with a pty: the Agent's own
    /// sign-in for a person at another computer
    /// ([`provider_catalog::remote_sign_in_args`](crate::agent::contract::provider_catalog::remote_sign_in_args)).
    SignIn(String),
}
/// The terminal a client asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pty {
    pub term: String,
    pub cols: u16,
    pub rows: u16,
}
/// A program ready to start: already wrapped in the sandbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}
/// The host's execution service: what `run` in the folder at `root` starts
/// as, or why it cannot.
pub trait Execution: Send + Sync {
    fn prepare(&self, root: &Path, run: &Run) -> Result<Prepared, &'static str>;
}

/// Credentials nothing in the folder tier may read or write, under home.
const PROTECTED_HOME_PATHS: [&str; 27] = [
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".config/gcloud",
    ".config/gh",
    ".netrc",
    ".git-credentials",
    ".npmrc",
    ".pypirc",
    ".password-store",
    "Library/Keychains",
    "Library/Cookies",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Firefox",
    "Library/Application Support/BraveSoftware",
    "Library/Application Support/Microsoft Edge",
    "Library/Safari",
    "Library/Mail",
    "Library/Messages",
    ".mozilla",
    ".config/google-chrome",
    ".config/chromium",
    ".config/BraveSoftware",
    ".local/share/keyrings",
];
/// Caches tool chains write to, under home.
const CACHE_HOME_PATHS: [&str; 13] = [
    ".cache",
    "Library/Caches",
    ".npm",
    ".pnpm-store",
    ".yarn",
    ".bun",
    ".cargo/registry",
    ".cargo/git",
    ".gradle/caches",
    ".m2/repository",
    "go/pkg/mod",
    ".local/share/pnpm",
    ".deno",
];
/// State each Agent keeps for its own sessions, under home: the credential
/// directories its registered provider declares (none for the shell).
pub fn agent_state_paths(launcher: &str) -> Vec<String> {
    crate::agent::contract::provider_catalog::credential_dirs(launcher)
}

fn sbpl_string(value: &Path) -> Result<String, &'static str> {
    let text = value.to_string_lossy();
    if text.contains(['\0', '\n', '\r']) {
        return Err("sandbox_unavailable");
    }
    Ok(format!(
        "\"{}\"",
        text.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}
fn real_or_self(path: &Path) -> PathBuf {
    crate::platform::paths::canonical_user_path_or_self(path)
}

/// `seatbeltProfile`: later rules win, so the protected paths come last.
pub fn seatbelt_profile(
    root: &Path,
    home: &Path,
    app_data: &[PathBuf],
    writable: &[PathBuf],
    temp: &[PathBuf],
) -> Result<String, &'static str> {
    let mut allow: Vec<PathBuf> = vec![real_or_self(root)];
    allow.extend(temp.iter().map(|p| real_or_self(p)));
    allow.extend(writable.iter().map(|p| real_or_self(p)));
    allow.extend(
        CACHE_HOME_PATHS
            .iter()
            .map(|p| crate::platform::paths::resolve(home, p)),
    );
    let protected: Vec<PathBuf> = PROTECTED_HOME_PATHS
        .iter()
        .map(|p| crate::platform::paths::resolve(home, p))
        .chain(app_data.iter().cloned())
        .map(|p| real_or_self(&p))
        .collect();
    let subpaths = |paths: &[PathBuf]| -> Result<String, &'static str> {
        Ok(paths
            .iter()
            .map(|p| sbpl_string(p).map(|s| format!("  (subpath {s})")))
            .collect::<Result<Vec<_>, _>>()?
            .join("\n"))
    };
    Ok([
        "(version 1)".to_owned(),
        "(allow default)".to_owned(),
        "(deny file-write*)".to_owned(),
        "(allow file-write*".to_owned(),
        subpaths(&allow)?,
        "  (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/dtracehelper\") (literal \"/dev/ptmx\")".to_owned(),
        "  (regex #\"^/dev/tty\") (regex #\"^/dev/fd/\"))".to_owned(),
        "(deny file-read* file-write*".to_owned(),
        subpaths(&protected)?,
        ")".to_owned(),
        // Keychain items are served by securityd, not read from files.
        "(deny mach-lookup (global-name \"com.apple.SecurityServer\"))".to_owned(),
        String::new(),
    ]
    .join("\n"))
}
/// `bubblewrapArgs`: the program and its arguments follow "--".
pub fn bubblewrap_args(
    root: &Path,
    home: &Path,
    app_data: &[PathBuf],
    writable: &[PathBuf],
) -> Vec<String> {
    let s = |p: &Path| p.to_string_lossy().into_owned();
    let mut args: Vec<String> = crate::platform::process::BUBBLEWRAP_BASE
        .iter()
        .map(|a| (*a).to_owned())
        .collect();
    args.push("--bind".into());
    args.push(s(root));
    args.push(s(root));
    for item in CACHE_HOME_PATHS
        .iter()
        .map(|p| home.join(p))
        .chain(writable.iter().cloned())
    {
        if item.exists() {
            args.extend(["--bind".into(), s(&item), s(&item)]);
        }
    }
    for item in PROTECTED_HOME_PATHS
        .iter()
        .map(|p| home.join(p))
        .chain(app_data.iter().cloned())
    {
        if !item.exists() {
            continue;
        }
        if item.is_dir() {
            args.extend(["--tmpfs".into(), s(&item)]);
        } else {
            args.extend(["--ro-bind".into(), "/dev/null".into(), s(&item)]);
        }
    }
    args.extend(["--chdir".into(), s(root)]);
    args
}

/// The sandbox this computer has for the folder tier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mechanism {
    Seatbelt(PathBuf),
    Bubblewrap(PathBuf),
    Wsl(crate::platform::process::WslSandbox),
}
impl Mechanism {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Seatbelt(_) => "seatbelt",
            Self::Bubblewrap(_) => "bubblewrap",
            Self::Wsl(_) => "wsl-bubblewrap",
        }
    }
    /// `detectSandbox`: a sandbox that actually runs, or none.
    pub fn detect() -> Option<Self> {
        match crate::platform::process::detect_sandbox()? {
            crate::platform::process::SandboxTool::Seatbelt(path) => Some(Self::Seatbelt(path)),
            crate::platform::process::SandboxTool::Bubblewrap(path) => Some(Self::Bubblewrap(path)),
            crate::platform::process::SandboxTool::Wsl(sandbox) => Some(Self::Wsl(sandbox)),
        }
    }
}

/// The folder tier: programs wrapped in this computer's sandbox.
pub struct FolderSandbox {
    pub mechanism: Option<Mechanism>,
    pub home: PathBuf,
    /// This app's own data, never readable from the folder.
    pub app_data: Vec<PathBuf>,
    /// Where an Agent's launcher is found (the local terminal's search path).
    pub search_path: String,
    /// Temporary directories, writable from the folder.
    pub temp: Vec<PathBuf>,
}
impl FolderSandbox {
    /// This computer's sandbox for the folder tier, if it has one.
    pub fn detect(home: PathBuf, app_data: Vec<PathBuf>, search_path: String) -> Self {
        Self {
            mechanism: Mechanism::detect(),
            home,
            app_data,
            search_path,
            temp: vec![std::env::temp_dir(), "/private/tmp".into(), "/tmp".into()],
        }
    }
    fn wrap(
        &self,
        program: &Path,
        args: Vec<String>,
        root: &Path,
        writable: &[PathBuf],
    ) -> Result<Prepared, &'static str> {
        let mechanism = self.mechanism.as_ref().ok_or("sandbox_unavailable")?;
        if !root.is_absolute() || !self.home.is_absolute() {
            return Err("sandbox_unavailable");
        }
        let (wrapper, mut wrapped) = match mechanism {
            Mechanism::Wsl(_) => return Err("sandbox_unavailable"),
            Mechanism::Seatbelt(path) => (
                path.clone(),
                vec![
                    "-p".to_owned(),
                    seatbelt_profile(root, &self.home, &self.app_data, writable, &self.temp)?,
                ],
            ),
            Mechanism::Bubblewrap(path) => {
                let mut args = bubblewrap_args(root, &self.home, &self.app_data, writable);
                args.push("--".into());
                (path.clone(), args)
            }
        };
        wrapped.push(program.to_string_lossy().into_owned());
        wrapped.extend(args);
        Ok(Prepared {
            program: wrapper,
            args: wrapped,
            env: vec![
                ("PATH".into(), self.search_path.clone()),
                ("HOME".into(), self.home.to_string_lossy().into_owned()),
                // Shell history stays out of the owner's own history file.
                (
                    "HISTFILE".into(),
                    std::env::temp_dir()
                        .join(format!("puppyone-host-{}.history", std::process::id()))
                        .to_string_lossy()
                        .into_owned(),
                ),
            ],
        })
    }
    /// Keep guest paths and CLI state in the chosen distribution. No native
    /// Windows process is ever substituted for a missing Linux executable.
    fn prepare_wsl(
        &self,
        root: &Path,
        tool: &str,
        args: &[String],
        state: &[String],
    ) -> Result<Prepared, &'static str> {
        let Some(Mechanism::Wsl(wsl)) = &self.mechanism else {
            return Err("sandbox_unavailable");
        };
        let root = crate::platform::paths::canonical_user_path(root).map_err(|_| "root_changed")?;
        if root == self.home
            || self
                .app_data
                .iter()
                .any(|data| data.starts_with(&root) || root.starts_with(data))
        {
            return Err("sandbox_unavailable");
        }
        let args = wsl
            .prepare(&root, tool, args, state)
            .ok_or("sandbox_unavailable")?;
        Ok(Prepared {
            program: wsl.program().to_owned(),
            args,
            env: vec![],
        })
    }

    /// `program` from the search path with `args`, wrapped for the folder at
    /// `root` (the folder Git of [`super::git::SandboxedGit`]).
    pub fn prepare_program(
        &self,
        program: &str,
        args: Vec<String>,
        root: &Path,
    ) -> Result<Prepared, &'static str> {
        if matches!(self.mechanism, Some(Mechanism::Wsl(_))) {
            return self.prepare_wsl(root, program, &args, &[]);
        }
        let path = self.find(program).ok_or("launcher_unavailable")?;
        self.wrap(&path, args, root, &[])
    }
    /// Wraps an already-resolved Agent executable (`program` + `args`) inside
    /// this computer's folder sandbox (`seatbelt` on macOS, `bubblewrap` on
    /// Linux), granting write access only to `root`, temporary directories,
    /// tool caches, and `agent_state_paths(launcher)` while denying
    /// `PROTECTED_HOME_PATHS`, `app_data`, and macOS Keychain (`SecurityServer`).
    ///
    /// Fails closed with `Err("sandbox_unavailable")` if no sandbox mechanism
    /// exists ("there is no unsandboxed tier"). On macOS, injects the public CA
    /// bundle (`SSL_CERT_FILE=/etc/ssl/cert.pem`) so Rust-TLS CLIs (e.g. Codex)
    /// can validate HTTPS certificates without touching `com.apple.SecurityServer`.
    pub fn wrap_agent_executable(
        &self,
        launcher: &str,
        program: &Path,
        args: Vec<String>,
        root: &Path,
    ) -> Result<Prepared, &'static str> {
        if matches!(self.mechanism, Some(Mechanism::Wsl(_))) {
            if !super::protocol::is_agent_launcher(launcher) {
                return Err("launcher_unavailable");
            }
            return self.prepare_wsl(root, launcher, &args, &agent_state_paths(launcher));
        }
        let state: Vec<PathBuf> = agent_state_paths(launcher)
            .iter()
            .map(|p| self.home.join(p))
            .collect();
        let mut prepared = self.wrap(program, args, root, &state)?;
        if matches!(self.mechanism, Some(Mechanism::Seatbelt(_))) {
            const MACOS_CA_BUNDLE: &str = "/etc/ssl/cert.pem";
            if Path::new(MACOS_CA_BUNDLE).is_file() {
                prepared
                    .env
                    .push(("SSL_CERT_FILE".into(), MACOS_CA_BUNDLE.into()));
            }
        }
        Ok(prepared)
    }
    /// A launcher on the search path, as a local terminal would find it.
    fn find(&self, name: &str) -> Option<PathBuf> {
        std::env::split_paths(&self.search_path)
            .map(|dir| dir.join(name))
            .find(|p| p.is_file())
    }
}
impl Execution for FolderSandbox {
    fn prepare(&self, root: &Path, run: &Run) -> Result<Prepared, &'static str> {
        if matches!(self.mechanism, Some(Mechanism::Wsl(_))) {
            return match run {
                Run::Shell => self.prepare_wsl(root, "sh", &["-i".into()], &[]),
                Run::Command(command) => {
                    self.prepare_wsl(root, "sh", &["-c".into(), command.clone()], &[])
                }
                Run::Agent(launcher) | Run::SignIn(launcher) => {
                    if !super::protocol::is_agent_launcher(launcher) {
                        return Err("launcher_unavailable");
                    }
                    let args = if matches!(run, Run::SignIn(_)) {
                        crate::agent::contract::provider_catalog::remote_sign_in_args(launcher)
                            .ok_or("launcher_unavailable")?
                            .iter()
                            .map(|s| (*s).to_owned())
                            .collect()
                    } else {
                        Vec::new()
                    };
                    self.prepare_wsl(root, launcher, &args, &agent_state_paths(launcher))
                }
            };
        }
        match run {
            Run::Shell => {
                let shell = std::env::var_os("SHELL")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute() && p.is_file())
                    .unwrap_or_else(|| "/bin/sh".into());
                self.wrap(&shell, vec!["-l".into()], root, &[])
            }
            Run::Agent(launcher) => {
                let program = self.find(launcher).ok_or("launcher_unavailable")?;
                let state: Vec<PathBuf> = agent_state_paths(launcher)
                    .iter()
                    .map(|p| self.home.join(p))
                    .collect();
                self.wrap(&program, Vec::new(), root, &state)
            }
            Run::Command(command) => self.wrap(
                Path::new("/bin/sh"),
                vec!["-c".into(), command.clone()],
                root,
                &[],
            ),
            Run::SignIn(launcher) => {
                let args = crate::agent::contract::provider_catalog::remote_sign_in_args(launcher)
                    .ok_or("launcher_unavailable")?;
                let program = self.find(launcher).ok_or("launcher_unavailable")?;
                let state: Vec<PathBuf> = agent_state_paths(launcher)
                    .iter()
                    .map(|p| self.home.join(p))
                    .collect();
                let args = args.iter().map(|arg| (*arg).to_owned()).collect();
                self.wrap(&program, args, root, &state)
            }
        }
    }
}

/// Bridges one session channel to `run` in the folder, until either ends.
#[allow(clippy::too_many_arguments)]
pub async fn bridge(
    execution: Arc<dyn Execution>,
    folders: Arc<dyn Folders>,
    folder: String,
    run: Run,
    pty: Option<Pty>,
    env: Vec<(String, String)>,
    sizes: watch::Receiver<(u16, u16)>,
    channel: Channel<Msg>,
) {
    let (mut read, write) = channel.split();
    let fail = |code: u32, message: &'static str| {
        let write = &write;
        async move {
            let _ = write
                .extended_data_bytes(1, format!("PuppyOne: {message}\r\n").into_bytes())
                .await;
            let _ = write.exit_status(code).await;
            let _ = write.eof().await;
            let _ = write.close().await;
        }
    };
    let Some(grant) = folders.resolve(&folder).filter(|g| g.active) else {
        fail(126, "folder_unavailable").await;
        return;
    };
    let prepared = match execution.prepare(&grant.root, &run) {
        Ok(prepared) => prepared,
        Err(code) => {
            fail(126, code).await;
            return;
        }
    };
    let env: Vec<(String, String)> = prepared.env.iter().cloned().chain(env).collect();
    let (input, inputs) = std::sync::mpsc::channel::<Vec<u8>>();
    let (output, mut outputs) = mpsc::unbounded_channel::<(bool, Vec<u8>)>();
    let (done, mut status) = mpsc::unbounded_channel::<u32>();
    let root = grant.root.clone();
    let spawned = match pty {
        Some(pty) => spawn_pty(prepared, root, env, pty, sizes, inputs, output, done),
        None => spawn_plain(prepared, root, env, inputs, output, done),
    };
    let pid = match spawned {
        Ok(pid) => pid,
        Err(code) => {
            fail(127, code).await;
            return;
        }
    };
    let mut stdin_open = true;
    loop {
        tokio::select! {
            message = read.wait(), if stdin_open => match message {
                Some(ChannelMsg::Data { data }) => {
                    let _ = input.send(data.to_vec());
                }
                Some(ChannelMsg::Eof) => {
                    let _ = input.send(Vec::new());
                    stdin_open = false;
                }
                // The other computer went away: what it started here ends.
                None | Some(ChannelMsg::Close) => {
                    end_group(pid);
                    return;
                }
                _ => {}
            },
            chunk = outputs.recv() => match chunk {
                Some((false, bytes)) => {
                    let _ = write.data_bytes(bytes).await;
                }
                Some((true, bytes)) => {
                    let _ = write.extended_data_bytes(1, bytes).await;
                }
                None => {}
            },
            code = status.recv() => {
                while let Ok(Some((stderr, bytes))) = tokio::time::timeout(
                    std::time::Duration::from_millis(250),
                    outputs.recv(),
                )
                .await
                {
                    let _ = if stderr {
                        write.extended_data_bytes(1, bytes).await
                    } else {
                        write.data_bytes(bytes).await
                    };
                }
                let _ = write.exit_status(code.unwrap_or(1)).await;
                let _ = write.eof().await;
                let _ = write.close().await;
                return;
            }
        }
    }
}

/// Ends a session's whole process group (`stopAll`).
fn end_group(pid: i32) {
    if pid > 0 {
        let _ = crate::platform::process::terminate_pid(pid as u32, true, true);
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_pty(
    prepared: Prepared,
    root: PathBuf,
    env: Vec<(String, String)>,
    pty: Pty,
    mut sizes: watch::Receiver<(u16, u16)>,
    inputs: std::sync::mpsc::Receiver<Vec<u8>>,
    output: mpsc::UnboundedSender<(bool, Vec<u8>)>,
    done: mpsc::UnboundedSender<u32>,
) -> Result<i32, &'static str> {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    let size = |cols: u16, rows: u16| PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    };
    let pair = native_pty_system()
        .openpty(size(pty.cols, pty.rows))
        .map_err(|_| "start_failed")?;
    let mut command = CommandBuilder::new(&prepared.program);
    command.args(&prepared.args);
    command.cwd(&root);
    command.env_clear();
    command.env(
        "TERM",
        if pty.term.is_empty() {
            "xterm-256color"
        } else {
            &pty.term
        },
    );
    for (key, value) in &env {
        command.env(key, value);
    }
    let mut child = pair
        .slave
        .spawn_command(command)
        .map_err(|_| "start_failed")?;
    drop(pair.slave);
    // The pty's child leads its own session, so its group is its pid.
    let pid = child.process_id().map_or(0, |p| p as i32);
    let mut reader = pair.master.try_clone_reader().map_err(|_| "start_failed")?;
    let mut writer = pair.master.take_writer().map_err(|_| "start_failed")?;
    std::thread::spawn(move || {
        let mut buffer = [0u8; 16 * 1024];
        while let Ok(n) = reader.read(&mut buffer) {
            if n == 0 || output.send((false, buffer[..n].to_vec())).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        while let Ok(bytes) = inputs.recv() {
            if bytes.is_empty() || writer.write_all(&bytes).is_err() {
                break;
            }
        }
    });
    let master = pair.master;
    tokio::spawn(async move {
        while sizes.changed().await.is_ok() {
            let (cols, rows) = *sizes.borrow();
            let _ = master.resize(size(cols, rows));
        }
    });
    std::thread::spawn(move || {
        let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
        let _ = done.send(code);
    });
    Ok(pid)
}

fn spawn_plain(
    prepared: Prepared,
    root: PathBuf,
    env: Vec<(String, String)>,
    inputs: std::sync::mpsc::Receiver<Vec<u8>>,
    output: mpsc::UnboundedSender<(bool, Vec<u8>)>,
    done: mpsc::UnboundedSender<u32>,
) -> Result<i32, &'static str> {
    let mut command = crate::platform::process::command(&prepared.program);
    crate::platform::process::isolate(&mut command);
    let mut child = command
        .args(&prepared.args)
        .current_dir(&root)
        .env_clear()
        .envs(env)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|_| "start_failed")?;
    let pid = child.id() as i32;
    let (mut stdin, stdout, stderr) = (
        child.stdin.take().ok_or("start_failed")?,
        child.stdout.take().ok_or("start_failed")?,
        child.stderr.take().ok_or("start_failed")?,
    );
    std::thread::spawn(move || {
        while let Ok(bytes) = inputs.recv() {
            if bytes.is_empty() || stdin.write_all(&bytes).is_err() {
                break;
            }
        }
    });
    let pipe = |mut from: Box<dyn Read + Send>,
                err: bool,
                output: mpsc::UnboundedSender<(bool, Vec<u8>)>| {
        std::thread::spawn(move || {
            let mut buffer = [0u8; 16 * 1024];
            while let Ok(n) = from.read(&mut buffer) {
                if n == 0 || output.send((err, buffer[..n].to_vec())).is_err() {
                    break;
                }
            }
        })
    };
    let out = pipe(Box::new(stdout), false, output.clone());
    let err = pipe(Box::new(stderr), true, output);
    std::thread::spawn(move || {
        let code = child
            .wait()
            .ok()
            .and_then(|s| s.code())
            .map_or(1, |c| c as u32);
        let _ = out.join();
        let _ = err.join();
        let _ = done.send(code);
    });
    Ok(pid)
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use core::prelude::v1::test;

    /// The profile allows writing only the folder, temporaries, caches and
    /// an Agent's own state, and denies the credentials last, so they win.
    #[test]
    fn the_folder_sandbox_writes_only_where_it_may_and_never_reads_credentials() {
        let home = Path::new("/Users/someone");
        let profile = seatbelt_profile(
            Path::new("/work/folder"),
            home,
            &[PathBuf::from(
                "/Users/someone/Library/Application Support/PuppyOne GPUI",
            )],
            &[PathBuf::from("/Users/someone/.codex")],
            &[PathBuf::from("/tmp")],
        )
        .unwrap();
        let allow = profile.find("(allow file-write*").unwrap();
        let deny = profile.find("(deny file-read* file-write*").unwrap();
        assert!(allow < deny);
        assert!(profile[allow..deny].contains("\"/work/folder\""));
        assert!(profile[allow..deny].contains("\"/Users/someone/.codex\""));
        assert!(profile[deny..].contains("\"/Users/someone/.ssh\""));
        assert!(profile[deny..].contains("PuppyOne GPUI"));
        assert!(profile.contains("com.apple.SecurityServer"));
        assert!(seatbelt_profile(Path::new("/a\nb"), home, &[], &[], &[]).is_err());
        let args = bubblewrap_args(Path::new("/work/folder"), home, &[], &[]);
        assert_eq!(&args[..3], ["--ro-bind", "/", "/"]);
        assert_eq!(args.last().map(String::as_str), Some("/work/folder"));
        // No sandbox: nothing runs.
        let none = FolderSandbox {
            mechanism: None,
            home: home.into(),
            app_data: vec![],
            search_path: String::new(),
            temp: vec![],
        };
        assert_eq!(
            none.prepare(Path::new("/work/folder"), &Run::Shell),
            Err("sandbox_unavailable")
        );
    }

    /// `bubblewrapArgs`: everything read-only but the folder, the caches and
    /// the Agent's own state, which are bound writable; credentials are
    /// hidden (a folder under an empty tmpfs, a file under /dev/null); the
    /// program follows "--" and starts in the folder. Each Agent's state is
    /// known; a shell has none.
    #[test]
    fn bubblewrap_binds_the_folder_writable_and_hides_credentials() {
        let temp = tempfile::tempdir().unwrap();
        let home = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
        for dir in [".ssh", ".cache", ".codex", "Notes"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        std::fs::write(home.join(".netrc"), "machine x").unwrap();
        let root = home.join("Notes");
        let args = bubblewrap_args(&root, &home, &[], &[home.join(".codex")]);
        assert_eq!(&args[..4], ["--ro-bind", "/", "/", "--dev"]);
        let pairs = args.join(" ");
        let at = |p: &str| home.join(p).to_string_lossy().into_owned();
        for expected in [
            format!("--bind {0} {0}", at("Notes")),
            format!("--bind {0} {0}", at(".cache")),
            format!("--bind {0} {0}", at(".codex")),
            format!("--tmpfs {}", at(".ssh")),
            format!("--ro-bind /dev/null {}", at(".netrc")),
        ] {
            assert!(pairs.contains(&expected), "{expected} in {pairs}");
        }
        assert_eq!(args[args.len() - 2], "--chdir");
        let sandbox = FolderSandbox {
            mechanism: Some(Mechanism::Bubblewrap(PathBuf::from("/usr/bin/bwrap"))),
            home: home.clone(),
            app_data: vec![],
            search_path: "/usr/bin:/bin".into(),
            temp: vec![],
        };
        let prepared = sandbox.prepare(&root, &Run::Shell).unwrap();
        assert_eq!(prepared.program, Path::new("/usr/bin/bwrap"));
        let dash = prepared.args.iter().position(|a| a == "--").unwrap();
        assert!(prepared.args.len() > dash + 1);
        assert!(prepared.env.iter().any(|(k, v)| k == "HISTFILE"
            && v.ends_with(&format!("puppyone-host-{}.history", std::process::id()))));
        assert!(agent_state_paths("shell").is_empty());
    }

    /// A person at another computer signs this computer's Agent in: the
    /// Agent's own sign-in that needs no browser here, in the folder's
    /// sandbox with the Agent's own state writable (where it keeps what it
    /// signs in with). An Agent without such a sign-in is not started.
    #[test]
    fn an_agent_signs_in_for_another_computer_in_its_sandbox() {
        crate::workspace::hosts::testing::install_fixture_providers();
        let temp = tempfile::tempdir().unwrap();
        let home = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
        let bin = home.join("bin");
        for dir in [".codex", "Notes", "bin"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        for program in ["codex", "pi"] {
            std::fs::write(bin.join(program), "#!/bin/sh\n").unwrap();
        }
        let root = home.join("Notes");
        let sandbox = FolderSandbox {
            mechanism: Some(Mechanism::Bubblewrap(PathBuf::from("/usr/bin/bwrap"))),
            home: home.clone(),
            app_data: vec![],
            search_path: bin.to_string_lossy().into_owned(),
            temp: vec![],
        };
        let prepared = sandbox
            .prepare(&root, &Run::SignIn("codex".into()))
            .unwrap();
        let dash = prepared.args.iter().position(|a| a == "--").unwrap();
        assert_eq!(
            &prepared.args[dash + 1..],
            [
                bin.join("codex").to_string_lossy().into_owned(),
                "login".into(),
                "--device-auth".into(),
            ]
        );
        let state = home.join(".codex").to_string_lossy().into_owned();
        assert!(
            prepared.args[..dash]
                .join(" ")
                .contains(&format!("--bind {state} {state}")),
            "{:?}",
            prepared.args
        );
        assert_eq!(
            sandbox.prepare(&root, &Run::SignIn("pi".into())),
            Err("launcher_unavailable")
        );
    }
}

#[cfg(all(test, target_os = "macos", feature = "native-probes"))]
mod e2e_native_tests {
    use super::*;

    /// On this computer's own sandbox: a command runs in the folder, and
    /// writing outside it or reading a credential is refused.
    #[test]
    fn a_command_in_the_seatbelt_stays_in_its_folder() {
        let mechanism = Mechanism::detect().expect("macOS seatbelt unavailable");
        let temp = tempfile::tempdir().unwrap();
        let home = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
        let root = home.join("folder");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(home.join(".ssh")).unwrap();
        std::fs::write(home.join(".ssh/id_ed25519"), "secret").unwrap();
        let sandbox = FolderSandbox {
            mechanism: Some(mechanism),
            home: home.clone(),
            app_data: vec![],
            search_path: "/usr/bin:/bin".into(),
            // The test's home lives in the temporary directory itself.
            temp: vec![],
        };
        let run = |command: &str| {
            let prepared = sandbox
                .prepare(&root, &Run::Command(command.into()))
                .unwrap();
            std::process::Command::new(&prepared.program)
                .args(&prepared.args)
                .current_dir(&root)
                .output()
                .unwrap()
        };
        assert!(run("echo inside > note.md").status.success());
        assert_eq!(
            std::fs::read_to_string(root.join("note.md")).unwrap(),
            "inside\n"
        );
        assert!(
            !run(&format!("echo outside > {}/escape.md", home.display()))
                .status
                .success()
        );
        assert!(!home.join("escape.md").exists());
        assert!(
            !run(&format!("cat {}/.ssh/id_ed25519", home.display()))
                .status
                .success()
        );
    }
}
