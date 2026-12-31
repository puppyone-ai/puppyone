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
mod scoped;

use std::path::{Path, PathBuf};

/// What a client asked to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    /// The person's own shell, with a pty.
    Shell,
    /// `puppyone-agent <launcher>`, with a pty.
    Agent(String),
    /// One command for `/bin/sh -c`, binary safe, without a pty.
    Command(String),
    /// Only assigned by the Server for a single-use Computer credential.
    Scoped(String),
    /// `puppyone-agent <launcher> --sign-in`, with a pty: the Agent's own
    /// sign-in for a person at another computer
    /// ([`provider_catalog::remote_sign_in_args`](po_contracts::agent::contract::provider_catalog::remote_sign_in_args)).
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
/// The Server's execution service: what `run` in the folder at `root` starts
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
    po_contracts::agent::contract::provider_catalog::credential_dirs(launcher)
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
        Self::with_mechanism(Mechanism::detect(), home, app_data, search_path)
    }
    pub fn with_mechanism(
        mechanism: Option<Mechanism>,
        home: PathBuf,
        app_data: Vec<PathBuf>,
        search_path: String,
    ) -> Self {
        Self {
            mechanism,
            home,
            app_data,
            search_path,
            temp: vec![std::env::temp_dir(), "/private/tmp".into(), "/tmp".into()],
        }
    }
    /// Wrap a local login shell in the folder sandbox. WSL always resolves
    /// its own shell inside the configured distribution.
    pub fn login_shell(&self, root: &Path, shell: &Path) -> Result<Prepared, &'static str> {
        if matches!(self.mechanism, Some(Mechanism::Wsl(_))) {
            return self.prepare_wsl(root, "sh", &["-i".into()], &[]);
        }
        // Seatbelt and bubblewrap always use Unix paths, including when
        // their command lines are assembled on a Windows test runner.
        if !shell.starts_with("/") {
            return Err("launcher_unavailable");
        }
        self.wrap(shell, vec!["-l".into()], root, &[])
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
    /// `root` (the folder Git adapter).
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
            if !po_contracts::agent::contract::provider_catalog::is_agent_launcher(launcher) {
                return Err("launcher_unavailable");
            }
            return self.prepare_wsl(root, launcher, &args, &agent_state_paths(launcher));
        }
        let state: Vec<PathBuf> = agent_state_paths(launcher)
            .iter()
            .map(|p| self.home.join(p))
            .collect();
        let mut prepared = self.wrap(program, args, root, &state)?;
        prepared.env.push((
            crate::platform::process::MANAGED_AGENT_ENV.into(),
            "1".into(),
        ));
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
                Run::Scoped(command) => self.prepare_scoped(root, command),
                Run::Shell => self.prepare_wsl(root, "sh", &["-i".into()], &[]),
                Run::Command(command) => {
                    self.prepare_wsl(root, "sh", &["-c".into(), command.clone()], &[])
                }
                Run::Agent(launcher) | Run::SignIn(launcher) => {
                    if !po_contracts::agent::contract::provider_catalog::is_agent_launcher(launcher) {
                        return Err("launcher_unavailable");
                    }
                    let args = if matches!(run, Run::SignIn(_)) {
                        po_contracts::agent::contract::provider_catalog::remote_sign_in_args(launcher)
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
            Run::Scoped(command) => self.prepare_scoped(root, command),
            Run::Shell => self.login_shell(root, Path::new("/bin/sh")),
            Run::Agent(launcher) => {
                let program = self.find(launcher).ok_or("launcher_unavailable")?;
                let state: Vec<PathBuf> = agent_state_paths(launcher)
                    .iter()
                    .map(|p| self.home.join(p))
                    .collect();
                let mut prepared = self.wrap(&program, Vec::new(), root, &state)?;
                prepared.env.push((
                    crate::platform::process::MANAGED_AGENT_ENV.into(),
                    "1".into(),
                ));
                Ok(prepared)
            }
            Run::Command(command) => self.wrap(
                Path::new("/bin/sh"),
                vec!["-c".into(), command.clone()],
                root,
                &[],
            ),
            Run::SignIn(launcher) => {
                let args = po_contracts::agent::contract::provider_catalog::remote_sign_in_args(launcher)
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

/// A cloud computer belongs to its owner alone, so the machine itself is the
/// sandbox and it has no other. All that runs here for its owner is an Agent's
/// own sign-in; everything else still needs a [`FolderSandbox`].
pub struct OwnerSignIn {
    /// Where an Agent's launcher is found, in order.
    pub search_dirs: Vec<PathBuf>,
}
impl Execution for OwnerSignIn {
    fn prepare(&self, _root: &Path, run: &Run) -> Result<Prepared, &'static str> {
        use crate::platform::process;
        let Run::SignIn(launcher) = run else {
            return Err("sandbox_unavailable");
        };
        let sign_in = po_contracts::agent::contract::provider_catalog::remote_sign_in_args(launcher)
            .ok_or("launcher_unavailable")?;
        let program = self
            .search_dirs
            .iter()
            .flat_map(|dir| process::executable_candidates(dir, launcher))
            .find(|path| path.is_file())
            .ok_or("launcher_unavailable")?;
        let (program, mut args) = process::batch_invocation(&program);
        args.extend(sign_in.iter().map(|arg| (*arg).to_owned()));
        Ok(Prepared {
            program,
            args,
            env: process::clean_environment(),
        })
    }
}
