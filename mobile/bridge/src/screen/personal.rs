//! Personal screens use the machine relay, not a project workspace.
use super::*;
use po_client::cloud_access::account::model::Binding;
use po_client::server_access::screen::ScreenClient;

pub(super) struct Personal {
    account: Binding,
    device: String,
    admission: String,
    client: ScreenClient,
    pub(super) display: Mutex<Option<String>>,
    pub(super) displays: Mutex<Vec<String>>,
    pub(super) allowed: AtomicBool,
}

impl Personal {
    pub(super) fn new(shared: &Shared, target: &crate::MachineTarget) -> Result<Self, MobileError> {
        let device = target
            .device_id()
            .ok_or(MobileError::Configuration)?
            .to_owned();
        let account = shared
            .broker
            .signed_in_binding()
            .ok_or(MobileError::Configuration)?;
        let client = shared
            .places()
            .peers
            .peer(&device)
            .and_then(|p| ScreenClient::for_device(p.device))
            .ok_or_else(|| MobileError::Failed {
                reason: "Computer unavailable.".into(),
            })?;
        let peer = Self {
            account,
            device,
            admission: target.admission.clone(),
            client,
            display: Mutex::default(),
            displays: Mutex::default(),
            allowed: AtomicBool::new(false),
        };
        if !peer.current(shared) {
            return Err(MobileError::Failed {
                reason: "Computer unavailable.".into(),
            });
        }
        Ok(peer)
    }

    pub(super) fn target(&self, shared: &Shared) -> ScreenTarget {
        ScreenTarget::personal(
            &self.client,
            shared.broker.clone(),
            self.account.clone(),
            self.display.lock().unwrap().clone(),
        )
    }

    pub(super) fn current(&self, shared: &Shared) -> bool {
        let state = shared.places();
        state.belongs_to(&self.account)
            && state.peers.admission(&self.device) == Some(&self.admission)
            && state
                .peers
                .peer(&self.device)
                .is_some_and(|p| ScreenClient::for_device(p.device).as_ref() == Some(&self.client))
    }
}

pub(super) fn connection_failure(error: ScreenFailure) -> ScreenState {
    use ScreenFailure::*;
    use po_client::cloud_access::account::Error;
    use po_client::cloud_access::devices::status::removal_code;
    let message = match error {
        Disabled => return ScreenState::Off,
        NoDesktop => return ScreenState::NoDesktop { pending: false },
        Caller(e) | Signaling(e) if removal_code(&e).is_some() => {
            "Access from this device was revoked. Sign in again."
        }
        Caller(Error::Http(404 | 405 | 422) | Error::Response(404 | 405 | 422, ..)) => {
            "The server does not support this client registration. Check the server version."
        }
        Caller(Error::SecureStorage) => {
            "Could not verify this device's local identity. Unlock it and retry."
        }
        Caller(Error::Expired | Error::InvalidCredentials | Error::SessionChanged)
        | Signaling(Error::Expired | Error::InvalidCredentials | Error::SessionChanged) => {
            "This device's sign-in is no longer valid. Sign in again."
        }
        Caller(_) => {
            "This device could not register for computer access. Check the connection and retry."
        }
        Signaling(_) => "Could not reach the screen relay. Check the connection and retry.",
        Offline => "The other computer did not respond to the screen request.",
        Busy => "Screen busy. Close any other viewer and retry.",
        _ => "Could not connect to this display.",
    };
    ScreenState::Failed {
        message: message.into(),
    }
}
