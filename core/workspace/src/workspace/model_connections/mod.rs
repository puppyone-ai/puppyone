//! Engine-free model connection configuration, local/remote catalog drivers,
//! managed compute wallet types, snapshot projections, and the client port
//! trait implemented by the composition root (`ModelConnectionService`).
pub mod configuration;
pub mod drivers;
pub mod host_access;
pub mod managed;
pub mod schema;
pub mod snapshot;
pub mod wallet;

pub use snapshot::{
    CatalogStatus, ConnectionCatalog, ManagedComputeSnapshot, ModelConnectionSnapshot, TopUp,
};

use configuration::ModelConnection;
use drivers::CatalogModel;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

/// The account PuppyOne compute bills: the app's signed-in Cloud account
/// while Payments is on. The composition hands it to the Agent's model
/// connections; the Agent never reaches for the app's account itself.
pub trait ComputeAccount: Send + Sync {
    /// The broker and binding managed compute may use now, if any.
    fn current(
        &self,
    ) -> Option<(
        Arc<crate::cloud::auth::Broker>,
        crate::cloud::auth::model::Binding,
    )>;

    /// Notes a reservation id returned by `/ai/chat/completions` (`x-puppyone-reservation-id`).
    fn note_reservation(
        &self,
        binding: &crate::cloud::auth::model::Binding,
        reservation_id: &str,
        model_id: &str,
    ) {
        crate::cloud::auth::reservation::note(binding, reservation_id, model_id);
    }

    /// Invoked once a managed inference stream ends so the wallet refreshes
    /// balance & usage receipts promptly.
    fn on_inference_finished(&self) {}

    /// A PuppyOne Server's own access and the binding it bills, when this
    /// account is a Host's: no person is signed in here, and the Host
    /// streams with a model token instead (ADR-025 C).
    fn host(
        &self,
    ) -> Option<(
        Arc<host_access::ServerAccess>,
        crate::cloud::auth::model::Binding,
    )> {
        None
    }
}

/// A shared [`ComputeAccount`].
pub type ComputeAccountRef = Arc<dyn ComputeAccount>;

/// No account to bill: PuppyOne compute is not offered.
pub struct NoComputeAccount;
impl ComputeAccount for NoComputeAccount {
    fn current(
        &self,
    ) -> Option<(
        Arc<crate::cloud::auth::Broker>,
        crate::cloud::auth::model::Binding,
    )> {
        None
    }
}

/// `mc_<uuid>`: a saved connection's product identity.
pub fn product_connection_id(id: &str) -> String {
    format!("mc_{}", id.to_lowercase())
}

/// A connection's generation as the product's positive integer.
pub fn config_generation(generation: &str) -> u64 {
    let digest = blake3::hash(generation.as_bytes());
    let mut bytes = [0u8; 8];
    bytes[..6].copy_from_slice(&digest.as_bytes()[..6]);
    u64::from_le_bytes(bytes) + 1
}

fn model_entry(connection: &ModelConnection) -> Value {
    let images = match connection.images {
        Some(true) => "supported",
        Some(false) => "unsupported",
        None => "unknown",
    };
    json!({
        "id": connection.model,
        "name": connection.model,
        "available": true,
        "contextWindow": connection
            .manual_context_window
            .unwrap_or(configuration::LEGACY_CONTEXT_WINDOW),
        "capabilities": {
            "text": "supported",
            "tools": "supported",
            "images": images,
        },
    })
}

/// `modelConnections.catalog()`: connections and their ready catalogs.
pub fn connection_catalog(connections: &[ModelConnection]) -> Value {
    let mut order: Vec<String> = Vec::new();
    let mut grouped: HashMap<String, Vec<&ModelConnection>> = HashMap::new();
    for connection in connections {
        let id = product_connection_id(&connection.id);
        if !grouped.contains_key(&id) {
            order.push(id.clone());
        }
        grouped.entry(id).or_default().push(connection);
    }
    let mut entries = Vec::new();
    let mut catalogs = Vec::new();
    for id in order {
        let members = &grouped[&id];
        let first = members[0];
        let generation = config_generation(&first.generation);
        entries.push(json!({
            "id": id,
            "name": first.name,
            "configGeneration": generation,
            "driver": if first.managed { "puppyone" } else { first.driver.key() },
            "sourceKind": if first.managed { "managed" } else { first.source_kind.key() },
            "defaultModelId": if first.managed { Some(&first.model) } else { first.default_model_id.as_ref() },
            "serverToolsDisabled": first.server_tools_disabled,
        }));
        catalogs.push(json!({
            "connectionId": id,
            "status": "ready",
            "configGeneration": generation,
            "models": members.iter().map(|c| model_entry(c)).collect::<Vec<_>>(),
        }));
    }
    let revision = blake3::hash(
        serde_json::to_string(&json!([entries, catalogs]))
            .unwrap_or_default()
            .as_bytes(),
    )
    .to_hex()[..16]
        .to_string();
    json!({ "revision": revision, "connections": entries, "catalogs": catalogs })
}

