//! PuppyOne Host as its own process (`electron-main.mjs`, `launcher.mjs`,
//! `autostart.mjs`): the same program started with `--puppyone-host`, with
//! no windows, keeping its state beside the App's, never inside it. It keeps
//! sharing after the App quits; the person may start it at login.
use super::{
    control,
    exec::Mechanism,
    identity::KeyStore,
    service::{HostService, Keys},
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// The argument that starts this program as the host instead of the App.
pub const HOST_ARGUMENT: &str = "--puppyone-host";
/// The login entry's label (a per-user LaunchAgent).
pub const LAUNCH_AGENT_LABEL: &str = "ai.puppyone.gpui.host";

/// `hostServiceStateDir`: the host's own state, beside the App's.
pub fn state_dir(app_data: &Path) -> PathBuf {
    app_data.join("host-service")
}

/// Exclusive ownership of a local Host role. During concurrent subprocess
/// launches a fork can briefly retain a duplicate of the descriptor. Release
/// the lock at handoff even if that duplicate has not reached exec yet.
#[must_use]
pub struct HostLease(std::fs::File, Option<std::fs::File>);

impl Drop for HostLease {
    fn drop(&mut self) {
        let _ = self.0.unlock();
        if let Some(owner) = &self.1 {
            let _ = owner.unlock();
        }
    }
}

/// The OS releases this lock on exit, including after a crash. Keep the
/// handle alive through socket cleanup. A concurrent launcher simply attaches.
pub fn claim_host(root: &Path) -> std::io::Result<Option<HostLease>> {
    claim_profile(root, &crate::platform::paths::host_identity_root(root))
}

fn claim_profile(root: &Path, identity_root: &Path) -> std::io::Result<Option<HostLease>> {
    // Preserve the physical lock for old binaries. The logical lease spans
    // a profile switch, before any new engine or IPC listener can start.
    let Some(owner) = lock_file(identity_root, "host-profile.lock")? else {
        return Ok(None);
    };
    Ok(lock_file(&state_dir(root), "host-process.lock")?.map(|file| HostLease(file, Some(owner))))
}

/// Only the elected signed-in desktop publishes engine observations.
/// Standby clients can take over when it quits or signs out.
pub fn claim_reporter(dir: &Path) -> std::io::Result<Option<HostLease>> {
    Ok(lock_file(dir, "status-reporter.lock")?.map(|file| HostLease(file, None)))
}

fn lock_file(dir: &Path, name: &str) -> std::io::Result<Option<std::fs::File>> {
    crate::platform::fs::create_private_dir_all(dir)?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(name))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

/// Where device keys live on this computer.
pub fn keys() -> Keys {
    Arc::new(|| Box::new(super::identity::Keychain) as Box<dyn KeyStore>)
}

/// Callback invoked once a [`HostService`] has been created (before it starts).
pub type HostStartedCallback = Box<dyn FnOnce(&Arc<HostService>) + Send>;

/// Hooks into the shared wire protocol. Only the binary chooses implementations.
pub type GitFactory = fn(Arc<super::exec::FolderSandbox>) -> Option<Arc<super::git::GitService>>;
pub type TerminalFactory = fn(Arc<super::exec::FolderSandbox>) -> Arc<dyn super::exec::Execution>;
pub type FilesControl =
    fn(&HostService, &str, &serde_json::Value) -> Result<serde_json::Value, String>;

#[derive(Clone, Copy)]
pub struct FilesModule {
    pub available: fn() -> bool,
    pub control: FilesControl,
}

#[derive(Clone, Default)]
pub struct HostModules {
    pub host_version: Option<&'static str>,
    pub execute: Option<Arc<dyn super::exec::Execution>>,
    pub files: Option<FilesModule>,
    pub git: Option<GitFactory>,
    pub terminal: Option<TerminalFactory>,
    pub screen: Option<super::screen::Factory>,
    pub agent_runtime: bool,
}

impl HostModules {
    pub fn profile(&self) -> &'static str {
        match (
            self.files.is_some(),
            self.git.is_some(),
            self.screen.is_some(),
            self.terminal.is_some(),
            self.agent_runtime,
        ) {
            (false, false, true, false, false) if self.execute.is_none() => "screen-only",
            (false, false, false, false, false) if self.execute.is_some() => "execute-only",
            (true, true, true, true, false) => "human-agent",
            (true, true, true, true, true) => "full",
            _ => "custom",
        }
    }

    /// Installed services are not grants. The effective folder capabilities
    /// also need a functioning platform backend and the owner's approval.
    pub fn installed(&self) -> Vec<&'static str> {
        [
            ("execute", self.execute.is_some()),
            ("files", self.files.is_some()),
            ("git", self.git.is_some()),
            ("screen", self.screen.is_some()),
            ("terminal", self.terminal.is_some()),
            ("agent-runtime", self.agent_runtime),
        ]
        .into_iter()
        .filter_map(|(name, on)| on.then_some(name))
        .collect()
    }

    pub fn valid(&self) -> bool {
        if self.files.is_some() {
            return self.execute.is_some();
        }
        (self.execute.is_some() || self.screen.is_some())
            && self.git.is_none()
            && self.terminal.is_none()
            && !self.agent_runtime
    }

    pub fn folder_access(
        &self,
        authority: super::access::AgentAuthority,
        sandbox: bool,
        channel1: bool,
    ) -> super::access::FolderAccess {
        let Some(files) = self.files else {
            return Default::default();
        };
        let mut access = super::access::FolderAccess::for_host(
            (files.available)(),
            sandbox,
            authority,
            channel1 && self.agent_runtime,
        );
        access.execution.git &= self.git.is_some();
        access.execution.terminal &= self.terminal.is_some();
        access
    }
}

