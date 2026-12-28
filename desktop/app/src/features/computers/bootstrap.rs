//! Desktop composition root bridging Server-owned engine services (`po-agent`,
//! `po-providers`) to the engine-free client ports (`po-client`).
//!
//! Only this module, `main.rs`, `server_process.rs`, and the test/capture-only
//! `test_engine.rs` may touch `po-agent`, `po-providers`, or
//! `puppyone-server`. Every desktop UI module goes exclusively through
//! `po-contracts` + `po-client`.
use po_agent::agent::bootstrap::{
    InstallationEvent as EngineInstallationEvent,
    InstallationDiscovery as EngineInstallationDiscovery,
    InstallationObservation as EngineObservation, InstallationProgress as EngineProgress,
    InstallationResult as EngineResult, InstallationSnapshot as EngineSnapshot,
    InstallationStatus as EngineStatus,
};
use po_client::application::local_agent_ports::{
    InstallationCandidate, InstallationEvent, InstallationPort, InstallationObservation,
    InstallationProgress, InstallationResult, InstallationSnapshot, InstallationStatus,
    TerminalAgentLaunch, register_installation_discovery, register_installation_resolver,
    register_terminal_launch_resolver,
};
use po_providers::agent::model_connections::ModelConnectionService;
#[cfg(any(test, feature = "dev-capture"))]
use po_client::cloud_access::model_connections::ModelConnectionsPort;
use po_client::cloud_access::model_connections::register_model_connections_factory;
use std::collections::BTreeMap;
use std::sync::{Arc, Once};

fn map_status(status: EngineStatus) -> InstallationStatus {
    match status {
        EngineStatus::Found => InstallationStatus::Found,
        EngineStatus::NotFound => InstallationStatus::NotFound,
        EngineStatus::Failed => InstallationStatus::Failed,
    }
}

fn map_progress(progress: &EngineProgress) -> Arc<InstallationProgress> {
    let mut candidates = BTreeMap::new();
    for result in progress.results() {
        if let Some(candidate) = progress.candidate(result.agent_id()) {
            candidates.insert(
                result.agent_id().to_owned(),
                InstallationCandidate {
                    executable_path: candidate.executable_path.clone(),
                },
            );
        }
    }
    Arc::new(InstallationProgress::new(
        progress.generation(),
        progress.completed_agent_count(),
        candidates,
    ))
}

fn map_snapshot(snapshot: &EngineSnapshot) -> Arc<InstallationSnapshot> {
    let results = snapshot
        .results()
        .iter()
        .map(|r: &EngineResult| {
            let candidate = snapshot.candidate(r.agent_id()).map(|c| InstallationCandidate {
                executable_path: c.executable_path.clone(),
            });
            InstallationResult::new(
                r.agent_id(),
                map_status(r.status()),
                r.reason_code().map(str::to_owned),
                candidate,
            )
        })
        .collect();
    Arc::new(InstallationSnapshot::new(snapshot.generation(), results))
}

struct EngineInstallationAdapter(EngineInstallationDiscovery);

impl InstallationPort for EngineInstallationAdapter {
    fn discover(&self, request_id: u64, refresh: bool) -> bool {
        self.0.discover(request_id, refresh)
    }

    fn close(&self) {
        self.0.close();
    }
}

/// Adapts an engine [`EngineInstallationDiscovery`] into the UI-facing
/// [`InstallationPort`] stream (used by production bootstrap and
/// installation-discovery component tests).
pub(crate) fn adapt_installation_discovery(
    discovery: EngineInstallationDiscovery,
    mut events: tokio::sync::mpsc::UnboundedReceiver<EngineInstallationEvent>,
) -> (
    Box<dyn InstallationPort>,
    tokio::sync::mpsc::UnboundedReceiver<InstallationEvent>,
) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    po_client::server_access::connections::runtime().spawn(async move {
        while let Some(event) = events.recv().await {
            let mapped = match event {
                EngineInstallationEvent::Progress(p) => {
                    InstallationEvent::Progress(map_progress(&p))
                }
                EngineInstallationEvent::Completed { request, result } => {
                    InstallationEvent::Completed {
                        request,
                        result: result.map(|s| map_snapshot(&s)),
                    }
                }
                EngineInstallationEvent::Unavailable => InstallationEvent::Unavailable,
            };
            if tx.send(mapped).is_err() {
                break;
            }
        }
    });
    (Box::new(EngineInstallationAdapter(discovery)), rx)
}

/// Tests: build a scripted [`EngineInstallationDiscovery`] and adapt it into the
/// client [`InstallationPort`] boundary.
#[cfg(test)]
pub(crate) fn adapt_installation_discovery_factory<F>(
    factory: F,
) -> (
    Box<dyn InstallationPort>,
    tokio::sync::mpsc::UnboundedReceiver<InstallationEvent>,
)
where
    F: FnOnce() -> po_agent::agent::tooling::installation::installation_service::InstallationService
        + Send
        + 'static,
{
    let (discovery, events) = EngineInstallationDiscovery::with_factory(factory);
    adapt_installation_discovery(discovery, events)
}

fn start_production_installation_discovery() -> (
    Box<dyn InstallationPort>,
    tokio::sync::mpsc::UnboundedReceiver<InstallationEvent>,
) {
    let (discovery, events) = EngineInstallationDiscovery::new();
    adapt_installation_discovery(discovery, events)
}

fn resolve_production_installation_now(id: &str) -> Result<InstallationObservation, String> {
    match po_agent::agent::bootstrap::resolve_installation_now(id) {
        Ok(EngineObservation::Found { candidate, .. }) => Ok(InstallationObservation::Found {
            executable_path: candidate.executable_path,
        }),
        Ok(EngineObservation::NotFound { .. }) => Ok(InstallationObservation::NotFound),
        Ok(EngineObservation::Failed { reason_code, .. }) => Ok(InstallationObservation::Failed {
            reason_code: Some(reason_code),
        }),
        Err(err) => Err(err.message),
    }
}

fn resolve_production_terminal_launch_now(id: &str) -> Result<TerminalAgentLaunch, String> {
    let launch =
        po_agent::agent::bootstrap::resolve_terminal_launch_now(id).map_err(|e| e.message)?;
    Ok(TerminalAgentLaunch {
        executable_path: launch.executable_path,
        args: launch.args,
        display_name: launch.display_name,
        environment: launch.environment,
    })
}

/// Downcasts the process-wide [`ModelConnectionsPort`] back to the concrete
/// [`ModelConnectionService`] for test/dev-capture in-process Server startup.
#[cfg(any(test, feature = "dev-capture"))]
pub(crate) fn downcast_model_service(
    port: Arc<dyn ModelConnectionsPort>,
) -> Option<Arc<ModelConnectionService>> {
    port.as_any().downcast::<ModelConnectionService>().ok()
}

/// Installs the built-in product catalog and registers all Server-backed client
/// ports once at desktop startup (idempotent).
pub fn install() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        po_providers::install();
        register_model_connections_factory(|data_dir, broker| {
            ModelConnectionService::new(data_dir, broker)
        });
        register_installation_discovery(start_production_installation_discovery);
        register_installation_resolver(resolve_production_installation_now);
        register_terminal_launch_resolver(resolve_production_terminal_launch_now);
    });
}
