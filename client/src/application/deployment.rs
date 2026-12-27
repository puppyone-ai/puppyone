//! Resolve public deployment metadata before opening either computer directory.
//! A directory read does not confer a grant or require the local Server to run.
pub use po_contracts::cloud::deployment::DeploymentCapabilities;
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Published,
    Legacy,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Deployment {
    schema_version: u8,
    pub source: Source,
    pub capabilities: DeploymentCapabilities,
    pub directories: ComputerDirectories,
}

/// Only these sources may be opened for the current account. Platform
/// rollout and preferences can narrow them further, never widen them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ComputerDirectories {
    Disabled,
    Personal,
    Cloud,
    Both,
}

impl ComputerDirectories {
    pub fn offered(caps: DeploymentCapabilities) -> Self {
        match (caps.personal_computers, caps.cloud_computers) {
            (true, true) => Self::Both,
            (true, false) => Self::Personal,
            (false, true) => Self::Cloud,
            (false, false) => Self::Disabled,
        }
    }

    pub fn personal(self) -> bool {
        matches!(self, Self::Personal | Self::Both)
    }

    pub fn cloud(self) -> bool {
        matches!(self, Self::Cloud | Self::Both)
    }
}

/// Only the configured, bundled API may lack discovery during a rolling
/// upgrade. Never infer this from request headers, response data or redirects.
fn bundled_api(base: &str) -> bool {
    matches!(
        base.strip_suffix("/api/v1").unwrap_or(base),
        "https://api.puppyone.ai" | "https://qubits-api.puppyone.ai"
    )
}

impl Deployment {
    fn new(source: Source, capabilities: DeploymentCapabilities) -> Self {
        Self {
            schema_version: 1,
            source,
            directories: ComputerDirectories::offered(capabilities),
            capabilities,
        }
    }

    /// Called by a trusted adapter with its own configured, normalized API Base.
    pub fn discover(base: &str, status: u16, document: &Value) -> Option<Self> {
        match status {
            200 => Self::published(document),
            404 if bundled_api(base) => {
                Some(Self::new(Source::Legacy, DeploymentCapabilities::LEGACY))
            }
            _ => None,
        }
    }

    fn published(document: &Value) -> Option<Self> {
        Some(Self::new(
            Source::Published,
            DeploymentCapabilities::parse(document).ok()?,
        ))
    }

    /// The same-origin Web adapter has already checked the backend identity.
    /// A source label alone can never turn on features in the browser.
    pub fn read_snapshot(document: &Value) -> Option<Self> {
        let mut result = Self::published(document)?;
        match document.get("source") {
            None => {}
            Some(source) if source == "published" => {}
            Some(source)
                if source == "legacy" && result.capabilities == DeploymentCapabilities::LEGACY =>
            {
                result.source = Source::Legacy;
            }
            _ => return None,
        }
        Some(result)
    }
}

#[cfg(test)]
#[path = "../../../tests/regression/cloud/unit/po_client/application/deployment.rs"]
mod unit_tests;
