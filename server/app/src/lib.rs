//! Host entry points shared by Desktop and the standalone binary.
//! Only the composition root selects modules. Protocol and app versions
//! remain independent of the Host release.
#[cfg(not(any(feature = "execute", feature = "screen")))]
compile_error!("Host requires at least one module (execute or screen)");

pub use po_server_runtime::config::{HostConfig, KeyStorage, Records};
use po_workspace::workspace::hosts::process::HostModules;
#[cfg(feature = "execute")]
use std::sync::Arc;
#[cfg(not(feature = "agent-runtime"))]
pub mod pairing;

pub const HOST_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Preserve existing library paths for Desktop and integration tests.
pub mod host {
    #[cfg(feature = "agent-runtime")]
    pub use po_server_agent_runtime::host::{
        agent_executor, channel1, model_access, publish, records, session_statuses, steward,
    };
    pub use po_server_runtime::{config, enrollment, file_keys};
    pub mod serve {
        #[cfg(feature = "agent-runtime")]
        pub use crate::{Seams, run_with};
        pub use crate::{run, run_process};
    }
}

#[cfg(feature = "agent-runtime")]
pub use po_server_agent_runtime::host::serve::Seams;
#[cfg(not(feature = "agent-runtime"))]
#[derive(Default)]
struct Seams {}

pub fn run(config: &HostConfig) -> i32 {
    start(config, Seams::default(), false)
}

/// Run until the control socket or an OS stop signal requests shutdown.
pub fn run_process(config: &HostConfig) -> i32 {
    start(config, Seams::default(), true)
}

#[cfg(feature = "agent-runtime")]
pub fn run_with(config: &HostConfig, seams: Seams) -> i32 {
    start(config, seams, false)
}

/// The single composition root for both standalone and embedded Hosts.
pub fn modules() -> HostModules {
    HostModules {
        host_version: Some(HOST_VERSION),
        #[cfg(feature = "execute")]
        execute: Some(Arc::new(po_server_execute::NativeShell)),
        #[cfg(not(feature = "execute"))]
        execute: None,
        #[cfg(feature = "files")]
        files: Some(po_server_files::module()),
        #[cfg(not(feature = "files"))]
        files: None,
        #[cfg(feature = "git")]
        git: Some(po_server_git::service),
        #[cfg(not(feature = "git"))]
        git: None,
        #[cfg(feature = "terminal")]
        terminal: Some(po_server_terminal::service),
        #[cfg(not(feature = "terminal"))]
        terminal: None,
        #[cfg(feature = "screen")]
        screen: Some(po_server_screen::sessions),
        #[cfg(not(feature = "screen"))]
        screen: None,
        agent_runtime: cfg!(feature = "agent-runtime"),
    }
}

fn start(config: &HostConfig, seams: Seams, stop_on_signals: bool) -> i32 {
    po_server_runtime::start(config, modules(), stop_on_signals, |options, machine| {
        #[cfg(feature = "agent-runtime")]
        {
            po_server_agent_runtime::host::serve::serve(config, options, machine, seams)
        }
        #[cfg(not(feature = "agent-runtime"))]
        {
            let _ = (machine, seams);
            po_workspace::workspace::hosts::process::run_host(
                &config.data_dir,
                &config.version,
                options,
            )
        }
    })
}

/// Standalone server process entry shared by both executable names.
pub mod command;
