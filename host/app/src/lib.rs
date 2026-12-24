//! Host entry points shared by Desktop and the standalone binary.
//! Only the composition root selects modules. Protocol and app versions
//! remain independent of the Host release.
#[cfg(not(feature = "execute"))]
compile_error!("Host requires the execute feature");

pub use po_host_core::config::{HostConfig, KeyStorage, Records};
use po_workspace::workspace::hosts::process::{HostModules, HostProfile};
use std::sync::Arc;
#[cfg(not(feature = "agent-runtime"))]
pub mod pairing;

pub const HOST_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Preserve existing library paths for Desktop and integration tests.
pub mod host {
    #[cfg(feature = "agent-runtime")]
    pub use po_host_agent_runtime::host::{
        agent_executor, channel1, enrollment, model_access, publish, records, session_statuses,
        steward,
    };
    pub use po_host_core::{config, file_keys};
    pub mod serve {
        #[cfg(feature = "agent-runtime")]
        pub use crate::{Seams, run_with};
        pub use crate::{run, run_process};
    }
}

#[cfg(feature = "agent-runtime")]
pub use po_host_agent_runtime::host::serve::Seams;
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

fn start(config: &HostConfig, seams: Seams, stop_on_signals: bool) -> i32 {
    let modules = HostModules {
        host_version: Some(HOST_VERSION),
        #[cfg(feature = "execute")]
        execute: Some(Arc::new(po_host_execute::NativeShell)),
        #[cfg(not(feature = "execute"))]
        execute: None,
        profile: if cfg!(feature = "agent-runtime") {
            HostProfile::Full
        } else {
            HostProfile::ExecuteOnly
        },
    };
    po_host_core::start(config, modules, stop_on_signals, |options, machine| {
        #[cfg(feature = "agent-runtime")]
        {
            po_host_agent_runtime::host::serve::serve(config, options, machine, seams)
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
