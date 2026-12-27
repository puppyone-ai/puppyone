//! This computer's Agent engine lives in the PuppyOne Server process
//! (ADR-025, decision B): the App starts the Server when it launches, every
//! window reaches the one engine over the local Server socket (so all windows
//! see the same conversations, and turns outlive a window), and the Server
//! answers other computers (Channel 1) from the same engine. A window never
//! starts an engine of its own; when the Server is not there yet it says so
//! and the next try connects.
//!
//! Only tests and development captures run the engine in this process: a
//! capture must leave no Server behind.
use gpui::App;
pub(super) use po_server_runtime::process::{Autostart, ServerLease, claim_reporter, state_dir};
use std::path::{Path, PathBuf};

/// OS integration stays in the platform adapter. Requests and status
/// travel through Client Server Access, including on the local computer.
pub(super) fn launch_background() -> Result<(), String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = crate::platform::process::command(program);
    command
        .arg(po_server_runtime::process::SERVER_ARGUMENT)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::platform::process::detach_daemon_std(&mut command);
    command.spawn().map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn has_state(dir: &Path) -> bool {
    po_server_runtime::service::ServerService::has_state(dir)
}

pub(super) fn request_screen_permission(control: bool) -> bool {
    po_server_screen::permission(control, true)
}

pub(super) fn autostart() -> Option<Autostart> {
    if crate::features::ui_templates::developer_mode() {
        return None;
    }
    let program = std::env::current_exe().ok()?;
    let home = crate::platform::paths::home_dir();
    Some(Autostart::new(&home, &program)).filter(|a| a.supported())
}

/// The Server build this App expects: the one it ships.
pub fn app_version() -> String {
    crate::platform::build_identity::current().version.clone()
}

/// Verified local PuppyOne Server Channel 1 endpoint (`channel1.sock`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalServerEndpoint {
    pub data_dir: PathBuf,
    pub server_version: String,
}

impl LocalServerEndpoint {
    /// Use the same compatibility check for the chat window, directory and
    /// title changes. The connection opens lazily on the caller's worker.
    pub(crate) fn agent_client(&self, root: &Path) -> crate::features::session_ports::AgentClient {
        crate::features::session_ports::AgentClient::local_socket(
            self.data_dir.clone(),
            root.to_string_lossy().into_owned(),
            self.server_version.clone(),
        )
    }

    /// For background discovery after LocalServerConnection connected. LocalSocketTransport
    /// verifies this version on the worker when it opens the socket.
    pub(crate) fn expected() -> Self {
        Self {
            data_dir: crate::platform::paths::server_data_dir(),
            server_version: app_version(),
        }
    }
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

/// Starts (or finds) this computer's Server when the App launches.
pub fn start(cx: &mut App) {
    if in_process() {
        return;
    }
    super::local_server(cx).update(cx, |link, cx| link.ensure(true, cx));
}

/// What a window says while it cannot reach the Server.
pub const UNAVAILABLE: &str = "PuppyOne Server is starting. Try again in a moment.";

/// Verifies this window can reach the local Server's Channel 1 socket. When no
/// compatible Server answers, the App requests a connection and the window
/// is told to try again. Only an absent service may be started.
pub fn connect_window(cx: &mut App) -> Result<LocalServerEndpoint, String> {
    let mut start = false;
    let connected = connect_at(
        &crate::platform::paths::server_data_dir(),
        &app_version(),
        || start = true,
    );
    if start {
        super::local_server(cx).update(cx, |link, cx| link.ensure(true, cx));
    }
    connected
}

/// [`connect_window`] for the Server serving `data_dir`, expected at
/// `version`; `start` is called when the App must find the service.
fn connect_at(
    data_dir: &Path,
    version: &str,
    start: impl FnOnce(),
) -> Result<LocalServerEndpoint, String> {
    let probe = po_client::server_access::connections::runtime()
        .block_on(po_client::server_access::agent_session::probe_local_socket_version(data_dir));
    match probe {
        Ok(welcome) if welcome.compatible(version) => Ok(LocalServerEndpoint {
            data_dir: data_dir.to_path_buf(),
            server_version: welcome.server_version,
        }),
        Ok(_) => {
            start();
            Err(UNAVAILABLE.into())
        }
        Err(error) => {
            po_platform::diagnosticln!("PuppyOne Server unavailable: {error}");
            start();
            Err(UNAVAILABLE.into())
        }
    }
}

/// Gracefully asks the local PuppyOne Server serving `data_dir` to shut down
/// before an in-place application update installs (critical on Windows, where
/// a lingering `--puppyone-server` holds an OS image lock on `puppy-one-rust.exe`).
/// Bounded to a few seconds and safe to call when no Server is running.
pub fn stop_for_update(data_dir: &Path) {
    if in_process() {
        return;
    }
    let dir = po_server_runtime::process::state_dir(data_dir);
    po_client::server_access::connections::runtime().block_on(async move {
        let connect = || {
            po_client::server_access::local::LocalServer::connect(
                &dir,
                std::sync::Arc::new(|_, _| Box::pin(async { Ok(serde_json::Value::Null) })),
                std::sync::Arc::new(|_, _| {}),
            )
        };
        let Ok(Ok(peer)) =
            tokio::time::timeout(std::time::Duration::from_millis(500), connect()).await
        else {
            return;
        };
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            peer.send(po_client::server_access::local::LocalCommand::Shutdown),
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

/// Runs the Server process with the engine: the same composition as the
/// headless `puppyone-server` (the engine with the products, the local Server
/// socket, Channel 1 on the same engine), with this app's data, the
/// keychain and the release gate (which decides only whether it shares
/// folders). Returns the Server's exit code.
pub fn run(data_dir: &Path, version: &str) -> i32 {
    puppyone_server::run_process(&puppyone_server::ServerConfig {
        data_dir: data_dir.to_path_buf(),
        version: version.to_string(),
        deployment: None,
        keys: puppyone_server::KeyStorage::System,
        records: puppyone_server::Records::Local,
        gated: true,
        enrollment: None,
        cli_manifest: None,
    })
}

#[cfg(test)]
#[path = "../../../../../tests/regression/computers/integration/po_app/computers/server_process_tests.rs"]
mod integration_tests;
