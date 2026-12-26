//! Render access installations without exposing an arbitrary-id mutation to native UI.
use crate::{Mobile, MobileError, Shared, blocking};
use po_client::cloud_access::account::Error;
use po_client::cloud_access::devices::{clients, status::removal_code};
use std::sync::{Arc, Weak};

#[derive(uniffi::Object)]
pub struct AccessDevice {
    owner: Weak<Shared>,
    client: clients::AccessClient,
}

fn failure(error: Error) -> MobileError {
    let reason = match error {
        ref e if removal_code(e).is_some() => {
            "Computer access was revoked. Sign out and sign in again."
        }
        Error::SessionChanged | Error::Expired | Error::InvalidCredentials => {
            "Sign in again to manage access."
        }
        Error::SecureStorage => "Unlock this device and try again.",
        Error::Http(404 | 405) | Error::Response(404 | 405, ..) => {
            "Device management is not available on this server."
        }
        _ => "Could not verify device access. Refresh the list before trying again.",
    };
    MobileError::Failed {
        reason: reason.into(),
    }
}

#[uniffi::export]
impl Mobile {
    pub async fn access_devices(&self) -> Result<Vec<Arc<AccessDevice>>, MobileError> {
        let shared = self.shared.clone();
        blocking(move || {
            let rows = clients::list(&shared.broker).map_err(failure)?;
            Ok(rows
                .into_iter()
                .map(|client| {
                    Arc::new(AccessDevice {
                        owner: Arc::downgrade(&shared),
                        client,
                    })
                })
                .collect())
        })
        .await
    }
}

#[uniffi::export]
impl AccessDevice {
    pub fn registration(&self) -> String {
        self.client.id.to_string()
    }
    pub fn display_name(&self) -> String {
        self.client.name.clone()
    }
    pub fn platform(&self) -> String {
        self.client.platform.clone()
    }
    pub fn is_current(&self) -> bool {
        self.client.current
    }

    pub async fn revoke(self: Arc<Self>) -> Result<(), MobileError> {
        blocking(move || {
            let shared = self
                .owner
                .upgrade()
                .ok_or_else(|| failure(Error::SessionChanged))?;
            self.client.revoke(&shared.broker).map_err(failure)
        })
        .await
    }
}
