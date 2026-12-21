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
//! A cloud computer's Host also keeps the Agent CLIs the Cloud pins
//! installed ([`super::steward`]), once each time it starts.
//!
//! One engine per computer: a second Host for the same data directory
//! finds the socket answered and leaves without starting anything.
use super::agent_executor::{
    CatalogRevision, HOST_VIRTUAL_WINDOW_ID, RemoteTurns, channel_services,
};
use super::config::{HostConfig, KeyStorage, Records};
use super::file_keys::{FileKeys, key_dir};
use super::model_access::{HostSlot, host_access};
use super::publish::install_cloud_publisher;
use super::records::records_location;
use super::steward::{InstallLayout, Npm, Outcome, Runner, tend};
use crate::agent::contract::protocol::{AgentRequest, RuntimeQuery};
use crate::agent::host::agent_host::{AgentHostHandle, RecordsLocation};
use crate::agent::model_connections::ModelConnectionService;
use crate::agent::storage::chat_record_store::ChatRecordStore;
use crate::workspace::hosts::access::AgentAuthority;
use crate::workspace::hosts::agent_session::LocalChannel1Server;
use crate::workspace::hosts::process::{HostProcessOptions, keys, run_host, state_dir};
use crate::workspace::hosts::remote::runtime;
use crate::workspace::hosts::service::{Gateways, HostService, ProcessMethods};
use po_providers::{AgentHostOptions, start_production_host};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// How long quitting waits for sessions and Agent processes to drain.
const QUIT_DRAIN: Duration = Duration::from_secs(10);

/// What tests replace.
#[derive(Default)]
pub struct Seams {
    /// The Cloud's device gateway.
    pub gateways: Option<Gateways>,
    /// Where and with what the CLI steward installs.
    pub steward: Option<(InstallLayout, Arc<dyn Runner + Send + Sync>)>,
}

/// Runs the Host until it is asked to shut down (over its control socket).
/// Returns the process's exit code.
pub fn run(config: &HostConfig) -> i32 {
    run_with(config, Seams::default())
}

/// [`run`] as this process's whole life: a stop request from the operating
/// system (SIGTERM from `kill` or launchd, Ctrl-C) shuts the Host down the
/// way a `shutdown` over its control socket does, so the Agent processes it
/// started are stopped with it rather than left running on their own. The
/// `puppyone-host` binary and the desktop's `--puppyone-host` branch run
/// this; tests run [`run`], which leaves their process's signals alone.
pub fn run_process(config: &HostConfig) -> i32 {
    // Its log goes with the rest of its state, so a Host started with its
    // own `--data-dir` (a cloud computer) is diagnosed from that folder.
    crate::platform::diagnostics::keep_logs_in(config.data_dir.join("logs"));
    serve(config, Seams::default(), true)
}

/// [`run`] with `seams` in place of the real Cloud.
pub fn run_with(config: &HostConfig, seams: Seams) -> i32 {
    serve(config, seams, false)
}

