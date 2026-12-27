//! The Server process put together: the Agent engine with the installed
//! products, the local Server socket for this computer's clients, and the
//! Cloud's device connection whose Channel 1 drives the same engine.
//!
//! The Built-in Agent's model connections are this computer's: the ones
//! saved in the Server's data directory (`model-connections.json`), read when
//! the Server starts, and PuppyOne compute for whomever the Server bills (the
//! App's signed-in person, or a cloud computer's owner), spent with
//! short-lived model tokens, never a person's credential
//! ([`super::model_access`]).
//!
//! A cloud computer's Server also keeps the Agent CLIs the Cloud pins
//! installed ([`super::steward`]), once each time it starts.
//!
//! One engine per computer: a second Server for the same data directory
//! finds the socket answered and leaves without starting anything.
use super::agent_executor::{CatalogRevision, RemoteTurns, channel_services};
use crate::agent::contract::session_status::REMOTE_CHANNEL_WINDOW_ID;
use super::config::ServerConfig;
#[cfg(test)]
use super::config::KeyStorage;
#[cfg(test)]
use super::config::Records;
use super::model_access::{ServerSlot, server_model_access};
use super::publish::install_cloud_publisher;
use super::records::records_location;
use super::steward::{InstallLayout, Npm, Outcome, Runner, tend};
use crate::agent::contract::protocol::{AgentRequest, RuntimeQuery};
use crate::agent::bootstrap::engine::{AgentEngineHandle, RecordsLocation};
use crate::agent::model_connections::ModelConnectionService;
use crate::agent::storage::chat_record_store::ChatRecordStore;
use po_server_runtime::access::AgentAuthority;
use po_server_runtime::agent_session::LocalChannel1Server;
use po_server_runtime::process::{ServerProcessOptions, run_server};
use po_server_runtime::relay::runtime;
use po_server_runtime::service::{Gateways, ProcessMethods};
#[cfg(test)]
use po_server_runtime::authority;
use po_providers::{AgentEngineOptions, start_production_engine};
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

#[cfg(test)]
pub(crate) fn run_with(config: &ServerConfig, seams: Seams) -> i32 {
    let modules = po_server_runtime::process::ServerModules {
        execute: Some(Arc::new(po_server_execute::NativeShell)),
        files: Some(po_server_files::module()),
        git: Some(po_server_git::service),
        terminal: Some(po_server_terminal::service),
        screen: Some(po_server_screen::sessions),
        agent_runtime: true,
        ..Default::default()
    };
    po_server_runtime::start(config, modules, false, |options, machine| {
        serve(config, options, machine, seams)
    })
}

/// Assemble the engine only after the executable has claimed this profile.
pub fn serve(
    config: &ServerConfig,
    mut options: ServerProcessOptions,
    machine_id: Option<uuid::Uuid>,
    seams: Seams,
) -> i32 {
    options.gateways = seams.gateways.clone();
    if let Err(error) = po_server_runtime::enrollment::before_records(config, &options) {
        po_platform::diagnosticln!("PuppyOne Server could not enroll: {error}");
        return 1;
    }
    let agent_authority = options.agent_authority;
    let keys = options.keys.clone();
    let records = match records_location(config, keys.clone()) {
        Ok(records) => records,
        Err(error) => {
            po_platform::diagnosticln!("PuppyOne Server cannot keep chat records: {error}");
            return 1;
        }
    };
    let directory = (agent_authority == AgentAuthority::PersonalOwner)
        .then(|| ChatRecordStore::open(config.data_dir.join("agent-runtime/chats.sqlite")));
    let records = directory
        .clone()
        .map(RecordsLocation::SharedLocal)
        .unwrap_or(records);
    let server: ServerSlot = ServerSlot::default();
    let _publisher_guard = install_cloud_publisher(config, keys.clone());
    let access = server_model_access(config, keys.clone(), server.clone());
    let models = ModelConnectionService::for_server(config.data_dir.clone(), access);
    let handle = match start_production_engine(AgentEngineOptions {
        records,
        model_connections: Some(models.clone()),
        user_data_path: config.data_dir.clone(),
        app_version: config.version.clone(),
        executable_path: std::env::current_exe()
            .ok()
            .map(|path| path.to_string_lossy().into_owned()),
        ..AgentEngineOptions::default()
    }) {
        Ok(handle) => handle,
        Err(error) => {
            po_platform::diagnosticln!("PuppyOne Server could not start its Agent engine: {error}");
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
        // Older Desktop clients compare this Channel 1 field with the UI
        // build. The independent Server release is on control.status instead.
        config.version.clone(),
        machine_id,
        Arc::new(local_service),
        local_root_resolver,
        Arc::new(|_| true),
    )) {
        Ok(server) => server,
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            // Another Server already serves this data directory.
            po_platform::diagnosticln!("PuppyOne Server not started: {error}");
            drain(&handle);
            return 0;
        }
        Err(error) => {
            po_platform::diagnosticln!("PuppyOne Server local Channel 1 not started: {error}");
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
    let on_start = options.started.take();
    options.channel1 = Some(Arc::new(remote_service));
    options.started = Some(Box::new(move |service| {
        *server.lock().unwrap() = std::sync::Arc::downgrade(service);
        if service.sharing_available() {
            super::session_statuses::forward(&engine, service);
        }
        service.add_methods(process_methods(models, engine, revision));
        if let Some(started) = on_start {
            started(service);
        }
    }));
    let code = run_server(&config.data_dir, &config.version, options);
    runtime().block_on(local_channel1.stop());
    drain(&handle);
    code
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
    engine: AgentEngineHandle,
    manifest: PathBuf,
    layout: InstallLayout,
    runner: Arc<dyn Runner + Send + Sync>,
    revision: CatalogRevision,
) {
    let tend = move || {
        let outcomes = match tend(&manifest, &layout, runner.as_ref()) {
            Ok(outcomes) => outcomes,
            Err(error) => {
                po_platform::diagnosticln!("PuppyOne Server cannot install Agent CLIs: {error}");
                return;
            }
        };
        for outcome in &outcomes {
            match outcome {
                Outcome::Installed { product, version } => {
                    po_platform::diagnosticln!("PuppyOne Server installed {product} {version}")
                }
                Outcome::Failed { product, reason } => {
                    po_platform::diagnosticln!(
                        "PuppyOne Server could not install {product}: {reason}"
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
            let _ = runtime().block_on(engine.request(REMOTE_CHANNEL_WINDOW_ID, look_again));
            revision.invalidate();
        }
    };
    std::thread::Builder::new()
        .name("puppyone-host-steward".into())
        .spawn(tend)
        .ok();
}

/// What the App may ask of this Server process beside sharing.
fn process_methods(
    models: Arc<ModelConnectionService>,
    engine: AgentEngineHandle,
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

fn drain(handle: &AgentEngineHandle) {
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

    #[path = "../../../../../tests/regression/server/integration/puppyone_server/runtime/serve_tests.rs"]
    mod serve;

    #[path = "../../../../../tests/regression/server/integration/puppyone_server/runtime/serve_agent_tests.rs"]
    mod agent;

    #[path = "../../../../../tests/regression/server/integration/puppyone_server/runtime/channel1_parity_tests.rs"]
    mod channel1_parity;
}
