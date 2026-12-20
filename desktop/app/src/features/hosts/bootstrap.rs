//! Desktop composition root bridging Host-owned engine services (`po-agent`,
//! `po-providers`) to the engine-free client ports (`po-workspace`, `po-client`).
//!
//! Only this module, `main.rs`, `host_engine.rs`, and the test/capture-only
//! `agent_host_global.rs` may touch `po-agent`, `po-providers`, or
//! `puppyone-host`. Every desktop UI module goes exclusively through
//! `po-contracts` + `po-workspace` + `po-client`.
use po_agent::agent::host::{
    InstallationEvent as EngineInstallationEvent, InstallationHost as EngineInstallationHost,
    InstallationObservation as EngineObservation, InstallationProgress as EngineProgress,
    InstallationResult as EngineResult, InstallationSnapshot as EngineSnapshot,
    InstallationStatus as EngineStatus,
};
use po_agent::agent::storage::chat_record_store::ChatRecordStore;
use po_client::features::local_agent_ports::{
    InstallationCandidate, InstallationEvent, InstallationHostPort, InstallationObservation,
    InstallationProgress, InstallationResult, InstallationSnapshot, InstallationStatus,
    TerminalAgentLaunch, register_installation_discovery, register_installation_resolver,
    register_terminal_launch_resolver,
};
use po_contracts::agent::contract::chat_directory::{ChatKey, DirectoryChanges};
use po_providers::agent::model_connections::ModelConnectionService;
#[cfg(any(test, feature = "dev-capture"))]
use po_workspace::workspace::model_connections::ModelConnectionsPort;
use po_workspace::workspace::model_connections::register_model_connections_factory;
use std::collections::BTreeMap;
use std::sync::{Arc, Once};

/// Expose membership changes without giving the window access to Host storage.
pub(crate) struct LocalChatDirectory(ChatRecordStore);

impl LocalChatDirectory {
    pub(crate) fn open() -> Self {
        Self(ChatRecordStore::open(
            crate::platform::data_dir().join("agent-runtime/chats.sqlite"),
        ))
    }

    pub(crate) async fn sync(
        &self,
        edits: Vec<(ChatKey, bool)>,
        after: i64,
    ) -> Result<DirectoryChanges, String> {
        self.0
            .sync_directory(edits, after)
            .await
            .map_err(|error| error.message.to_string())
    }
}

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

struct EngineInstallationHostAdapter(EngineInstallationHost);

impl InstallationHostPort for EngineInstallationHostAdapter {
    fn discover(&self, request_id: u64, refresh: bool) -> bool {
        self.0.discover(request_id, refresh)
    }

    fn close(&self) {
        self.0.close();
    }
}

/// Adapts an engine [`EngineInstallationHost`] into the UI-facing
/// [`InstallationHostPort`] stream (used by production bootstrap and
/// installation-discovery component tests).
pub(crate) fn adapt_installation_host(
    host: EngineInstallationHost,
    mut events: tokio::sync::mpsc::UnboundedReceiver<EngineInstallationEvent>,
) -> (
    Box<dyn InstallationHostPort>,
    tokio::sync::mpsc::UnboundedReceiver<InstallationEvent>,
) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    crate::workspace::hosts::remote::runtime().spawn(async move {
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
    (Box::new(EngineInstallationHostAdapter(host)), rx)
}

/// Tests: build a scripted [`EngineInstallationHost`] and adapt it into the
/// client [`InstallationHostPort`] boundary.
#[cfg(test)]
pub(crate) fn adapt_installation_host_factory<F>(
    factory: F,
) -> (
    Box<dyn InstallationHostPort>,
    tokio::sync::mpsc::UnboundedReceiver<InstallationEvent>,
)
where
    F: FnOnce() -> po_agent::agent::tooling::installation::installation_service::InstallationService
        + Send
        + 'static,
{
    let (host, events) = EngineInstallationHost::with_factory(factory);
    adapt_installation_host(host, events)
}

fn start_production_installation_discovery() -> (
    Box<dyn InstallationHostPort>,
    tokio::sync::mpsc::UnboundedReceiver<InstallationEvent>,
) {
    let (host, events) = EngineInstallationHost::new();
    adapt_installation_host(host, events)
}

fn resolve_production_installation_now(id: &str) -> Result<InstallationObservation, String> {
    match po_agent::agent::host::resolve_installation_now(id) {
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
    let launch = po_agent::agent::host::resolve_terminal_launch_now(id).map_err(|e| e.message)?;
    Ok(TerminalAgentLaunch {
        executable_path: launch.executable_path,
        args: launch.args,
        display_name: launch.display_name,
        environment: launch.environment,
    })
}

/// Downcasts the process-wide [`ModelConnectionsPort`] back to the concrete
/// [`ModelConnectionService`] for test/dev-capture in-process Host startup.
#[cfg(any(test, feature = "dev-capture"))]
pub(crate) fn downcast_model_service(
    port: Arc<dyn ModelConnectionsPort>,
) -> Option<Arc<ModelConnectionService>> {
    port.as_any().downcast::<ModelConnectionService>().ok()
}

/// Installs the built-in product catalog and registers all Host-backed client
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
