//! Bind local Server callbacks to the currently signed-in Client.
//! Re-read the account and the compute preference on each request.
//! The broker independently checks the binding before making a call.
use crate::cloud_access::{
    account::{Broker, model::Binding},
    gateway::{AccessGateway, CloudGateway},
};
use crate::server_access::control::Handler;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

pub type Account = Arc<Mutex<Option<(Arc<Broker>, Binding)>>>;
pub type Payments = Arc<dyn Fn() -> bool + Send + Sync>;

pub fn registration(binding: &Binding, name: &str) -> crate::server_access::local::Registration {
    crate::server_access::local::Registration {
        account_id: binding.user.clone(),
        generation: format!("{}:{}", binding.instance, binding.epoch),
        name: name.to_owned(),
    }
}

pub fn callbacks(account: Account, payments: Payments) -> Handler {
    Arc::new(move |method, params| {
        let account = account.lock().unwrap().clone();
        let payments = payments();
        Box::pin(async move {
            let Some((broker, binding)) = account else {
                return match method.as_str() {
                    "session" => Ok(Value::Null),
                    _ => Err("Sign in before changing what this computer shares.".into()),
                };
            };
            let generation = format!("{}:{}", binding.instance, binding.epoch);
            match method.as_str() {
                "session" => {
                    return Ok(json!({
                        "user_id": binding.user,
                        "session_generation": generation,
                        "api_base_url": binding.environment.api(),
                        "payments": payments,
                    }));
                }
                "modelToken" => {
                    if !payments {
                        return Err("PuppyOne compute is off in this App's settings.".into());
                    }
                    if params["user_id"].as_str() != Some(binding.user.as_str()) {
                        return Err("Another person is signed in to PuppyOne now.".into());
                    }
                }
                "api" | "verifyRegistration" => {
                    match params.get("expected") {
                        Some(expected)
                            if expected["user_id"] == binding.user
                                && expected["api_base_url"] == binding.environment.api()
                                && expected["session_generation"] == generation => {}
                        // An older Server may not send an expected session on a
                        // registration callback. Recovery always requires one.
                        None if method == "api" => {}
                        _ => return Err("The sign-in changed.".into()),
                    }
                }
                _ => return Err("Unknown method.".into()),
            }
            tokio::task::spawn_blocking(move || {
                let cloud = CloudGateway {
                    broker,
                    binding,
                    cancel: Default::default(),
                };
                match method.as_str() {
                    "modelToken" => cloud.model_token(),
                    "api" => cloud.registration_request(&params),
                    "verifyRegistration" => {
                        let catalog = cloud
                            .catalog()
                            .map_err(|_| "Sign in again to reconnect this computer.")?;
                        verified_registration(&catalog, &params["deviceId"]).map(Value::Bool)
                    }
                    _ => Err("Unknown method.".into()),
                }
            })
            .await
            .map_err(|e| e.to_string())?
        })
    })
}

/// Only an authenticated, complete catalog can establish absence. Never
/// replace a registration when the answer was ambiguous or unavailable.
fn verified_registration(catalog: &Value, candidate: &Value) -> Result<bool, String> {
    let invalid = "Unable to verify the registration.";
    let devices = catalog["devices"].as_array().ok_or(invalid)?;
    if candidate.is_null() {
        return Ok(false);
    }
    let id = candidate.as_str().ok_or(invalid)?;
    let mut found = false;
    for device in devices {
        if device["id"]
            .as_str()
            .ok_or(invalid)?
            .eq_ignore_ascii_case(id)
        {
            if found
                || !device["managed_by"].is_null()
                || !matches!(device["state"].as_str(), Some("active" | "paused"))
            {
                return Err(invalid.into());
            }
            found = true;
        }
    }
    Ok(found)
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/integration/po_client/application/computers/registration.rs"]
mod integration_tests;
