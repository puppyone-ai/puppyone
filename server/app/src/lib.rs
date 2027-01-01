//! Server entry points shared by Desktop and the standalone binary.
//! Only the composition root selects modules. Protocol and app versions
//! remain independent of the Server release.
#[cfg(not(any(feature = "execute", feature = "screen", feature = "apps")))]
compile_error!("Server requires at least one module (execute, screen or apps)");

pub use po_server_runtime::config::{ServerConfig, KeyStorage, Records};
use po_server_runtime::process::ServerModules;
#[cfg(feature = "execute")]
use std::sync::Arc;
#[cfg(not(feature = "agent-runtime"))]
pub mod pairing;

pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Preserve existing library paths for Desktop and integration tests.
pub mod runtime {
    #[cfg(feature = "agent-runtime")]
    pub use po_server_agent_runtime::runtime::{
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
pub use po_server_agent_runtime::runtime::serve::Seams;
#[cfg(not(feature = "agent-runtime"))]
#[derive(Default)]
struct Seams {}

pub fn run(config: &ServerConfig) -> i32 {
    start(config, Seams::default(), false)
}

/// Run until the control socket or an OS stop signal requests shutdown.
pub fn run_process(config: &ServerConfig) -> i32 {
    start(config, Seams::default(), true)
}

#[cfg(feature = "agent-runtime")]
pub fn run_with(config: &ServerConfig, seams: Seams) -> i32 {
    start(config, seams, false)
}

/// The single composition root for both standalone and embedded ServerConnections.
pub fn modules() -> ServerModules {
    ServerModules {
        #[cfg(feature = "apps")]
        apps: Some(po_server_apps::service),
        #[cfg(not(feature = "apps"))]
        apps: None,
        server_version: Some(SERVER_VERSION),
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

fn start(config: &ServerConfig, seams: Seams, stop_on_signals: bool) -> i32 {
    po_server_runtime::start(config, modules(), stop_on_signals, |options, machine| {
        #[cfg(feature = "apps")]
        if let Err(reason) =
            po_server_apps::reconcile(&po_transport::profile::state_dir(&config.data_dir))
        {
            po_platform::diagnosticln!(
                "Unable to reconcile the installation profile: {}",
                reason.code()
            );
        }
        #[cfg(feature = "agent-runtime")]
        {
            po_server_agent_runtime::runtime::serve::serve(config, options, machine, seams)
        }
        #[cfg(not(feature = "agent-runtime"))]
        {
            let _ = (machine, seams);
            po_server_runtime::process::run_server(
                &config.data_dir,
                &config.version,
                options,
            )
        }
    })
}

/// Standalone server process entry shared by both executable names.
pub mod command;
