//! Public deployment features. Never part of account identity or a grant.
use super::model::{Control, Environment, Error, Result};
pub use po_contracts::cloud::deployment::{DeploymentCapabilities, Inference};
use serde_json::Value;

impl Environment {
    /// No network inference at startup. Only a paired operator file can
    /// supply features while discovery is unavailable.
    pub fn offline_capabilities(&self) -> Option<DeploymentCapabilities> {
        if !self.self_hosted {
            return None;
        }
        // Use the operator's offline snapshot only for this exact endpoint pair.
        std::env::var_os("PUPPYONE_DEPLOYMENT_FILE")
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .filter(|doc| doc["apiBase"] == self.api && doc["webOrigin"] == self.web)
            .and_then(|doc| DeploymentCapabilities::parse(&doc).ok())
    }

    /// Off the UI thread. The response cannot redirect login or select another API.
    pub fn deployment_response(&self) -> Result<(u16, Value)> {
        let url = url::Url::parse(&self.api)
            .and_then(|base| base.join("/.well-known/puppyone"))
            .map_err(|_| Error::Configuration)?;
        super::http::Http::new()?.public_deployment(url, &Control::new().fence())
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/integration/po_transport/auth/deployment.rs"]
mod integration_tests;