/// How a Host process is put together. The desktop's Host keeps its device
/// keys in the system keychain and learns its Cloud from the App; a
/// headless Host (a cloud computer) keeps them in files and is told its
/// Cloud when it starts.
pub struct HostProcessOptions {
    pub modules: HostModules,
    /// Where device keys live.
    pub keys: Keys,
    /// The Host's Channel 1 endpoint.
    pub channel1: Option<Arc<dyn super::agent_session::Channel1Handler>>,
    /// The Cloud deployment to configure at start (`configure(apiBase)`).
    pub deployment: Option<String>,
    /// The Cloud's device gateway (tests pass their own).
    pub gateways: Option<super::service::Gateways>,
    /// Whether the release gate ([`super::AVAILABLE`]) decides: the desktop's
    /// Host obeys it; a headless Host is started on purpose.
    pub gated: bool,
    /// Chosen together with the Channel 1 driver by the Host executable.
    pub agent_authority: super::access::AgentAuthority,
    /// Told the Host's service once it exists (before it starts), for the
    /// parts of the process that ask it who is signed in.
    pub started: Option<HostStartedCallback>,
    /// Whether an operating-system stop request (SIGTERM, Ctrl-C, ...) shuts
    /// the Host down like a `shutdown` over its control socket. Only a
    /// process that is the Host sets it; a test running a Host in its own
    /// process leaves the test process's signals alone.
    pub stop_on_signals: bool,
}

impl Default for HostProcessOptions {
    fn default() -> Self {
        Self {
            modules: HostModules::default(),
            keys: keys(),
            channel1: None,
            deployment: None,
            gateways: None,
            gated: true,
            agent_authority: Default::default(),
            started: None,
            stop_on_signals: false,
        }
    }
}

