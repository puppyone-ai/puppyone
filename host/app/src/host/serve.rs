//! The Host process put together: the Agent engine with the installed
//! products, the local Host socket for this computer's clients, and the
//! Cloud's device connection whose Channel 1 drives the same engine.
//!
//! The Built-in Agent's model connections are this computer's: the ones
//! saved in the Host's data directory (`model-connections.json`), read when
//! the Host starts, and PuppyOne compute for whomever the Host bills (the
//! App's signed-in person, or a cloud computer's owner), spent with
//! short-lived model tokens, never a person's credential
//! ([`super::model_access`]).
//!
//! One engine per computer: a second Host for the same data directory
//! finds the socket answered and leaves without starting anything.
use super::agent_executor::build_window_host_agent_executor;
use super::config::{HostConfig, KeyStorage};
use super::file_keys::{FileKeys, key_dir};
use super::model_access::{HostSlot, host_access};
use super::records::records_location;
use crate::agent::host::agent_host::AgentHostHandle;
use crate::agent::host::host_server::HostServer;
use crate::agent::model_connections::ModelConnectionService;
use crate::workspace::hosts::process::{HostProcessOptions, keys, run_host};
use crate::workspace::hosts::service::{Gateways, ProcessMethods};
use std::sync::Arc;
use po_providers::{AgentHostOptions, start_production_host};
use std::time::Duration;

/// How long quitting waits for sessions and Agent processes to drain.
const QUIT_DRAIN: Duration = Duration::from_secs(10);

/// What tests replace.
#[derive(Default)]
pub struct Seams {
    /// The Cloud's device gateway.
    pub gateways: Option<Gateways>,
}

/// Runs the Host until it is asked to shut down (over its control socket).
/// Returns the process's exit code.
pub fn run(config: &HostConfig) -> i32 {
    run_with(config, Seams::default())
}

/// [`run`] with `seams` in place of the real Cloud.
pub fn run_with(config: &HostConfig, seams: Seams) -> i32 {
    let keys = match config.keys {
        KeyStorage::System => keys(),
        KeyStorage::Files => FileKeys::shared(key_dir(&config.data_dir)),
    };
    let records = match records_location(config, keys.clone()) {
        Ok(records) => records,
        Err(error) => {
            po_platform::diagnosticln!("PuppyOne Host cannot keep chat records: {error}");
            return 1;
        }
    };
    let host: HostSlot = HostSlot::default();
    let access = host_access(config, keys.clone(), host.clone());
    let models = ModelConnectionService::for_host(config.data_dir.clone(), access);
    let handle = match start_production_host(AgentHostOptions {
        records,
        model_connections: Some(models.clone()),
        user_data_path: config.data_dir.clone(),
        app_version: config.version.clone(),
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
    let serving = match HostServer::new(handle.clone(), &config.version).listen(&config.data_dir) {
        Ok(serving) => serving,
        Err(error) => {
            // Another Host already serves this data directory.
            po_platform::diagnosticln!("PuppyOne Host not started: {error}");
            drain(&handle);
            return 0;
        }
    };
    let engine = handle.clone();
    // A new cloud computer enrolls itself once its code arrives.
    let enrolling = config.enrollment.clone().zip(config.deployment.clone());
    let code = run_host(
        &config.data_dir,
        &config.version,
        HostProcessOptions {
            keys,
            executor: Some(build_window_host_agent_executor(handle.clone())),
            deployment: config.deployment.clone(),
            gateways: seams.gateways,
            gated: config.gated,
            started: Some(Box::new(move |service| {
                *host.lock().unwrap() = std::sync::Arc::downgrade(service);
                if service.sharing_available() {
                    super::session_statuses::forward(&engine, service);
                }
                service.add_methods(process_methods(models, engine));
                if let Some((enrollment, api)) = enrolling
                    && service.sharing_available()
                {
                    super::enrollment::watch(service, api, enrollment);
                }
            })),
        },
    );
    serving.stop();
    drain(&handle);
    code
}

/// What the App may ask of this Host process beside sharing.
fn process_methods(models: Arc<ModelConnectionService>, engine: AgentHostHandle) -> ProcessMethods {
    Arc::new(move |method, _params| match method {
        super::session_statuses::STATUSES_METHOD => {
            Some(super::session_statuses::snapshot(&engine))
        }
        // The App saved, removed or verified a model connection, or
        // switched Payments: read them again.
        "modelConnectionsChanged" => Some(
            models
                .reread_blocking(Duration::from_secs(10))
                .map(|()| serde_json::json!(true)),
        ),
        _ => None,
    })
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
#[path = "serve_tests.rs"]
mod integration_tests;

#[cfg(test)]
#[path = "serve_agent_tests.rs"]
mod agent_tests;
