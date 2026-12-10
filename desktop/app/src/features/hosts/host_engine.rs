//! The Agent engine in the PuppyOne Host process (Host migration step 4),
//! switched on with `PUPPYONE_HOST_ENGINE=1` and off by default.
//!
//! When it is on, the Host process (`--puppyone-host`) owns this computer's
//! only Agent engine: it serves the windows over the local Host socket and
//! answers other computers (Channel 1) from the same engine. A window
//! connects to that socket first and falls back to its own in-process engine
//! only when no Host answers.
use std::path::Path;

/// The switch (`1` turns it on).
pub const HOST_ENGINE_ENV: &str = "PUPPYONE_HOST_ENGINE";

/// Whether the Host process owns the Agent engine.
pub fn enabled() -> bool {
    switched_on(std::env::var(HOST_ENGINE_ENV).ok().as_deref())
}

fn switched_on(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.trim() == "1")
}

/// This window's connection to the Host's engine, when the switch is on and
/// a Host answers.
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

/// Runs the Host process with the engine: the same composition as the
/// headless `puppyone-host` (the engine with the products, the local Host
/// socket, Channel 1 on the same engine), with this app's data, the
/// keychain and the release gate. Returns the Host's exit code.
pub fn run(data_dir: &Path, version: &str) -> i32 {
    puppyone_host::run(&puppyone_host::HostConfig {
        data_dir: data_dir.to_path_buf(),
        version: version.to_string(),
        deployment: None,
        keys: puppyone_host::KeyStorage::System,
        records: puppyone_host::Records::Local,
        gated: true,
    })
}

#[cfg(test)]
#[path = "host_engine_tests.rs"]
mod unit_tests;
