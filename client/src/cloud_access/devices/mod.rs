//! Account installations, caller identity and session status.
#[cfg(not(target_arch = "wasm32"))]
pub mod clients;
#[cfg(not(target_arch = "wasm32"))]
mod registration;
#[cfg(not(target_arch = "wasm32"))]
pub mod status;

use po_contracts::cloud::ApiRequest;
/// An account read. No local Server, enrollment, folder or opening is required.
pub fn inventory_request() -> ApiRequest {
    ApiRequest {
        idempotency_key: None,
        method: http::Method::GET,
        path: "/hosts".into(),
        query: vec![],
        body: None,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn inventory(
    gateway: std::sync::Arc<dyn super::gateway::AccessGateway>,
) -> Result<Value, ServerError> {
    tokio::task::spawn_blocking(move || gateway.catalog())
        .await
        .map_err(|_| ServerError::new("network_unavailable"))?
}

#[cfg(not(target_arch = "wasm32"))]
use super::{authorization::auth_failure, gateway::CloudGateway};
#[cfg(not(target_arch = "wasm32"))]
use crate::application::computers::valid_id;
#[cfg(not(target_arch = "wasm32"))]
use po_contracts::server::ServerError;
#[cfg(not(target_arch = "wasm32"))]
use serde_json::Value;

#[cfg(not(target_arch = "wasm32"))]
impl CloudGateway {
    /// Sign the action and target together. Never fall back to legacy DELETE
    /// on an older server, where it could also purge the computer's history.
    pub(super) fn access(&self, device: &str, action: &str) -> Result<Value, ServerError> {
        if !valid_id(device) {
            return Err(ServerError::new("invalid_request"));
        }
        let headers = status::caller_headers_for_account(
            &self.broker,
            &self.binding,
            &format!("{action}-access"),
            device,
            &self.cancel,
        )
        .map_err(|e| auth_failure(&e))?;
        let request = ApiRequest {
            idempotency_key: None,
            method: reqwest::Method::POST,
            path: format!("/hosts/devices/{device}/access/{action}"),
            query: vec![],
            body: None,
        };
        let result = self.broker.request_scoped_with_headers(
            &self.binding,
            &request,
            &headers,
            &self.cancel,
        );
        if let Err(ref error) = result {
            status::note_signed_refusal(&self.broker, &self.binding, &headers, error);
        }
        result.map_err(|e| auth_failure(&e))
    }

    pub fn report_pause(&self, device: &str, paused: bool) -> Result<(), ServerError> {
        let result = self.access(device, if paused { "pause" } else { "resume" })?;
        if result["paused"] != paused {
            return Err(ServerError::new("invalid_response"));
        }
        Ok(())
    }
    pub(super) fn registered_devices(&self) -> Result<Value, ServerError> {
        let request = inventory_request();
        self.broker
            .request_scoped(&self.binding, &request, &self.cancel)
            .map_err(|e| {
                let mut failure = auth_failure(&e);
                if let Some(code) = status::removal_code(&e) {
                    status::note_caller_refusal(&self.binding, &e);
                    failure.code = code.into();
                }
                failure
            })
    }
}
