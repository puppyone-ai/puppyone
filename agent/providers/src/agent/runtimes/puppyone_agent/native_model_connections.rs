//! The Built-in Agent's model-connection port over this app's own model
//! connections (`modelConnections.catalog()` / `acquire` / `validate` /
//! `release` in `electron/main.mjs`). Each saved connection serves the
//! models it names; PuppyOne compute serves its catalog. A lease names the connection
//! and model only: the native kernel resolves the credential itself, so no
//! secret crosses the bootstrap envelope.
use super::model_connection_binding::ModelConnectionPort;
use crate::agent::domain::agent_error::AgentResult;
use crate::agent::model_connections::configuration::{self, ModelConnection};
use crate::agent::model_connections::schema::{connection_error, model_route, parse_model_route};
use futures_util::future::LocalBoxFuture;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Reads every connection the Built-in Agent may use (blocking: the
/// keychain-free configuration file and PuppyOne compute's catalog).
pub type ConnectionSource =
    Rc<dyn Fn() -> LocalBoxFuture<'static, AgentResult<Vec<ModelConnection>>>>;

/// The production source, off the engine thread: the saved connections and
/// PuppyOne compute through `account`.
pub fn configured_connections(
    account: crate::agent::model_connections::ComputeAccountRef,
) -> ConnectionSource {
    Rc::new(move || {
        let account = account.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                configuration::agent_connections(account.as_ref())
                    .map_err(crate::agent::domain::agent_error::AgentError::new)
            })
            .await
            .map_err(|error| {
                crate::agent::domain::agent_error::AgentError::new(error.to_string())
            })?
        })
    })
}

pub use crate::agent::model_connections::{
    catalog_revision, config_generation, connection_catalog, product_connection_id,
};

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

/// The configuration a lease authorizes (`readModelConfiguration`'s
/// envelope, without the credential).
pub fn lease_configuration(members: &[&ModelConnection], selected: &ModelConnection) -> Value {
    json!({
        "schemaVersion": 1,
        "connectionId": product_connection_id(&selected.id),
        "connectionName": selected.name,
        "securityGeneration": selected.security_gen(),
        "configGeneration": config_generation(&selected.generation),
        "baseUrl": selected.endpoint,
        "auth": selected.auth.key(),
        "managed": selected.managed,
        "selectedModelId": selected.model,
        "models": members.iter().map(|c| model_entry(c)).collect::<Vec<_>>(),
    })
}

struct Lease {
    connection_id: String,
    security_generation: String,
}

/// `modelConnectionPort` over the app's connections.
pub struct NativeModelConnectionPort {
    source: ConnectionSource,
    leases: Rc<RefCell<HashMap<String, Lease>>>,
}

impl NativeModelConnectionPort {
    pub fn new(source: ConnectionSource) -> Self {
        Self {
            source,
            leases: Rc::default(),
        }
    }
}

