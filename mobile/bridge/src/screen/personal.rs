//! Personal screens use the machine relay, not a project workspace.
use super::*;
use po_workspace::cloud::auth::model::Binding;
use po_workspace::workspace::cloud::sandbox::ConnectedScreen;
use po_workspace::workspace::cloud::screen::{H264Decoder, H264Sink, StreamStats, webrtc};
use po_workspace::workspace::screen::{ScreenFailure, ScreenPort, ScreenTarget};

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
        let peer = Self {
            account,
            device,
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
                .is_some_and(|p| p.reachable())
    }
}

#[derive(Clone)]
struct Video(Arc<Inner>, u64);
impl H264Sink for Video {
    type Decoder = Self;
    fn create_decoder(&self) -> Self {
        self.clone()
    }
    fn stats(&self) -> StreamStats {
        StreamStats::default()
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
        self.0.set(ScreenState::Live {
            width: size.width,
            height: size.height,
        });
        true
    }
}

pub(super) async fn stream(inner: Arc<Inner>, run: u64, cancel: Cancellation) {
    let Some(peer) = &inner.personal else { return };
    if !peer.current(&inner.shared) {
        return inner.set(ScreenState::Unavailable);
    }
    let target = ScreenTarget::Personal {
        broker: inner.shared.broker.clone(),
        binding: peer.account.clone(),
        device: peer.device.clone(),
        display: peer.display.lock().unwrap().clone(),
    };
    let stop = cancel.clone();
    let session = blocking(move || target.connect(true, &stop)).await;
    if !inner.current(run) {
        return;
    }
    let session = match session {
        Ok(s) => s,
        Err(ScreenFailure::Disabled) => return inner.set(ScreenState::Off),
        Err(ScreenFailure::NoDesktop) => {
            return inner.set(ScreenState::NoDesktop { pending: false });
        }
        Err(ScreenFailure::Offline) => return inner.set(ScreenState::Unavailable),
        Err(ScreenFailure::Busy) => {
            return inner.set(ScreenState::Failed {
                message: "Screen busy.".into(),
            });
        }
        Err(_) => {
            return inner.set(ScreenState::Failed {
                message: "Could not connect to this display.".into(),
            });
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
        return inner.set(ScreenState::Unavailable);
    };
    let (tx, rx) = async_channel::bounded(256);
    {
        let mut commands = inner.commands.lock().unwrap();
        if !inner.current(run) || !peer.current(&inner.shared) {
            return;
        }
        peer.allowed.store(caps.control, Ordering::Release);
        *peer.displays.lock().unwrap() = caps.displays.into_iter().map(|d| d.id).collect();
        *commands = Some(tx);
    }
    inner.events.changed();
    let _ = webrtc::run_session(signal, ice_servers, rx, || {}, Video(inner.clone(), run)).await;
    if inner.current(run) {
        peer.enabled.store(false, Ordering::Release);
        peer.allowed.store(false, Ordering::Release);
        *inner.commands.lock().unwrap() = None;
        inner.set(ScreenState::Failed {
            message: "Screen disconnected. Reconnect to try again.".into(),
        });
    }
}
