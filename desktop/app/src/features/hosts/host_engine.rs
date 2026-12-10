//! The Agent engine in the PuppyOne Host process (Host migration step 4),
//! switched on with `PUPPYONE_HOST_ENGINE=1` and off by default.
//!
//! When it is on, the Host process (`--puppyone-host`) owns this computer's
//! only Agent engine: it serves the windows over the local Host socket and
//! answers other computers (Channel 1) from the same engine. A window
//! connects to that socket first and falls back to its own in-process engine
//! only when no Host answers.
use crate::agent::host::agent_host::{AgentHostHandle, AgentHostOptions};
use std::path::Path;
use std::time::Duration;

/// The switch (`1` turns it on).
pub const HOST_ENGINE_ENV: &str = "PUPPYONE_HOST_ENGINE";

/// How long quitting the Host waits for sessions and processes to drain.
const QUIT_DRAIN: Duration = Duration::from_secs(10);

/// Whether the Host process owns the Agent engine.
pub fn enabled() -> bool {
    switched_on(std::env::var(HOST_ENGINE_ENV).ok().as_deref())
}

fn switched_on(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.trim() == "1")
}

/// This window's connection to the Host's engine, when the switch is on and
/// a Host answers.
#[cfg(unix)]
pub fn connect_window() -> Option<po_session::features::session_ports::local::HostConnection> {
    if !enabled() {
        return None;
    }
    let client = format!("puppyone-desktop/{}", env!("CARGO_PKG_VERSION"));
    match po_session::features::session_ports::local::HostConnection::connect(
        &crate::platform::data_dir(),
        &client,
    ) {
        Ok(connection) => Some(connection),
        Err(error) => {
            po_platform::diagnosticln!(
                "PuppyOne Host engine unavailable, using this window's own engine: {error}"
            );
            None
        }
    }
}

/// Runs the Host process with the engine: the engine starts, the Host
/// socket opens, and Channel 1 drives the same engine. Returns the Host's
/// exit code.
pub fn run(data_dir: &Path, version: &str) -> i32 {
    let handle = match AgentHostHandle::start_production(AgentHostOptions {
        user_data_path: data_dir.to_path_buf(),
        app_version: version.to_string(),
        executable_path: std::env::current_exe()
            .ok()
            .map(|path| path.to_string_lossy().into_owned()),
        ..AgentHostOptions::default()
    }) {
        Ok(handle) => handle,
        Err(error) => {
            po_platform::diagnosticln!("PuppyOne Host could not start its Agent engine: {error}");
            return 1;
        }
    };
    #[cfg(unix)]
    let serving = match crate::agent::host::host_server::HostServer::new(handle.clone(), version)
        .listen(data_dir)
    {
        Ok(serving) => serving,
        Err(error) => {
            // Another Host already serves this data directory.
            po_platform::diagnosticln!("PuppyOne Host engine not started: {error}");
            return 0;
        }
    };
    let executor = super::build_window_host_agent_executor(handle.clone());
    let code =
        crate::workspace::hosts::process::run_with_agent_executor(data_dir, version, Some(executor));
    #[cfg(unix)]
    serving.stop();
    drain(&handle);
    code
}

fn drain(handle: &AgentHostHandle) {
    let done = handle.shutdown();
    let (sender, drained) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Ok(runtime) = tokio::runtime::Builder::new_current_thread().build() {
            runtime.block_on(done);
        }
        let _ = sender.send(());
    });
    let _ = drained.recv_timeout(QUIT_DRAIN);
}

#[cfg(test)]
#[path = "host_engine_tests.rs"]
mod unit_tests;
