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
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn discovery_only_reads_the_configured_origin_without_authentication() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let env = Environment::new(&format!("{origin}/api/v1"), &origin).unwrap();
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let headers = BufReader::new(&mut conn)
                .lines()
                .map_while(std::result::Result::ok)
                .take_while(|line| !line.is_empty())
                .collect::<Vec<_>>();
            assert!(headers[0].starts_with("GET /.well-known/puppyone "));
            assert!(
                !headers
                    .iter()
                    .any(|h| h.to_lowercase().starts_with("authorization:"))
            );
            let payload = json!({"schemaVersion":1,"apiBase":"https://other.invalid/api/v1",
                "capabilities":{"personalComputers":true,"cloudComputers":true,"billing":false,
                "inference":"operator","screenRelay":false,"cloudScreen":false,"isolatedAgents":false}}).to_string();
            write!(conn,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",payload.len()).unwrap();
        });
        let caps = env.discover_capabilities().unwrap();
        assert!(caps.cloud_computers && !caps.cloud_screen && !caps.billing);
        assert_eq!(caps.inference, Inference::Operator);
        assert_eq!(env.api(), format!("{origin}/api/v1"));
        server.join().unwrap();
    }

    #[test]
    fn discovery_keeps_cloud_and_personal_independent() {
        let mut document = json!({"schemaVersion":1, "capabilities":{
            "personalComputers":true, "cloudComputers":false, "screenRelay":true,
            "billing":false, "inference":"native"}});
        let caps = DeploymentCapabilities::parse(&document).unwrap();
        assert!(caps.personal_computers && caps.screen_relay);
        assert!(!caps.cloud_screen && !caps.isolated_agents && !caps.billing);
        document["capabilities"]["cloudComputers"] = json!(true);
        assert!(
            DeploymentCapabilities::parse(&document)
                .unwrap()
                .cloud_screen
        );
        document["capabilities"]["cloudScreen"] = json!(false);
        document["capabilities"]["isolatedAgents"] = json!(false);
        let caps = DeploymentCapabilities::parse(&document).unwrap();
        assert!(caps.cloud_computers && !caps.cloud_screen && !caps.isolated_agents);
        document["capabilities"]["billing"] = json!("false");
        assert!(DeploymentCapabilities::parse(&document).is_err());
        document["schemaVersion"] = json!(2);
        assert!(DeploymentCapabilities::parse(&document).is_err());
    }
}
