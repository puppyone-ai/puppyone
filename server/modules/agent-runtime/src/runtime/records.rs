//! Where this Server's Agents keep their chat records (ADR-026: where the
//! Agent runs). A computer of the user's keeps them in its own
//! `chats.sqlite`; a cloud computer keeps them in the Cloud, as the device
//! its owner provisioned, every request signed with that device's key.
use super::config::{ServerConfig, Records};
use crate::agent::host::agent_host::RecordsLocation;
use crate::agent::storage::remote_chat_records::{RemoteRecordsEndpoint, SignRequest};
use crate::workspace::hosts::identity::DeviceIdentity;
use crate::workspace::hosts::process::state_dir;
use crate::workspace::hosts::service::{ServerService, Keys};
use sha2::Digest as _;
use std::sync::Arc;

/// The device-signature scope of the Cloud's records API.
pub const RECORDS_SCOPE: &str = "chat-records";
/// The account the signing device belongs to. A headless Server has no
/// person's sign-in to name it, so it says so itself; the signature covers
/// the account, so naming another one only fails the check.
pub const OWNER_HEADER: &str = "X-PuppyOne-Device-Owner";

/// What a records request's signature covers: its method, path with
/// query, and the SHA-256 of its body.
pub fn records_target(method: &str, path: &str, body: &[u8]) -> String {
    let digest: String = sha2::Sha256::digest(body)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{method} {path} sha256:{digest}")
}

/// The engine's records location for `config`; Cloud records need this
/// Server to be a provisioned device of the deployment it was told.
pub fn records_location(config: &ServerConfig, keys: Keys) -> Result<RecordsLocation, String> {
    if config.records == Records::Local {
        return Ok(RecordsLocation::Local);
    }
    let state = state_dir(&config.data_dir);
    let (deployment, owner) = ServerService::active_device(&state)
        .ok_or("This Host is not an active device of any account yet; provision it first.")?;
    if let Some(told) = &config.deployment
        && told.trim_end_matches('/') != deployment.trim_end_matches('/')
    {
        return Err(format!(
            "This Host was provisioned for {deployment}, not {told}."
        ));
    }
    let identity = Arc::new(DeviceIdentity::new(
        state.join("host-device-identity.json"),
        keys(),
        &deployment,
    ));
    let base_url = format!(
        "{}/hosts/devices/{}/chat-records",
        deployment.trim_end_matches('/'),
        owner.device_id
    );
    let sign: SignRequest = Arc::new(move |method, path, body| {
        match identity.caller_proof_headers(&owner, RECORDS_SCOPE, &records_target(method, path, body)) {
            Ok(mut headers) => {
                headers.push((OWNER_HEADER.to_string(), owner.account_id.clone()));
                headers
            }
            Err(error) => {
                po_platform::diagnosticln!("PuppyOne Host could not sign a records request: {error}");
                Vec::new()
            }
        }
    });
    Ok(RecordsLocation::Cloud(RemoteRecordsEndpoint::new(base_url, sign)))
}

#[cfg(test)]
#[path = "../../../../../tests/regression/agent/integration/puppyone_server/runtime/records_tests.rs"]
mod integration_tests;
