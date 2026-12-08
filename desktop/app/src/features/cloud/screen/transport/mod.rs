//! Transport abstraction for Cloud Computer Screen streaming.
//!
//! Keeps session lifecycle, input mapping, and UI presentation decoupled from
//! wire protocols so accelerated RFB (`transport::rfb`) and WebRTC H.264
//! (`transport::webrtc`) share one clean command & frame boundary.
pub(super) mod rfb;
pub(super) mod webrtc;

#[cfg(target_os = "macos")]
use super::video::videotoolbox::HardwarePixelBuffer;
use std::sync::{Arc, Mutex};

/// A decoded CPU BGRA8 desktop frame (`[B, G, R, 0xff]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ScreenFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Decoded frame payload handed from any background transport to GPUI.
#[derive(Clone)]
pub(super) enum FramePayload {
    Cpu(ScreenFrame),
    #[cfg(target_os = "macos")]
    Hardware(HardwarePixelBuffer),
}

/// Transport-agnostic user input and display control commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ScreenCommand {
    Pointer { mask: u8, x: u16, y: u16 },
    Key { down: bool, keysym: u32 },
    Resize { width: u16, height: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TransportError {
    Closed,
    Protocol,
    Auth,
}

/// Live transport quality telemetry (bitrate, loss, encoder FPS) for HUD diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct StreamStats {
    pub bitrate_kbps: u32,
    pub loss_permille: u32,
    pub encoder_fps: u32,
}

/// Latest-frame handoff slot from background decoder thread to GPUI UI loop.
/// Overwriting keeps latency bounded by dropping stale unrendered frames.
#[derive(Clone)]
pub(super) struct FrameSlot {
    latest: Arc<Mutex<Option<FramePayload>>>,
    stats: Arc<Mutex<StreamStats>>,
    wake: async_channel::Sender<()>,
}

impl FrameSlot {
    pub fn pair() -> (Self, async_channel::Receiver<()>) {
        let (wake, rx) = async_channel::bounded(1);
        (
            Self {
                latest: Arc::new(Mutex::new(None)),
                stats: Arc::new(Mutex::new(StreamStats::default())),
                wake,
            },
            rx,
        )
    }

    pub fn publish(&self, frame: ScreenFrame) {
        self.publish_payload(FramePayload::Cpu(frame));
    }

    pub fn publish_payload(&self, payload: FramePayload) {
        *self.latest.lock().unwrap() = Some(payload);
        let _ = self.wake.try_send(());
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only WebRTC (macOS) reports stats
    pub fn update_stats(&self, stats: StreamStats) {
        *self.stats.lock().unwrap() = stats;
    }

    pub fn stats(&self) -> StreamStats {
        *self.stats.lock().unwrap()
    }

    pub fn take(&self) -> Option<FramePayload> {
        self.latest.lock().unwrap().take()
    }
}
