//! This computer's Agent engine lives in the PuppyOne Host process
//! (ADR-025, decision B): the App starts the Host when it launches, every
//! window reaches the one engine over the local Host socket (so all windows
//! see the same conversations, and turns outlive a window), and the Host
//! answers other computers (Channel 1) from the same engine. A window never
//! starts an engine of its own; when the Host is not there yet it says so
//! and the next try connects.
//!
//! Only tests and development captures run the engine in this process: a
//! capture must leave no Host behind.
use gpui::App;
use std::path::{Path, PathBuf};

/// The Host build this App expects: the one it ships.
pub fn app_version() -> String {
    crate::platform::build_identity::current().version.clone()
}

/// Verified local PuppyOne Host Channel 1 endpoint (`channel1.sock`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalHostEndpoint {
    pub data_dir: PathBuf,
    pub host_version: String,
}

impl LocalHostEndpoint {
    /// For background discovery after HostLink connected. LocalSocketTransport
    /// verifies this version on the worker when it opens the socket.
    pub(crate) fn expected() -> Self {
        Self { data_dir: crate::platform::data_dir(), host_version: app_version() }
    }
}

/// Whether a running Host is the build this App ships (an App update
/// replaces an older Host).
pub fn same_build(host_version: &str, app_version: &str) -> bool {
    host_version.trim() == app_version.trim()
}

/// Whether this process runs the engine itself: tests and development
/// captures only.
pub fn in_process() -> bool {
    cfg!(test) || capture_run()
}

#[cfg(feature = "dev-capture")]
fn capture_run() -> bool {
    std::env::var_os("PUPPYONE_SCREENSHOT").is_some()
}
#[cfg(not(feature = "dev-capture"))]
fn capture_run() -> bool {
    false
}

/// Starts (or finds) this computer's Host when the App launches.
pub fn start(cx: &mut App) {
    if in_process() {
        return;
    }
    super::host_link(cx).update(cx, |link, cx| link.ensure(true, cx));
}

/// What a window says while it cannot reach the Host.
pub const UNAVAILABLE: &str = "PuppyOne Host is starting. Try again in a moment.";

/// Verifies this window can reach the local Host's Channel 1 socket. When no
/// Host of this build answers, the App starts (or replaces) it and the window
/// is told to try again.
pub fn connect_window(cx: &mut App) -> Result<LocalHostEndpoint, String> {
    let mut start = false;
    let connected = connect_at(&crate::platform::data_dir(), &app_version(), || {
        start = true
    });
    if start {
        super::host_link(cx).update(cx, |link, cx| link.ensure(true, cx));
    }
    connected
}

/// [`connect_window`] for the Host serving `data_dir`, expected at
/// `version`; `start` is called when the App must start (or replace) it.
fn connect_at(
    data_dir: &Path,
    version: &str,
    start: impl FnOnce(),
) -> Result<LocalHostEndpoint, String> {
    let probe = crate::workspace::hosts::remote::runtime().block_on(
        crate::workspace::hosts::agent_session::probe_local_socket_version(data_dir),
    );
    match probe {
        Ok(welcome) if same_build(&welcome.host_version, version) => Ok(LocalHostEndpoint {
            data_dir: data_dir.to_path_buf(),
            host_version: welcome.host_version,
        }),
        Ok(_) => {
            start();
            Err(UNAVAILABLE.into())
        }
        Err(error) => {
            po_platform::diagnosticln!("PuppyOne Host engine unavailable: {error}");
            start();
            Err(UNAVAILABLE.into())
        }
    }
}

/// Gracefully asks the local PuppyOne Host serving `data_dir` to shut down
/// before an in-place application update installs (critical on Windows, where
/// a lingering `--puppyone-host` holds an OS image lock on `puppy-one-rust.exe`).
/// Bounded to a few seconds and safe to call when no Host is running.
pub fn stop_for_update(data_dir: &Path) {
    if in_process() {
        return;
    }
    let dir = crate::workspace::hosts::process::state_dir(data_dir);
    crate::workspace::hosts::remote::runtime().block_on(async move {
        let connect = || {
            crate::workspace::hosts::control::connect(
                &dir,
                "desktop",
                std::sync::Arc::new(|_, _| Box::pin(async { Ok(serde_json::Value::Null) })),
                std::sync::Arc::new(|_, _| {}),
                || {},
            )
        };
        let Ok(Ok(peer)) =
            tokio::time::timeout(std::time::Duration::from_millis(500), connect()).await
        else {
            return;
        };
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            peer.call("shutdown", serde_json::json!({})),
        )
        .await;
        for _ in 0..20 {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            if !matches!(
                tokio::time::timeout(std::time::Duration::from_millis(200), connect()).await,
                Ok(Ok(_))
            ) {
                break;
            }
        }
    });
}

/// Runs the Host process with the engine: the same composition as the
/// headless `puppyone-host` (the engine with the products, the local Host
/// socket, Channel 1 on the same engine), with this app's data, the
/// keychain and the release gate (which decides only whether it shares
/// folders). Returns the Host's exit code.
pub fn run(data_dir: &Path, version: &str) -> i32 {
    puppyone_host::run_process(&puppyone_host::HostConfig {
        data_dir: data_dir.to_path_buf(),
        version: version.to_string(),
        deployment: None,
        keys: puppyone_host::KeyStorage::System,
        records: puppyone_host::Records::Local,
        gated: true,
        enrollment: None,
        cli_manifest: None,
    })
}

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/integration/po_app/hosts/host_engine_tests.rs"]
mod integration_tests;