impl ModelConnectionPort for NativeModelConnectionPort {
    fn read(&self) -> LocalBoxFuture<'static, AgentResult<Value>> {
        let source = self.source.clone();
        Box::pin(async move { Ok(connection_catalog(&source().await?)) })
    }

    fn acquire(&self, route: Option<String>) -> LocalBoxFuture<'static, AgentResult<Value>> {
        let (source, leases) = (self.source.clone(), self.leases.clone());
        Box::pin(async move {
            let connections = source().await?;
            let selected = match route.as_deref() {
                Some(route) => {
                    let route = parse_model_route(Some(route))?;
                    connections
                        .iter()
                        .find(|c| {
                            product_connection_id(&c.id) == route.connection_id
                                && c.model == route.model_id
                        })
                        .ok_or_else(|| connection_error("MODEL_UNAVAILABLE"))?
                }
                None => connections
                    .first()
                    .ok_or_else(|| connection_error("CONNECTION_UNAVAILABLE"))?,
            };
            // The route is validated as the product writes it.
            model_route(&product_connection_id(&selected.id), &selected.model)?;
            let members: Vec<&ModelConnection> =
                connections.iter().filter(|c| c.id == selected.id).collect();
            let lease_id = uuid::Uuid::new_v4().to_string();
            leases.borrow_mut().insert(
                lease_id.clone(),
                Lease {
                    connection_id: selected.id.clone(),
                    security_generation: selected.security_gen().to_owned(),
                },
            );
            Ok(json!({
                "leaseId": lease_id,
                "configuration": lease_configuration(&members, selected),
            }))
        })
    }

    fn validate(
        &self,
        lease_id: String,
        route: Option<String>,
    ) -> LocalBoxFuture<'static, AgentResult<()>> {
        let (source, leases) = (self.source.clone(), self.leases.clone());
        Box::pin(async move {
            let (connection_id, generation) = match leases.borrow().get(&lease_id) {
                Some(lease) => (
                    lease.connection_id.clone(),
                    lease.security_generation.clone(),
                ),
                None => return Err(connection_error("LEASE_REVOKED")),
            };
            let connections = source().await?;
            let current = connections.iter().find(|c| c.id == connection_id);
            match current {
                Some(current) if current.security_gen() == generation => {}
                Some(_) => return Err(connection_error("MODEL_BINDING_CHANGED")),
                None => return Err(connection_error("CONNECTION_UNAVAILABLE")),
            }
            if let Some(route) = route.as_deref() {
                let route = parse_model_route(Some(route))?;
                if !connections.iter().any(|c| {
                    c.id == connection_id
                        && product_connection_id(&c.id) == route.connection_id
                        && c.model == route.model_id
                }) {
                    return Err(connection_error("MODEL_UNAVAILABLE"));
                }
            }
            Ok(())
        })
    }

    fn release(&self, lease_id: String) -> LocalBoxFuture<'static, AgentResult<()>> {
        self.leases.borrow_mut().remove(&lease_id);
        Box::pin(async { Ok(()) })
    }
}

/// The connection a lease's configuration names, from `connections`.
pub fn resolve_leased_connection(
    configuration: &Value,
    model_id: &str,
    connections: &[ModelConnection],
) -> AgentResult<ModelConnection> {
    let connection_id = configuration["connectionId"].as_str().unwrap_or_default();
    let generation = configuration["securityGeneration"]
        .as_str()
        .unwrap_or_default();
    let matching: Vec<&ModelConnection> = connections
        .iter()
        .filter(|c| product_connection_id(&c.id) == connection_id)
        .collect();
    if matching.is_empty() {
        return Err(connection_error("CONNECTION_UNAVAILABLE"));
    }
    if matching.iter().any(|c| c.security_gen() != generation) {
        return Err(connection_error("MODEL_BINDING_CHANGED"));
    }
    matching
        .into_iter()
        .find(|c| c.model == model_id)
        .cloned()
        .ok_or_else(|| connection_error("MODEL_UNAVAILABLE"))
}

/// [`ModelConnectionPort`] backed directly by the process-wide
/// [`crate::agent::model_connections::ModelConnectionService`], sharing its
/// authoritative snapshot and active lease revocation table.
pub struct ServiceModelConnectionPort(
    pub std::sync::Arc<crate::agent::model_connections::ModelConnectionService>,
);

impl ModelConnectionPort for ServiceModelConnectionPort {
    fn read(&self) -> LocalBoxFuture<'static, AgentResult<Value>> {
        let service = self.0.clone();
        Box::pin(async move {
            let connections = service.snapshot().agent_connections();
            Ok(connection_catalog(&connections))
        })
    }

    fn acquire(&self, route: Option<String>) -> LocalBoxFuture<'static, AgentResult<Value>> {
        let service = self.0.clone();
        Box::pin(async move { service.acquire_lease(route.as_deref()) })
    }

    fn validate(
        &self,
        lease_id: String,
        route: Option<String>,
    ) -> LocalBoxFuture<'static, AgentResult<()>> {
        let service = self.0.clone();
        Box::pin(async move { service.validate_lease(&lease_id, route.as_deref()) })
    }

    fn release(&self, lease_id: String) -> LocalBoxFuture<'static, AgentResult<()>> {
        let service = self.0.clone();
        Box::pin(async move {
            service.release_lease(&lease_id);
            Ok(())
        })
    }
}