fn serve(config: &HostConfig, seams: Seams, stop_on_signals: bool) -> i32 {
    // Elect the sole process before opening records, the Agent engine, IPC
    // or the relay. A failed socket probe alone cannot arbitrate two starts.
    let _owner = match crate::workspace::hosts::process::claim_host(&config.data_dir) {
        Ok(Some(lock)) => lock,
        Ok(None) => return 0,
        Err(error) => {
            po_platform::diagnosticln!("Cannot lock the Host state: {error}");
            return 1;
        }
    };
    let agent_authority = authority(&config.records, config.gated && config.enrollment.is_none());
    let machine_id = if agent_authority == AgentAuthority::PersonalOwner {
        match crate::platform::paths::local_machine_id(&config.data_dir) {
            Ok(id) => Some(id),
            Err(error) => {
                po_platform::diagnosticln!("Cannot identify the local Host profile: {error}");
                return 1;
            }
        }
    } else {
        None
    };
    let keys = match config.keys {
        KeyStorage::System => keys(),
        KeyStorage::Files => FileKeys::shared(key_dir(&config.data_dir)),
    };
    // A new cloud computer keeps its chat records in the Cloud as its device:
    // it enrolls before the engine that keeps them starts.
    if config.records == Records::Cloud
        && let (Some(enrollment), Some(api)) = (&config.enrollment, &config.deployment)
        && HostService::active_device(&state_dir(&config.data_dir)).is_none()
    {
        let enrolling = HostService::new(
            state_dir(&config.data_dir),
            vec![config.data_dir.clone()],
            &config.version,
            seams.gateways.clone(),
            keys.clone(),
            None,
        );
        if let Err(error) = enrolling.configure(api) {
            po_platform::diagnosticln!("PuppyOne Host could not use {api}: {error}");
            return 1;
        }
        super::enrollment::enroll_first(&enrolling, api, enrollment);
    }
    let records = match records_location(config, keys.clone()) {
        Ok(records) => records,
        Err(error) => {
            po_platform::diagnosticln!("PuppyOne Host cannot keep chat records: {error}");
            return 1;
        }
    };
    let directory = (agent_authority == AgentAuthority::PersonalOwner)
        .then(|| ChatRecordStore::open(config.data_dir.join("agent-runtime/chats.sqlite")));
    let records = directory
        .clone()
        .map(RecordsLocation::SharedLocal)
        .unwrap_or(records);
    let host: HostSlot = HostSlot::default();
    let _publisher_guard = install_cloud_publisher(config, keys.clone());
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
    let revision = CatalogRevision::default();
    let (local_service, remote_service) = channel_services(
        handle.clone(),
        Some(models.clone()),
        remote_turns(agent_authority),
        revision.clone(),
    );
    let local_service = local_service.with_personal_directory(directory.clone());
    let remote_service = remote_service.with_personal_directory(directory);
    let local_root_resolver = Arc::new(|folder_id: &str| {
        let candidate = PathBuf::from(folder_id);
        if !candidate.is_absolute() {
            return None;
        }
        let canonical = crate::platform::paths::canonical_user_path(&candidate).ok()?;
        canonical.is_dir().then_some(canonical)
    });
    let local_channel1 = match runtime().block_on(LocalChannel1Server::bind_for_machine(
        config.data_dir.clone(),
        config.version.clone(),
        machine_id,
        Arc::new(local_service),
        local_root_resolver,
        Arc::new(|_| true),
    )) {
        Ok(server) => server,
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            // Another Host already serves this data directory.
            po_platform::diagnosticln!("PuppyOne Host not started: {error}");
            drain(&handle);
            return 0;
        }
        Err(error) => {
            po_platform::diagnosticln!("PuppyOne Host local Channel 1 not started: {error}");
            drain(&handle);
            return 1;
        }
    };
    if let Some(manifest) = config.cli_manifest.clone() {
        let (layout, runner) = seams.steward.unwrap_or_else(|| {
            let home = crate::platform::paths::home_dir();
            let home = if home.as_os_str().is_empty() {
                config.data_dir.clone()
            } else {
                home
            };
            (InstallLayout::under_home(&home), Arc::new(Npm))
        });
        tend_clis(handle.clone(), manifest, layout, runner, revision.clone());
    }
    let engine = handle.clone();
    // A new cloud computer enrolls itself once its code arrives.
    let enrolling = config.enrollment.clone().zip(config.deployment.clone());
    let code = run_host(
        &config.data_dir,
        &config.version,
        HostProcessOptions {
            keys,
            channel1: Some(Arc::new(remote_service)),
            deployment: config.deployment.clone(),
            gateways: seams.gateways,
            gated: config.gated,
            agent_authority,
            stop_on_signals,
            started: Some(Box::new(move |service| {
                *host.lock().unwrap() = std::sync::Arc::downgrade(service);
                if service.sharing_available() {
                    super::session_statuses::forward(&engine, service);
                }
                service.add_methods(process_methods(models, engine, revision));
                if let Some((enrollment, api)) = enrolling
                    && service.sharing_available()
                {
                    super::enrollment::watch(service, api, enrollment);
                }
            })),
        },
    );
    runtime().block_on(local_channel1.stop());
    drain(&handle);
    code
}

