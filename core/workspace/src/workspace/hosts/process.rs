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
    /// Only the cloud owner's execution mode can serve Agent requests without
    /// a guest sandbox. Independent of feature rollout and headless startup.
    pub cloud_owner: bool,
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
            cloud_owner: false,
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
        let sandbox = Mechanism::detect();
        let supported = super::access::FolderAccess::for_host(
            crate::platform::capabilities::Capabilities::probe()
                .host_sharing
                .is_available(),
            sandbox.is_some(),
            options.cloud_owner,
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
mod integration_tests {
    use super::*;

    #[test]
    fn the_login_entry_runs_this_program_as_the_host() {
        let temp = tempfile::tempdir().unwrap();
        let start = Autostart::mac(temp.path(), Path::new("/Applications/Puppy <One>.app/x"));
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

    #[test]
    fn desktop_login_entries_quote_paths_and_preserve_other_installations() {
        let temp = tempfile::tempdir().unwrap();
        let linux = Autostart::xdg(temp.path(), Path::new("/opt/Puppy One/100%/app"));
        assert!(
            linux
                .contents
                .contains(r#"Exec="/opt/Puppy One/100%%/app" --puppyone-host"#)
        );
        assert!(linux.set(true));
        let other = Autostart::xdg(temp.path(), Path::new("/other/app"));
        assert!(!other.set(false));
        assert!(!other.set(true));
        assert!(linux.enabled());
        assert!(!linux.set(false));
        assert!(!Autostart::xdg(temp.path(), Path::new("/bin/foo\nBar")).supported());
        let win = Autostart::windows(Path::new(r"C:\Program Files\PuppyOne\App.exe"));
        assert_eq!(
            win.contents,
            r#""C:\Program Files\PuppyOne\App.exe" --puppyone-host"#
        );
        assert!(!Autostart::windows(Path::new("bad\"path")).supported());
    }

    fn memory_keys() -> super::super::service::Keys {
        Arc::new(|| {
            Box::new(super::super::identity::MemoryKeys::default())
                as Box<dyn super::super::identity::KeyStore>
        })
    }

    /// The desktop's Host shares folders only inside the rollout; a
    /// headless one is started on purpose and always does.
    #[test]
    fn a_host_shares_only_inside_the_rollout() {
        assert!(!shares(true, false));
        assert!(shares(true, true));
        assert!(shares(false, false));
    }

    /// Outside the rollout the Host still runs (this computer's Agents live
    /// in it) but shares nothing: it answers its status, takes pausing and
    /// stopping, ignores the Cloud it is told, refuses every sharing method,
    /// and never connects; the Host process's own methods still answer.
    #[test]
    fn a_host_that_does_not_share_still_answers_and_refuses_sharing() {
        let temp = tempfile::tempdir().unwrap();
        let host = HostService::new(state_dir(temp.path()), vec![], "0.6.0", None, memory_keys(), None);
        host.set_sharing_available(false);
        host.add_methods(Arc::new(|method, _| {
            (method == "modelConnectionsChanged").then(|| Ok(serde_json::json!(true)))
        }));
        let call = |method: &str, params: serde_json::Value| host.call(method, &params);
        assert!(call("status", serde_json::json!({})).is_ok());
        assert_eq!(
            call("configure", serde_json::json!({"apiBase": "https://api.puppyone.ai/api/v1"})),
            Ok(serde_json::Value::Null)
        );
        assert!(call("status", serde_json::json!({})).unwrap()["deployment"].is_null());
        for method in ["identityRegister", "registryRegister", "connect", "stopSharing"] {
            assert_eq!(
                call(method, serde_json::json!({})),
                Err(super::super::service::SHARING_UNAVAILABLE.to_owned()),
                "{method}"
            );
        }
        assert!(call("setPaused", serde_json::json!({"paused": true})).is_ok());
        assert!(call("execStopAll", serde_json::json!({})).is_ok());
        assert_eq!(call("modelConnectionsChanged", serde_json::json!({})), Ok(serde_json::json!(true)));
        host.start();
        assert_eq!(call("status", serde_json::json!({})).unwrap()["state"], "off");
        host.dispose();
    }

    /// A second Host for the same App leaves the one already serving alone.
    #[test]
    fn a_second_host_leaves_the_serving_one_alone() {
        let temp = tempfile::tempdir().unwrap();
        let dir = state_dir(temp.path());
        let host = HostService::new(dir.clone(), vec![], "0.4.0", None, memory_keys(), None);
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
        let second = HostProcessOptions {
            gated: false,
            keys: memory_keys(),
            ..HostProcessOptions::default()
        };
        assert_eq!(run_host(temp.path(), "0.4.0", second), 0);
        // The serving host kept its token: nothing replaced it.
        assert_eq!(
            std::fs::read_to_string(control::paths(&dir).1).unwrap(),
            token
        );
    }
}