/// The catalog's revision: it changes whenever a connection, model or
/// generation does.
pub fn catalog_revision(connections: &[ModelConnection]) -> String {
    connection_catalog(connections)["revision"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// Boxed async future returned by [`ModelConnectionsPort`] operations.
pub type BoxedResultFuture<T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send>>;

/// Engine-free port for reading and mutating local/managed model connections
/// from desktop UI without directly importing `po-providers`'s
/// `ModelConnectionService`.
pub trait ModelConnectionsPort: Send + Sync + std::any::Any {
    fn as_any(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync>;
    fn subscribe(&self) -> tokio::sync::watch::Receiver<Arc<ModelConnectionSnapshot>>;
    fn host_changes(&self) -> tokio::sync::watch::Receiver<u64>;
    fn snapshot(&self) -> Arc<ModelConnectionSnapshot>;
    fn set_payments(self: Arc<Self>, enabled: bool);
    fn refresh_managed(self: Arc<Self>, force: bool);
    fn reload_saved(&self) -> Result<Vec<ModelConnection>, String>;
    fn save(
        self: Arc<Self>,
        connection: ModelConnection,
        secret: Option<String>,
    ) -> Result<Vec<ModelConnection>, String>;
    fn remove(&self, id: &str, generation: &str) -> Result<Vec<ModelConnection>, String>;
    fn refresh_connection(self: Arc<Self>, id: String) -> BoxedResultFuture<Vec<CatalogModel>>;
    fn verify_model(self: Arc<Self>, id: String, model_id: String) -> BoxedResultFuture<()>;
    /// Recheck an existing purchase and return the original validated URL.
    /// No new checkout is created, even when the watch timed out.
    fn resume_top_up(self: Arc<Self>, _session_key: &str) -> Option<String> {
        None
    }
    fn checkout(
        self: Arc<Self>,
        pack_id: String,
        open_url: Box<dyn FnOnce(String) + Send + 'static>,
    );
}

/// Factory registered once by the desktop composition root to construct the
/// live [`ModelConnectionsPort`] backed by `ModelConnectionService`.
pub type ModelConnectionsFactory =
    fn(PathBuf, Option<Arc<crate::cloud::auth::Broker>>) -> Arc<dyn ModelConnectionsPort>;

static FACTORY: OnceLock<ModelConnectionsFactory> = OnceLock::new();

pub fn register_model_connections_factory(factory: ModelConnectionsFactory) {
    let _ = FACTORY.set(factory);
}

struct FallbackModelConnectionsPort {
    tx: tokio::sync::watch::Sender<Arc<ModelConnectionSnapshot>>,
    host_changes_tx: tokio::sync::watch::Sender<u64>,
}

impl FallbackModelConnectionsPort {
    fn new() -> Arc<Self> {
        let (tx, _rx) = tokio::sync::watch::channel(Arc::new(ModelConnectionSnapshot::default()));
        let (host_changes_tx, _) = tokio::sync::watch::channel(0);
        Arc::new(Self {
            tx,
            host_changes_tx,
        })
    }
}

impl ModelConnectionsPort for FallbackModelConnectionsPort {
    fn as_any(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
    fn subscribe(&self) -> tokio::sync::watch::Receiver<Arc<ModelConnectionSnapshot>> {
        self.tx.subscribe()
    }
    fn host_changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.host_changes_tx.subscribe()
    }
    fn snapshot(&self) -> Arc<ModelConnectionSnapshot> {
        self.tx.borrow().clone()
    }
    fn set_payments(self: Arc<Self>, _enabled: bool) {}
    fn refresh_managed(self: Arc<Self>, _force: bool) {}
    fn reload_saved(&self) -> Result<Vec<ModelConnection>, String> {
        Ok(Vec::new())
    }
    fn save(
        self: Arc<Self>,
        _connection: ModelConnection,
        _secret: Option<String>,
    ) -> Result<Vec<ModelConnection>, String> {
        Err("Model connection service is not initialized.".into())
    }
    fn remove(&self, _id: &str, _generation: &str) -> Result<Vec<ModelConnection>, String> {
        Err("Model connection service is not initialized.".into())
    }
    fn refresh_connection(self: Arc<Self>, _id: String) -> BoxedResultFuture<Vec<CatalogModel>> {
        Box::pin(async { Err("Model connection service is not initialized.".into()) })
    }
    fn verify_model(self: Arc<Self>, _id: String, _model_id: String) -> BoxedResultFuture<()> {
        Box::pin(async { Err("Model connection service is not initialized.".into()) })
    }
    fn checkout(
        self: Arc<Self>,
        _pack_id: String,
        _open_url: Box<dyn FnOnce(String) + Send + 'static>,
    ) {
    }
}

/// Constructs a [`ModelConnectionsPort`] using the registered composition-root
/// factory (falling back to a harmless empty port if none was registered).
pub fn create_model_connections_port(
    data_dir: PathBuf,
    broker: Option<Arc<crate::cloud::auth::Broker>>,
) -> Arc<dyn ModelConnectionsPort> {
    if let Some(factory) = FACTORY.get() {
        factory(data_dir, broker)
    } else {
        FallbackModelConnectionsPort::new()
    }
}
