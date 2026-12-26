//! Cloud computer Server Git publication channel (step 15c).
//!
//! When a headless cloud computer's Built-in Agent runs `publish_to_git` after
//! explicit user approval over Channel 1, this module signs
//! `POST {deployment}/hosts/devices/{device_id}/publish` with the device key
//! (scope `workspace-publish`) and `X-PuppyOne-Device-Owner`, letting the Cloud
//! run `WorkspaceGit.publish` under `ProjectWriteLease` and ref CAS.
use super::config::{ServerConfig, Records};
use super::records::{OWNER_HEADER, records_target};
use crate::workspace::hosts::identity::DeviceIdentity;
use crate::workspace::hosts::process::state_dir;
use crate::workspace::hosts::remote::runtime;
use crate::workspace::hosts::service::{ServerService, Keys};
use po_providers::{GitPublisher, set_git_publisher_for_data_dir};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// The device-signature scope of the Cloud's workspace publish route.
pub const PUBLISH_SCOPE: &str = "workspace-publish";

/// Restores the previous `GitPublisher` when the Server stops.
pub struct PublisherGuard {
    data_dir: PathBuf,
    previous: Option<GitPublisher>,
}

impl Drop for PublisherGuard {
    fn drop(&mut self) {
        let _ = set_git_publisher_for_data_dir(self.data_dir.clone(), self.previous.take());
    }
}

/// Installs the cloud device-signed `publish_to_git` handler on a headless
/// cloud computer Server; local desktop ServerConnections keep the default local Git tool.
pub fn install_cloud_publisher(config: &ServerConfig, keys: Keys) -> Option<PublisherGuard> {
    if !config.headless() || config.records != Records::Cloud {
        return None;
    }
    let state = state_dir(&config.data_dir);
    let (deployment, owner) = ServerService::active_device(&state)?;
    let identity = Arc::new(DeviceIdentity::new(
        state.join("host-device-identity.json"),
        keys(),
        &deployment,
    ));
    let base = deployment.trim_end_matches('/').to_string();
    let url = format!("{base}/hosts/devices/{}/publish", owner.device_id);
    let path = reqwest::Url::parse(&url)
        .ok()
        .map(|parsed| parsed.path().to_string())?;
    let client = crate::platform::proxy::system(reqwest::Client::builder())
        .redirect_policy(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(60))
        .build()
        .unwrap_or_default();

    let publisher: GitPublisher = Arc::new(move |_root, input| {
        let message = input
            .get("message")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let body = serde_json::to_vec(&json!({ "message": message }))
            .map_err(|err| format!("Could not serialize publish request: {err}"))?;
        let mut headers = identity
            .caller_proof_headers(&owner, PUBLISH_SCOPE, &records_target("POST", &path, &body))
            .map_err(|err| format!("Could not sign publish request: {err}"))?;
        headers.push((OWNER_HEADER.to_string(), owner.account_id.clone()));

        let client = client.clone();
        let url = url.clone();
        runtime().block_on(async move {
            let mut request = client
                .post(&url)
                .header("Content-Type", "application/json")
                .body(body);
            for (name, value) in headers {
                request = request.header(&name, &value);
            }
            let response = request
                .send()
                .await
                .map_err(|err| format!("Could not reach Cloud publish endpoint: {err}"))?;
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(format!("Cloud Git publish failed ({status}): {text}"));
            }
            let parsed: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
            let outcome = parsed["status"].as_str().unwrap_or("published");
            let tip = parsed["tip"].as_str().unwrap_or_default();
            let summary = if tip.is_empty() {
                format!("Cloud Git publish completed ({outcome}).")
            } else {
                format!("Cloud Git publish completed ({outcome}, tip {tip}).")
            };
            Ok((summary, parsed))
        })
    });

    let previous = set_git_publisher_for_data_dir(config.data_dir.clone(), Some(publisher));
    Some(PublisherGuard {
        data_dir: config.data_dir.clone(),
        previous,
    })
}
