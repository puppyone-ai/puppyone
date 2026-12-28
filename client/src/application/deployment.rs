//! Resolve public deployment metadata before opening either computer directory.
//! A directory read does not confer a grant or require the local Server to run.
pub use po_contracts::cloud::deployment::DeploymentCapabilities;
use serde::Serialize;
use serde_json::Value;

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use native::{DeploymentMonitor, DeploymentStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Published,
    Legacy,
    Denied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Deployment {
    schema_version: u8,
    pub source: Source,
    pub capabilities: DeploymentCapabilities,
    pub directories: ComputerDirectories,
    pub refresh_after_ms: u32,
}

/// One-based failure count. Keep probing while an active client is online,
/// even when an outage lasts longer than the initial backoff window.
pub fn retry_after_ms(failures: u32) -> u32 {
    match failures {
        0 => 0,
        1 => 5_000,
        2 => 15_000,
        3 => 30_000,
        4 => 60_000,
        _ => 120_000,
    }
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
            refresh_after_ms: match source {
                Source::Published => 300_000,
                Source::Legacy | Source::Denied => 60_000,
            },
        }
    }

    /// Called by a trusted adapter with its own configured, normalized API Base.
    pub fn discover(base: &str, status: u16, document: &Value) -> Option<Self> {
        match status {
            200 => Self::published(document),
            401 | 403 | 410 => Some(Self::new(Source::Denied, DeploymentCapabilities::LOCAL)),
            404 if bundled_api(base) => {
                Some(Self::new(Source::Legacy, DeploymentCapabilities::LEGACY))
            }
            _ => None,
        }
    }

    /// Keep a previous snapshot on an inconclusive response. A deployment
    /// that has published policy or refused access cannot become legacy
    /// during an outage, including a rolling rollback to a missing route.
    pub fn reconcile(previous: Option<Self>, candidate: Option<Self>) -> Option<Self> {
        let candidate = candidate?;
        if candidate.source == Source::Legacy
            && previous.is_some_and(|snapshot| snapshot.source != Source::Legacy)
        {
            return None;
        }
        Some(candidate)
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
        let flags = DeploymentCapabilities::parse(document).ok()?;
        let source = match document.get("source") {
            None => Source::Published,
            Some(source) if source == "published" => Source::Published,
            Some(source) if source == "legacy" && flags == DeploymentCapabilities::LEGACY => {
                Source::Legacy
            }
            Some(source) if source == "denied" && flags == DeploymentCapabilities::LOCAL => {
                Source::Denied
            }
            _ => return None,
        };
        Some(Self::new(source, flags))
    }
}

#[cfg(test)]
#[path = "../../../tests/regression/cloud/unit/po_client/application/deployment.rs"]
mod unit_tests;
