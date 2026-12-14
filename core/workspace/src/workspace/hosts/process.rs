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

/// Where device keys live on this computer.
pub fn keys() -> Keys {
    Arc::new(|| Box::new(super::identity::Keychain) as Box<dyn KeyStore>)
}

/// Callback invoked once a [`HostService`] has been created (before it starts).
pub type HostStartedCallback = Box<dyn FnOnce(&Arc<HostService>) + Send>;

/// How a Host process is put together. The desktop's Host keeps its device
/// keys in the system keychain and learns its Cloud from the App; a
/// headless Host (a cloud computer) keeps them in files and is told its
/// Cloud when it starts.
pub struct HostProcessOptions {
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
            keys: keys(),
            channel1: None,
            deployment: None,
            gateways: None,
            gated: true,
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
        let host = HostService::new(
            dir.clone(),
            vec![app_data.to_path_buf()],
            app_version,
            options.gateways,
            options.keys,
            Mechanism::detect(),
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
/// The login entry of this installation.
pub struct Autostart {
    pub entry: Option<PathBuf>,
    pub contents: String,
}
impl Autostart {
    pub fn new(home: &Path, program: &Path) -> Self {
        use crate::platform::conventions::{Conventions, StartAtLoginMechanism};
        let entry = match Conventions::current().start_at_login_mechanism {
            StartAtLoginMechanism::LaunchAgent => Some(
                home.join("Library/LaunchAgents")
                    .join(format!("{LAUNCH_AGENT_LABEL}.plist")),
            ),
            StartAtLoginMechanism::Unsupported => None,
        };
        Self {
            entry,
            contents: launch_agent(program),
        }
    }
    pub fn supported(&self) -> bool {
        self.entry.is_some()
    }
    /// On only when the entry is this installation's, unchanged.
    pub fn enabled(&self) -> bool {
        self.entry
            .as_ref()
            .and_then(|e| std::fs::read_to_string(e).ok())
            .is_some_and(|text| text == self.contents)
    }
    /// Turning it off only removes the login entry; a running host keeps
    /// sharing until it is stopped from the App.
    pub fn set(&self, on: bool) -> bool {
        let Some(entry) = &self.entry else {
            return false;
        };
        if on {
            if let Some(dir) = entry.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(entry, &self.contents);
        } else {
            let _ = std::fs::remove_file(entry);
        }
        self.enabled()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/integration/po_workspace/hosts/process.rs"]
mod integration_tests;
