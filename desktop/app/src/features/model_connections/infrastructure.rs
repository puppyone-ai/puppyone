//! Thin adapter between Settings › Model Connections UI and the
//! [`ModelConnectionsPort`] authority. All driver probing, catalog parsing,
//! persistence, and verification logic live below the UI layer.
use crate::wake::Wake;
use po_client::cloud_access::model_connections::{
    ModelConnectionsPort, configuration, drivers, snapshot,
};
pub use configuration::{Auth, Driver, ModelConnection, SourceKind};
pub use drivers::{Candidate, CatalogModel};
#[cfg(test)]
pub use drivers::{list_models, lm_studio_models, ollama_models, openai_models, project};
pub use snapshot::{CatalogStatus, ConnectionCatalog, ModelConnectionSnapshot};
use std::sync::{
    Arc,
    mpsc::{self, Receiver},
};

pub fn load_with_service(
    service: Arc<dyn ModelConnectionsPort>,
    wake: Wake,
) -> Receiver<Result<Vec<ModelConnection>, String>> {
    let (tx, rx) = mpsc::sync_channel(1);
    crate::localization::spawn(move || {
        let _ = tx.send(service.reload_saved());
        wake.notify();
    });
    rx
}

pub fn save_with_service(
    service: Arc<dyn ModelConnectionsPort>,
    connection: ModelConnection,
    secret: Option<String>,
    wake: Wake,
) -> Receiver<Result<Vec<ModelConnection>, String>> {
    let (tx, rx) = mpsc::sync_channel(1);
    crate::localization::spawn(move || {
        let _ = tx.send(service.save(connection, secret));
        wake.notify();
    });
    rx
}

pub fn remove_with_service(
    service: Arc<dyn ModelConnectionsPort>,
    id: String,
    generation: String,
    wake: Wake,
) -> Receiver<Result<Vec<ModelConnection>, String>> {
    let (tx, rx) = mpsc::sync_channel(1);
    crate::localization::spawn(move || {
        let _ = tx.send(service.remove(&id, &generation));
        wake.notify();
    });
    rx
}

/// Probe the known local services; only loopback is ever contacted.
pub fn discover(wake: Wake) -> Receiver<Vec<Candidate>> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let found = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map(|runtime| runtime.block_on(drivers::discover_local()))
            .unwrap_or_default();
        let _ = tx.send(found);
        wake.notify();
    });
    rx
}

/// A catalog read in flight. Dropping it (a newer read, the page left)
/// cancels its requests, waiting their turn or sent.
pub struct CatalogRead {
    rx: Receiver<Result<Vec<CatalogModel>, String>>,
    _cancel: tokio_util::sync::DropGuard,
}
impl CatalogRead {
    pub fn try_recv(&self) -> Result<Result<Vec<CatalogModel>, String>, mpsc::TryRecvError> {
        self.rx.try_recv()
    }
}

/// Refresh the catalog of connection `id` through `service`.
pub fn catalog_with_service(
    service: Arc<dyn ModelConnectionsPort>,
    id: String,
    wake: Wake,
) -> CatalogRead {
    let (tx, rx) = mpsc::sync_channel(1);
    let cancel = tokio_util::sync::CancellationToken::new();
    let cancelled = cancel.clone();
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .and_then(|runtime| {
                runtime.block_on(drivers::until_cancelled(
                    service.refresh_connection(id),
                    &cancelled,
                ))
            });
        let _ = tx.send(result);
        wake.notify();
    });
    CatalogRead {
        rx,
        _cancel: cancel.drop_guard(),
    }
}

/// `verify`: the Agent tool round trip for `(id, model_id)` persisted via `service`.
pub fn verify_with_service(
    service: Arc<dyn ModelConnectionsPort>,
    id: String,
    model_id: String,
    wake: Wake,
) -> Receiver<Result<(), String>> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .and_then(|runtime| runtime.block_on(service.verify_model(id, model_id)));
        let _ = tx.send(result);
        wake.notify();
    });
    rx
}

#[cfg(test)]
#[path = "../../../../../tests/regression/model-connections/unit/po_app/model_connections/infrastructure.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../../tests/regression/model-connections/integration/po_app/model_connections/infrastructure.rs"]
mod integration_tests;
