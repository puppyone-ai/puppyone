//! Whom this Server's PuppyOne compute bills, and where its model tokens
//! come from (ADR-025, decision C). The Server never holds a person's
//! credential:
//!
//! - on a person's own computer, the person signed in on the App (while an
//!   App is connected, and only if they allow PuppyOne compute) has the
//!   App ask the Cloud for a token on the Server's behalf
//!   (`POST /ai/model-tokens`);
//! - a cloud computer, with no one signed in, asks for its own, signed
//!   with its device key (`POST /hosts/devices/{device}/model-token`,
//!   scope `model-token`), and bills the owner it was provisioned for.
use super::config::ServerConfig;
use super::records::{OWNER_HEADER, records_target};
use crate::agent::model_connections::server_compute::{
    ServerModelAccess, ModelTokenSource, ServerModelSession, Issuing, ModelToken, server_binding,
};
use po_server_runtime::identity::DeviceIdentity;
use po_server_runtime::process::state_dir;
use po_server_runtime::service::{ServerService, Keys};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// The device-signature scope of the Cloud's model-token route.
pub const MODEL_TOKEN_SCOPE: &str = "model-token";

/// The Server's service, once the process has made it.
pub type ServerSlot = Arc<Mutex<Weak<ServerService>>>;

/// This Server's access to PuppyOne compute, as `config` says it runs.
pub fn server_model_access(
    config: &ServerConfig,
    keys: Keys,
    server: ServerSlot,
) -> Arc<ServerModelAccess> {
    if config.headless() {
        ServerModelAccess::new(Arc::new(DeviceOwner {
            state: state_dir(&config.data_dir),
            keys,
            deployment: config.deployment.clone(),
            client: crate::platform::proxy::system(reqwest::Client::builder())
                .redirect_policy(reqwest::redirect::Policy::none())
                .build()
                .unwrap_or_default(),
        }))
    } else {
        ServerModelAccess::new(Arc::new(AppPerson(server)))
    }
}

/// `instance:epoch`, as the App names a sign-in.
fn sign_in(generation: &str) -> (uuid::Uuid, u64) {
    let (instance, epoch) = generation.split_once(':').unwrap_or((generation, "0"));
    (
        uuid::Uuid::parse_str(instance).unwrap_or_default(),
        epoch.parse().unwrap_or(0),
    )
}

/// The person signed in on this computer's App.
pub struct AppPerson(pub ServerSlot);
impl ModelTokenSource for AppPerson {
    fn session(&self) -> Option<ServerModelSession> {
        let person = self.0.lock().unwrap().upgrade()?.signed_in()?;
        let session = person.session()?;
        let (instance, epoch) = sign_in(&session.session_generation);
        Some(ServerModelSession {
            binding: server_binding(&session.api_base_url, &session.user_id, instance, epoch)?,
            payments: session.payments,
        })
    }

    fn issue(&self, session: &ServerModelSession) -> Issuing {
        let person = self
            .0
            .lock()
            .unwrap()
            .upgrade()
            .and_then(|server| server.signed_in());
        let user = session.binding.user.clone();
        Box::pin(async move {
            let person = person.ok_or("Open PuppyOne and sign in to use PuppyOne compute.")?;
            let answer = tokio::task::spawn_blocking(move || person.model_token(&user))
                .await
                .map_err(|e| e.to_string())??;
            ModelToken::from_answer(answer)
                .ok_or_else(|| "PuppyOne compute sent no model token.".into())
        })
    }
}

/// A cloud computer: the owner its device was provisioned for.
pub struct DeviceOwner {
    state: PathBuf,
    keys: Keys,
    /// The deployment the Server was told; a device of another is not used.
    deployment: Option<String>,
    client: reqwest::Client,
}
impl DeviceOwner {
    fn active(&self) -> Option<(String, po_server_runtime::identity::Owner)> {
        let (deployment, owner) = ServerService::active_device(&self.state)?;
        let deployment = deployment.trim_end_matches('/').to_owned();
        match &self.deployment {
            Some(told) if told.trim_end_matches('/') != deployment => None,
            _ => Some((deployment, owner)),
        }
    }
}
impl ModelTokenSource for DeviceOwner {
    fn session(&self) -> Option<ServerModelSession> {
        let (deployment, owner) = self.active()?;
        let device = uuid::Uuid::parse_str(&owner.device_id).unwrap_or_default();
        Some(ServerModelSession {
            binding: server_binding(&deployment, &owner.account_id, device, 0)?,
            // The owner provisioned it to work with PuppyOne compute.
            payments: true,
        })
    }

    fn issue(&self, session: &ServerModelSession) -> Issuing {
        let active = self.active();
        let identity_file = self.state.join("host-device-identity.json");
        let keys = self.keys.clone();
        let client = self.client.clone();
        let billed = session.binding.user.clone();
        Box::pin(async move {
            let (deployment, owner) = active
                .filter(|(_, owner)| owner.account_id == billed)
                .ok_or("This computer is no longer a device of the account it bills.")?;
            let url = format!("{deployment}/hosts/devices/{}/model-token", owner.device_id);
            let path = url::Url::parse(&url)
                .map_err(|e| e.to_string())?
                .path()
                .to_owned();
            let identity = DeviceIdentity::new(identity_file, keys(), &deployment);
            let target = records_target("POST", &path, b"");
            let mut request = client.post(&url).timeout(Duration::from_secs(30));
            for (name, value) in
                identity.caller_proof_headers(&owner, MODEL_TOKEN_SCOPE, &target)?
            {
                request = request.header(name, value);
            }
            let response = request
                .header(OWNER_HEADER, &owner.account_id)
                .send()
                .await
                .map_err(|_| "PuppyOne compute could not be reached.".to_owned())?;
            if !response.status().is_success() {
                return Err(format!(
                    "PuppyOne compute refused this computer a model token (HTTP {}).",
                    response.status().as_u16()
                ));
            }
            let answer = response.json().await.map_err(|e| e.to_string())?;
            ModelToken::from_answer(answer)
                .ok_or_else(|| "PuppyOne compute sent no model token.".into())
        })
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/server/integration/puppyone_server/runtime/model_access_tests.rs"]
mod integration_tests;
