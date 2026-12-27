//! Public deployment features. Never part of account identity or a grant.
use super::model::{Control, Environment, Error, Result};
pub use po_contracts::cloud::deployment::{DeploymentCapabilities, Inference};
use serde_json::Value;

impl Environment {
    pub fn initial_capabilities(&self) -> DeploymentCapabilities {
        if !self.self_hosted {
            return DeploymentCapabilities::LEGACY;
        }
        // Use the operator's offline snapshot only for this exact endpoint pair.
        std::env::var_os("PUPPYONE_DEPLOYMENT_FILE")
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .filter(|doc| doc["apiBase"] == self.api && doc["webOrigin"] == self.web)
            .and_then(|doc| DeploymentCapabilities::parse(&doc).ok())
            .unwrap_or(DeploymentCapabilities::LOCAL)
    }

    /// Off the UI thread. The response cannot redirect login or select another API.
    pub fn discover_capabilities(&self) -> Result<DeploymentCapabilities> {
        let url = url::Url::parse(&self.api)
            .and_then(|base| base.join("/.well-known/puppyone"))
            .map_err(|_| Error::Configuration)?;
        let value = super::http::Http::new()?.public_deployment(url, &Control::new().fence())?;
        DeploymentCapabilities::parse(&value).map_err(|_| Error::Configuration)
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/integration/po_transport/auth/deployment.rs"]
mod integration_tests;
