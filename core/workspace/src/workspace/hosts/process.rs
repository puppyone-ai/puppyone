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

/// Runs the host for the App whose data is at `app_data` until it is asked
/// to shut down; a second host for the same state leaves at once, and so
/// does any host while the release gate is closed (a login entry an earlier
/// build wrote keeps starting it).
pub fn run(app_data: &Path, app_version: &str) -> i32 {
    run_with_agent_executor(app_data, app_version, None)
}

/// Runs PuppyOne Host with an optional composition-root Channel 1
/// [`super::agent_session::HostAgentExecutor`] (driving `po-agent` runtimes).
pub fn run_with_agent_executor(
    app_data: &Path,
    app_version: &str,
    executor: Option<Arc<dyn super::agent_session::HostAgentExecutor>>,
) -> i32 {
    run_host(
        app_data,
        app_version,
        HostProcessOptions {
            executor,
            ..HostProcessOptions::default()
        },
    )
}

/// How a Host process is put together. The desktop's Host keeps its device
/// keys in the system keychain and learns its Cloud from the App; a
/// headless Host (a cloud computer) keeps them in files and is told its
/// Cloud when it starts.
pub struct HostProcessOptions {
    /// Where device keys live.
    pub keys: Keys,
    /// Channel 1's Agent executor (the Agent engine in this process).
    pub executor: Option<Arc<dyn super::agent_session::HostAgentExecutor>>,
    /// The Cloud deployment to configure at start (`configure(apiBase)`).
    pub deployment: Option<String>,
    /// The Cloud's device gateway (tests pass their own).
    pub gateways: Option<super::service::Gateways>,
    /// Whether the release gate ([`super::AVAILABLE`]) decides: the desktop's
    /// Host obeys it; a headless Host is started on purpose.
    pub gated: bool,
    /// Told the Host's service once it exists (before it starts), for the
    /// parts of the process that ask it who is signed in.
    pub started: Option<Box<dyn FnOnce(&Arc<HostService>) + Send>>,
}

impl Default for HostProcessOptions {
    fn default() -> Self {
        Self {
            keys: keys(),
            executor: None,
            deployment: None,
            gateways: None,
            gated: true,
            started: None,
        }
    }
}

/// Runs a Host process for `app_data` until it is asked to shut down (over
/// its control socket); a second Host for the same state leaves at once.
pub fn run_host(app_data: &Path, app_version: &str, options: HostProcessOptions) -> i32 {
    if options.gated && !super::AVAILABLE {
        return 0;
    }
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
        if let Some(executor) = options.executor {
            host.set_agent_executor(executor);
        }
        if let Some(started) = options.started {
            started(&host);
        }
        let starting = host.clone();
        let deployment = options.deployment;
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
        tokio::select! {
            _ = stopped.recv() => {}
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
mod integration_tests {
    use super::*;

    #[test]
    fn the_login_entry_runs_this_program_as_the_host() {
        let temp = tempfile::tempdir().unwrap();
        let start = Autostart::new(temp.path(), Path::new("/Applications/Puppy <One>.app/x"));
        let plist = &start.contents;
        assert!(plist.contains("<string>--puppyone-host</string>"));
        assert!(plist.contains("Puppy &lt;One&gt;"));
        if start.supported() {
            assert!(!start.enabled());
            assert!(start.set(true));
            assert!(start.enabled());
            assert!(!start.set(false));
        }
        assert_eq!(state_dir(Path::new("/d")), Path::new("/d/host-service"));
    }

    /// The release gate as `available` says, whatever this build's is.
    fn run_gated(
        app_data: &Path,
        app_version: &str,
        available: bool,
        executor: Option<Arc<dyn super::super::agent_session::HostAgentExecutor>>,
    ) -> i32 {
        if !available {
            return 0;
        }
        run_host(
            app_data,
            app_version,
            HostProcessOptions {
                executor,
                gated: false,
                ..HostProcessOptions::default()
            },
        )
    }

    /// Outside the rollout a login entry an earlier build wrote starts
    /// nothing; inside it, a second host for the same App leaves the one
    /// already serving alone.
    #[test]
    fn a_host_starts_only_in_the_rollout_and_only_once() {
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(run_gated(temp.path(), "0.4.0", false, None), 0);
        assert!(!state_dir(temp.path()).exists());
        let dir = state_dir(temp.path());
        let host = HostService::new(
            dir.clone(),
            vec![],
            "0.4.0",
            None,
            Arc::new(|| {
                Box::new(super::super::identity::MemoryKeys::default())
                    as Box<dyn super::super::identity::KeyStore>
            }),
            None,
        );
        let runtime = super::super::remote::runtime();
        let (stop, _stopped) = tokio::sync::mpsc::unbounded_channel();
        runtime.spawn(control::serve(dir.clone(), host, stop));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let (socket_path, token_path) = control::paths(&dir);
        while !socket_path.exists() || !token_path.exists() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let token = std::fs::read_to_string(control::paths(&dir).1).unwrap();
        assert_eq!(run_gated(temp.path(), "0.4.0", true, None), 0);
        // The serving host kept its token: nothing replaced it.
        assert_eq!(
            std::fs::read_to_string(control::paths(&dir).1).unwrap(),
            token
        );
    }
}
