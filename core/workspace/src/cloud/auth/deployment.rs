//! Public deployment features. Never part of account identity or a grant.
use super::model::{Control, Environment, Error, Result};
use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Inference {
    Native,
    Operator,
    Managed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeploymentCapabilities {
    pub personal_computers: bool,
    pub cloud_computers: bool,
    pub billing: bool,
    pub inference: Inference,
    pub screen_relay: bool,
    // Earlier schema 1 documents only had cloudComputers.
    #[serde(default = "legacy_cloud")]
    pub cloud_screen: bool,
    #[serde(default = "legacy_cloud")]
    pub isolated_agents: bool,
}

fn legacy_cloud() -> bool {
    true
}

impl DeploymentCapabilities {
    pub const LOCAL: Self = Self {
        personal_computers: false,
        cloud_computers: false,
        billing: false,
        inference: Inference::Native,
        screen_relay: false,
        cloud_screen: false,
        isolated_agents: false,
    };
    /// Bundled deployments predating discovery still have product rollout gates.
    pub const LEGACY: Self = Self {
        personal_computers: true,
        cloud_computers: true,
        billing: true,
        inference: Inference::Managed,
        screen_relay: true,
        cloud_screen: true,
        isolated_agents: true,
    };

    pub fn parse(document: &Value) -> Result<Self> {
        if document["schemaVersion"] != 1 {
            return Err(Error::Configuration);
        }
        let mut flags: Self = serde_json::from_value(document["capabilities"].clone())
            .map_err(|_| Error::Configuration)?;
        flags.cloud_screen &= flags.cloud_computers;
        flags.isolated_agents &= flags.cloud_computers;
        Ok(flags)
    }
}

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
        DeploymentCapabilities::parse(&value)
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/cloud/integration/po_workspace/cloud/auth/deployment.rs"]
mod integration_tests;
