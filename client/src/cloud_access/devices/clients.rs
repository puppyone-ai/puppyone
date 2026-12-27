//! Account-scoped access installations. Listing is passive: no key creation or Server enrollment.
use super::status::{caller_headers_for_account, client_identity, note_signed_refusal};
use crate::cloud_access::account::{
    Broker, Cancellation, Error,
    model::{ApiRequest, Binding},
};
use serde::Deserialize;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Deserialize)]
struct ClientRow {
    client_id: Uuid,
    name: String,
    platform: String,
}

/// The binding that produced the row is also required to act on it after a confirmation.
pub struct AccessClient {
    binding: Binding,
    pub id: Uuid,
    pub name: String,
    pub platform: String,
    pub current: bool,
}

fn project(
    value: serde_json::Value,
    binding: &Binding,
    own: Option<&str>,
) -> Result<Vec<AccessClient>, Error> {
    #[derive(Deserialize)]
    struct Catalog {
        clients: Vec<ClientRow>,
    }
    let catalog: Catalog = serde_json::from_value(value).map_err(|_| Error::InvalidResponse)?;
    let mut seen = std::collections::HashSet::new();
    catalog
        .clients
        .into_iter()
        .map(|row| {
            if row.client_id.is_nil() || !seen.insert(row.client_id) || row.name.trim().is_empty() {
                return Err(Error::InvalidResponse);
            }
            Ok(AccessClient {
                binding: binding.clone(),
                id: row.client_id,
                name: row.name,
                platform: row.platform,
                current: own.is_some_and(|id| row.client_id.to_string().eq_ignore_ascii_case(id)),
            })
        })
        .collect()
}

pub(crate) fn list(broker: &Arc<Broker>, binding: &Binding) -> Result<Vec<AccessClient>, Error> {
    if broker.signed_in_binding().as_ref() != Some(binding) {
        return Err(Error::SessionChanged);
    }
    let request = ApiRequest {
        idempotency_key: None,
        method: reqwest::Method::GET,
        path: "/hosts/clients".into(),
        query: vec![],
        body: None,
    };
    let value = broker.request_scoped(binding, &request, &Cancellation::default())?;
    let own = client_identity(broker, binding).existing_for(&binding.user);
    if broker.signed_in_binding().as_ref() != Some(binding) {
        return Err(Error::SessionChanged);
    }
    project(value, binding, own.as_ref().map(|o| o.device_id.as_str()))
}

impl AccessClient {
    pub(crate) fn revoke(&self, broker: &Arc<Broker>) -> Result<(), Error> {
        let binding = &self.binding;
        if self.current || broker.signed_in_binding().as_ref() != Some(binding) {
            return Err(Error::SessionChanged);
        }
        let target = self.id.to_string();
        let cancel = Cancellation::default();
        let proof = caller_headers_for_account(broker, binding, "revoke-client", &target, &cancel)?;
        let request = ApiRequest {
            idempotency_key: None,
            method: reqwest::Method::DELETE,
            path: format!("/hosts/clients/{target}"),
            query: vec![],
            body: None,
        };
        let result = broker
            .request_scoped_with_headers(binding, &request, &proof, &cancel)
            .inspect_err(|error| note_signed_refusal(broker, binding, &proof, error))?;
        // False means it was already absent. The next view always re-reads the account inventory.
        result["revoked"]
            .as_bool()
            .map(|_| ())
            .ok_or(Error::InvalidResponse)
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/unit/po_client/cloud_access/devices/clients.rs"]
mod unit_tests;
