//! Public features shared by the native transport and Web Client. Never grants or account data.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Inference {
    Native,
    Operator,
    Managed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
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

    pub fn parse(document: &Value) -> Result<Self, InvalidDeployment> {
        if document["schemaVersion"] != 1 || !document["capabilities"].is_object() {
            return Err(InvalidDeployment);
        }
        let mut flags: Self = serde_json::from_value(document["capabilities"].clone())
            .map_err(|_| InvalidDeployment)?;
        flags.cloud_screen &= flags.cloud_computers;
        flags.isolated_agents &= flags.cloud_computers;
        Ok(flags)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct InvalidDeployment;
