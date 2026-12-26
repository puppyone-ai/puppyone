//! Personal screens use the machine relay, not a project workspace.
use super::*;
use po_client::cloud_access::account::model::Binding;
use po_client::cloud_access::computers::sandbox::ConnectedScreen;
use po_client::server_access::screen::stream::{H264Decoder, H264Sink, StreamStats, webrtc};
use po_client::server_access::screen::{ScreenClient, ScreenFailure, ScreenPort};

#[derive(uniffi::Record)]
pub struct VideoSize {
    pub width: u32,
    pub height: u32,
}

#[uniffi::export(with_foreign)]
pub trait VideoOutput: Send + Sync {
    /// One ordered Annex-B access unit. Return dimensions only after native presentation succeeds.
    fn decode(&self, data: Vec<u8>, generation: u64) -> Option<VideoSize>;
}

pub(super) struct Personal {
    account: Binding,
    device: String,
    client: ScreenClient,
    output: Arc<dyn VideoOutput>,
    pub(super) display: Mutex<Option<String>>,
    pub(super) displays: Mutex<Vec<String>>,
    pub(super) allowed: AtomicBool,
    pub(super) enabled: AtomicBool,
}

impl Personal {
    pub(super) fn new(
        shared: &Shared,
        id: &str,
        output: Arc<dyn VideoOutput>,
    ) -> Result<Self, MobileError> {
        let device = id
            .strip_prefix("device:")
            .ok_or(MobileError::Configuration)?
            .to_owned();
        let account = shared
            .broker
            .signed_in_binding()
            .ok_or(MobileError::Configuration)?;
        let client = shared.places.lock().unwrap().peers.peer(&device)
            .and_then(|p| ScreenClient::for_device(p.device))
            .ok_or_else(|| MobileError::Failed { reason: "Computer unavailable.".into() })?;
        let peer = Self {
            account,
            device,
            client,
            output,
            display: Mutex::default(),
            displays: Mutex::default(),
            allowed: AtomicBool::new(false),
            enabled: AtomicBool::new(false),
        };
        if !peer.current(shared) {
            return Err(MobileError::Failed {
                reason: "Computer unavailable.".into(),
            });
        }
        Ok(peer)
    }

    pub(super) fn current(&self, shared: &Shared) -> bool {
        shared.broker.signed_in_binding().as_ref() == Some(&self.account)
            && shared
                .places
                .lock()
                .unwrap()
                .peers
                .peer(&self.device)
                .is_some_and(|p| ScreenClient::for_device(p.device).as_ref() == Some(&self.client))
    }
}

#[derive(Clone)]
struct Video(Arc<Inner>, u64);
impl H264Sink for Video {
    type Decoder = Self;
    fn create_decoder(&self) -> Self {
        self.clone()
    }
    fn update_stats(&self, _: StreamStats) {}
}
impl H264Decoder for Video {
    fn decode_annex_b(&mut self, data: &[u8]) -> bool {
        let Some(peer) = &self.0.personal else {
            return false;
        };
        if !self.0.current(self.1) || !peer.current(&self.0.shared) {
            return false;
        }
        let Some(size) = peer.output.decode(data.to_vec(), self.1) else {
            return false;
        };
        if !self.0.current(self.1) || size.width == 0 || size.height == 0 {
            return false;
        }
        self.0.set(self.1, ScreenState::Live {
            width: size.width,
            height: size.height,
        });
        true
    }
}

pub(super) fn connection_failure(error: ScreenFailure) -> ScreenState {
    use po_client::cloud_access::account::Error;
    use po_client::cloud_access::devices::status::removal_code;
    use ScreenFailure::*;
    let message = match error {
        Disabled => return ScreenState::Off,
        NoDesktop => return ScreenState::NoDesktop { pending: false },
        Caller(e) | Signaling(e) if removal_code(&e).is_some() =>
            "Access from this device was revoked. Sign in again.",
        Caller(Error::Http(404 | 405 | 422) | Error::Response(404 | 405 | 422, ..)) =>
            "The server does not support this client registration. Check the server version.",
        Caller(Error::SecureStorage) =>
            "Could not verify this device's local identity. Unlock it and retry.",
        Caller(Error::Expired | Error::InvalidCredentials | Error::SessionChanged)
        | Signaling(Error::Expired | Error::InvalidCredentials | Error::SessionChanged) =>
            "This device's sign-in is no longer valid. Sign in again.",
        Caller(_) => "This device could not register for computer access. Check the connection and retry.",
        Signaling(_) => "Could not reach the screen relay. Check the connection and retry.",
        Offline => "The other computer did not respond to the screen request.",
        Busy => "Screen busy. Close any other viewer and retry.",
        _ => "Could not connect to this display.",
    };
    ScreenState::Failed { message: message.into() }
}

pub(super) async fn stream(inner: Arc<Inner>, run: u64, cancel: Cancellation) {
    let Some(peer) = &inner.personal else { return };
    if !peer.current(&inner.shared) {
        return inner.set(run, ScreenState::Unavailable);
    }
    let requested = peer.display.lock().unwrap().clone();
    let target = peer.client.target(
        inner.shared.broker.clone(),
        peer.account.clone(),
        requested.clone(),
    );
    let stop = cancel.clone();
    let session = blocking(move || target.connect_with_inventory(true, &stop)).await;
    if !inner.current(run) {
        return;
    }
    let session = match session {
        Ok(s) => s,
        Err(rejection) => {
            let missing = !rejection.alternatives.is_empty();
            {
                let mut choices = peer.displays.lock().unwrap();
                if !inner.current(run) || !peer.current(&inner.shared) {
                    return;
                }
                *choices = rejection.alternatives.into_iter().map(|d| d.id).collect();
            }
            let failure = if missing {
                ScreenState::Failed {
                    message: "This display is no longer available. Choose another display.".into(),
                }
            } else {
                connection_failure(rejection.reason)
            };
            return inner.set(run, failure);
        }
    };
    let (
        ConnectedScreen::WebRtc {
            signal,
            ice_servers,
            ..
        },
        Some(caps),
    ) = (session.transport, session.capabilities)
    else {
        return inner.set(run, ScreenState::Unavailable);
    };
    let (tx, rx) = async_channel::bounded(256);
    {
        let mut commands = inner.commands.lock().unwrap();
        if !inner.current(run) || !peer.current(&inner.shared) {
            return;
        }
        let mut display = peer.display.lock().unwrap();
        if *display != requested { return; }
        *display = session.selected_display;
        peer.allowed.store(caps.control, Ordering::Release);
        *peer.displays.lock().unwrap() = caps.displays.into_iter().map(|d| d.id).collect();
        *commands = Some(tx);
    }
    inner.events.changed();
    let _ = webrtc::run_session(signal, ice_servers, rx, || {}, Video(inner.clone(), run)).await;
    {
        let mut commands = inner.commands.lock().unwrap();
        if !inner.current(run) { return; }
        peer.enabled.store(false, Ordering::Release);
        peer.allowed.store(false, Ordering::Release);
        *commands = None;
    }
    inner.set(run, ScreenState::Failed {
        message: "Screen disconnected. Reconnect to try again.".into(),
    });
}
