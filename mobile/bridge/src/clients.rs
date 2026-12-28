//! Render access installations without exposing an arbitrary-id mutation to native UI.
use crate::{Mobile, MobileError, blocking};
use po_client::application::account::installations::{Installation, Installations};
use po_client::cloud_access::account::Error;
use po_client::cloud_access::devices::status::removal_code;
use std::sync::Arc;

#[derive(uniffi::Object)]
pub struct AccessDevice {
    client: Installation,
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
        let read = Installations::capture(&self.shared.broker).map_err(failure)?;
        blocking(move || {
            Ok(read
                .read()
                .map_err(failure)?
                .into_iter()
                .map(|client| Arc::new(AccessDevice { client }))
                .collect())
        })
        .await
    }
}

#[uniffi::export]
impl AccessDevice {
    pub fn registration(&self) -> String {
        self.client.registration()
    }
    pub fn display_name(&self) -> String {
        self.client.name().to_owned()
    }
    pub fn platform(&self) -> String {
        self.client.platform().to_owned()
    }
    pub fn is_current(&self) -> bool {
        self.client.is_current()
    }

    pub async fn revoke(self: Arc<Self>) -> Result<(), MobileError> {
        blocking(move || self.client.revoke().map_err(failure)).await
    }
}