/// Only a personal Desktop and the existing single-owner cloud runtime
/// accept owner turns. Headless local-record deployments remain guests.
/// The user certificate and folder ACL are verified by HostSsh first.
fn authority(records: &Records, personal_desktop: bool) -> AgentAuthority {
    match records {
        Records::Cloud => AgentAuthority::CloudOwner,
        Records::Local if personal_desktop => AgentAuthority::PersonalOwner,
        Records::Local => AgentAuthority::Guest,
    }
}

fn remote_turns(authority: AgentAuthority) -> RemoteTurns {
    match authority {
        AgentAuthority::CloudOwner => RemoteTurns::Owner,
        AgentAuthority::PersonalOwner => RemoteTurns::PersonalOwner,
        AgentAuthority::Guest => RemoteTurns::Guest,
    }
}

/// Installs the pinned CLIs this computer lacks, on a thread of its own,
/// then has the engine look for its Agents again so they show at once.
fn tend_clis(
    engine: AgentHostHandle,
    manifest: PathBuf,
    layout: InstallLayout,
    runner: Arc<dyn Runner + Send + Sync>,
    revision: CatalogRevision,
) {
    let tend = move || {
        let outcomes = match tend(&manifest, &layout, runner.as_ref()) {
            Ok(outcomes) => outcomes,
            Err(error) => {
                po_platform::diagnosticln!("PuppyOne Host cannot install Agent CLIs: {error}");
                return;
            }
        };
        for outcome in &outcomes {
            match outcome {
                Outcome::Installed { product, version } => {
                    po_platform::diagnosticln!("PuppyOne Host installed {product} {version}")
                }
                Outcome::Failed { product, reason } => {
                    po_platform::diagnosticln!(
                        "PuppyOne Host could not install {product}: {reason}"
                    )
                }
            }
        }
        if outcomes
            .iter()
            .any(|o| matches!(o, Outcome::Installed { .. }))
        {
            let look_again = AgentRequest::DiscoverRuntimes(RuntimeQuery {
                refresh: Some(true),
                ..RuntimeQuery::default()
            });
            let _ = runtime().block_on(engine.request(HOST_VIRTUAL_WINDOW_ID, look_again));
            revision.invalidate();
        }
    };
    std::thread::Builder::new()
        .name("puppyone-host-steward".into())
        .spawn(tend)
        .ok();
}

/// What the App may ask of this Host process beside sharing.
fn process_methods(
    models: Arc<ModelConnectionService>,
    engine: AgentHostHandle,
    revision: CatalogRevision,
) -> ProcessMethods {
    Arc::new(move |method, _params| match method {
        super::session_statuses::STATUSES_METHOD => {
            Some(super::session_statuses::snapshot(&engine))
        }
        // The App saved, removed or verified a model connection, or
        // switched Payments: read them again.
        "modelConnectionsChanged" => {
            Some(models.reread_blocking(Duration::from_secs(10)).map(|()| {
                revision.invalidate();
                serde_json::json!(true)
            }))
        }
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
#[path = "."]
mod integration_tests {
    #[allow(unused_imports)]
    use super::*;

    #[path = "../../../../tests/regression/agent/integration/puppyone_host/host/serve_tests.rs"]
    mod serve;

    #[path = "../../../../tests/regression/agent/integration/puppyone_host/host/serve_agent_tests.rs"]
    mod agent;

    #[path = "../../../../tests/regression/agent/integration/puppyone_host/host/channel1_parity_tests.rs"]
    mod channel1_parity;
}