/// Runs a Host process for `app_data` until it is asked to shut down (over
/// its control socket, or by the operating system when
/// [`HostProcessOptions::stop_on_signals`]); a second Host for the same
/// state leaves at once.
/// Without the release gate ([`super::AVAILABLE`]) a gated Host still runs
/// (it serves this computer's own Agents), but never shares a folder.
pub fn run_host(app_data: &Path, app_version: &str, options: HostProcessOptions) -> i32 {
    if (!options.modules.agent_runtime && options.channel1.is_some())
        || (options.modules.files.is_none()
            && (!options.gated
                || options.agent_authority != super::access::AgentAuthority::PersonalOwner))
    {
        po_platform::diagnosticln!("Incompatible deployment or Channel 1 configuration");
        return 2;
    }
    let sharing = shares(options.gated, super::AVAILABLE);
    let dir = state_dir(app_data);
    let runtime = super::remote::runtime();
    runtime.block_on(async move {
        let probe = control::connect(
            &dir,
            "client",
            Arc::new(|_, _| Box::pin(async { Err("no".into()) })),
            Arc::new(|_, _| {}),
            || {},
        )
        .await;
        if probe.is_ok() {
            return 0;
        }
        if !options.modules.valid() {
            po_platform::diagnosticln!("Invalid Host module configuration");
            return 2;
        }
        let sandbox = (options.modules.git.is_some()
            || options.modules.terminal.is_some()
            || options.modules.agent_runtime)
            .then(Mechanism::detect)
            .flatten();
        let supported = options.modules.folder_access(
            options.agent_authority,
            sandbox.is_some(),
            options.channel1.is_some(),
        );
        let host = HostService::with_access(
            dir.clone(),
            vec![app_data.to_path_buf()],
            app_version,
            options.gateways,
            options.keys,
            sandbox,
            supported,
            options.agent_authority,
            options.modules,
        );
        host.set_sharing_available(sharing);
        if let Some(executor) = options.channel1 {
            host.set_channel1(executor);
        }
        if let Some(started) = options.started {
            started(&host);
        }
        let starting = host.clone();
        let deployment = options.deployment.filter(|_| sharing);
        let _ = tokio::task::spawn_blocking(move || {
            starting.start();
            if let Some(api) = deployment
                && let Err(error) = starting.configure(&api)
            {
                po_platform::diagnosticln!("PuppyOne Host could not use {api}: {error}");
            }
        })
        .await;
        // `powerMonitor`: sleep drops the device connection, waking
        // reconnects at once.
        let power = Arc::downgrade(&host);
        crate::platform::power::watch(move |event| {
            if let Some(host) = power.upgrade() {
                match event {
                    crate::platform::power::Event::Suspend => host.suspend(),
                    crate::platform::power::Event::Wake => host.wake(),
                }
            }
        });
        let (stop, mut stopped) = tokio::sync::mpsc::unbounded_channel();
        let serving = tokio::spawn(control::serve(dir.clone(), host.clone(), stop));
        let stop_on_signals = options.stop_on_signals;
        let asked_by_system = async move {
            if stop_on_signals {
                crate::platform::process::stop_requested().await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            _ = stopped.recv() => {}
            _ = asked_by_system => {}
            served = serving => {
                if let Ok(Err(error)) = served {
                    po_platform::diagnosticln!("PuppyOne Host failed to start: {error}");
                    return 1;
                }
            }
        }
        host.dispose();
        let (socket, token) = control::paths(&dir);
        let _ = std::fs::remove_file(socket);
        let _ = std::fs::remove_file(token);
        0
    })
}

/// Whether a Host shares folders: a gated one (the desktop's) only inside
/// the rollout.
fn shares(gated: bool, available: bool) -> bool {
    !gated || available
}

/// `launchAgentPlist`: run this program as the host at login.
pub fn launch_agent(program: &Path) -> String {
    let xml = |value: &str| {
        value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LAUNCH_AGENT_LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string>
    <string>{HOST_ARGUMENT}</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>ProcessType</key>
  <string>Background</string>
  <key>LimitLoadToSessionType</key>
  <string>Aqua</string>
</dict>
</plist>
"#,
        xml(&program.to_string_lossy())
    )
}
/// Login entries are constructed for one installation. Never remove or
/// replace a different installation's entry from this application's settings.
pub struct Autostart {
    entry: Option<PathBuf>,
    contents: String,
    windows: bool,
}
impl Autostart {
    pub fn new(home: &Path, program: &Path) -> Self {
        use crate::platform::conventions::{Conventions, StartAtLoginMechanism};
        match Conventions::current().start_at_login_mechanism {
            StartAtLoginMechanism::LaunchAgent => Self::mac(home, program),
            StartAtLoginMechanism::Xdg => {
                let config = std::env::var_os("XDG_CONFIG_HOME")
                    .map(PathBuf::from)
                    .filter(|dir| dir.is_absolute())
                    .unwrap_or_else(|| home.join(".config"));
                Self::xdg(&config, program)
            }
            StartAtLoginMechanism::WindowsRun => Self::windows(program),
            StartAtLoginMechanism::Unsupported => Self::unsupported(),
        }
    }

    fn unsupported() -> Self {
        Self {
            entry: None,
            contents: String::new(),
            windows: false,
        }
    }

    fn mac(home: &Path, program: &Path) -> Self {
        Self {
            entry: Some(
                home.join("Library/LaunchAgents")
                    .join(format!("{LAUNCH_AGENT_LABEL}.plist")),
            ),
            contents: launch_agent(program),
            windows: false,
        }
    }

    fn xdg(config: &Path, program: &Path) -> Self {
        let Some(path) = program
            .to_str()
            .filter(|p| p.starts_with('/') && !p.chars().any(char::is_control))
        else {
            return Self::unsupported();
        };
        // Exec quoting precedes the desktop entry's string escaping.
        let mut escaped = String::new();
        for c in path.chars() {
            match c {
                '%' => escaped.push('%'),
                '"' | '`' | '$' | '\\' => escaped.push_str("\\\\"),
                _ => {}
            }
            if c == '\\' {
                escaped.push_str("\\\\");
            } else {
                escaped.push(c);
            }
        }
        Self {
            entry: Some(
                config
                    .join("autostart")
                    .join(format!("{LAUNCH_AGENT_LABEL}.desktop")),
            ),
            contents: format!(
                "[Desktop Entry]\nType=Application\nName=PuppyOne Host\nExec=\"{escaped}\" {HOST_ARGUMENT}\nTerminal=false\n"
            ),
            windows: false,
        }
    }

    fn windows(program: &Path) -> Self {
        let Some(path) = program
            .to_str()
            .filter(|p| !p.contains('"') && !p.chars().any(char::is_control))
        else {
            return Self::unsupported();
        };
        let contents = format!("\"{path}\" {HOST_ARGUMENT}");
        if contents.encode_utf16().count() >= 260 {
            return Self::unsupported();
        }
        Self {
            entry: None,
            contents,
            windows: true,
        }
    }

    pub fn supported(&self) -> bool {
        self.entry.is_some() || self.windows
    }

    pub fn enabled(&self) -> bool {
        if self.windows {
            return crate::platform::host_login::enabled(&self.contents);
        }
        self.entry
            .as_ref()
            .and_then(|e| std::fs::read_to_string(e).ok())
            .is_some_and(|text| text == self.contents)
    }

    pub fn set(&self, on: bool) -> bool {
        if self.windows {
            return crate::platform::host_login::set(&self.contents, on);
        }
        let Some(entry) = &self.entry else {
            return false;
        };
        if on && !entry.exists() {
            let _ = super::identity::save_private(entry, self.contents.as_bytes());
        } else if !on && self.enabled() {
            let _ = std::fs::remove_file(entry);
        }
        self.enabled()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/integration/po_workspace/hosts/process.rs"]
mod integration_tests;
