//! Transport abstraction for personal and virtual machine screens.
//!
//! Keeps session lifecycle, input mapping, and UI presentation decoupled from
//! wire protocols so accelerated RFB (`transport::rfb`) and WebRTC H.264
//! (`transport::webrtc`, backed by `po-client` + macOS VideoToolbox) share
//! one clean command & frame boundary.
/// Both wire-level transports (RFB and WebRTC) and the frame/input types live
/// in core and are shared with phone apps. The desktop supplies VideoToolbox
/// on macOS and the portable OpenH264 decoder on Linux and Windows.
pub(super) use po_client::server_access::screen::stream::{
    ScreenCommand, ScreenFrame, StreamStats, TransportError, rfb,
};

#[cfg(target_os = "macos")]
use super::video::videotoolbox::{HardwarePixelBuffer, VideoToolboxDecoder};
use std::sync::{Arc, Mutex};

/// Decoded frame payload handed from any background transport to GPUI.
#[derive(Clone)]
pub(super) enum FramePayload {
    Cpu(ScreenFrame),
    #[cfg(target_os = "macos")]
    Hardware(HardwarePixelBuffer),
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

impl po_client::server_access::screen::stream::FrameSink for FrameSlot {
    fn publish(&self, frame: ScreenFrame) {
        FrameSlot::publish(self, frame);
    }
}

#[cfg(target_os = "macos")]
pub(super) struct VideoToolboxSlotDecoder {
    decoder: VideoToolboxDecoder,
    slot: FrameSlot,
}

#[cfg(target_os = "macos")]
impl po_client::server_access::screen::stream::H264Decoder for VideoToolboxSlotDecoder {
    fn decode_annex_b(&mut self, annex_b: &[u8]) -> bool {
        if let Some(hw_buf) = self.decoder.decode_annex_b(annex_b) {
            self.slot.publish_payload(FramePayload::Hardware(hw_buf));
            true
        } else {
            false
        }
    }
}

#[cfg(target_os = "macos")]
impl po_client::server_access::screen::stream::H264Sink for FrameSlot {
    type Decoder = VideoToolboxSlotDecoder;

    fn create_decoder(&self) -> Self::Decoder {
        VideoToolboxSlotDecoder {
            decoder: VideoToolboxDecoder::new(),
            slot: self.clone(),
        }
    }

    fn stats(&self) -> StreamStats {
        FrameSlot::stats(self)
    }

    fn update_stats(&self, stats: StreamStats) {
        FrameSlot::update_stats(self, stats);
    }
}

#[cfg(any(test, not(target_os = "macos")))]
pub(super) struct CpuDecoder {
    slot: FrameSlot,
    decoder: Option<openh264::decoder::Decoder>,
}
#[cfg(any(test, not(target_os = "macos")))]
impl po_client::server_access::screen::stream::H264Decoder for CpuDecoder {
    fn decode_annex_b(&mut self, data: &[u8]) -> bool {
        use openh264::formats::YUVSource;
        let Some(decoder) = self.decoder.as_mut() else {
            return false;
        };
        let Ok(Some(image)) = decoder.decode(data) else {
            return false;
        };
        let (width, height) = image.dimensions();
        if width.saturating_mul(height) > 33_554_432 {
            return false;
        }
        let mut bgra = vec![0; width * height * 4];
        image.write_rgba8(&mut bgra);
        for p in bgra.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        self.slot.publish(ScreenFrame {
            width: width as u32,
            height: height as u32,
            bgra,
        });
        true
    }
}
#[cfg(not(target_os = "macos"))]
impl po_client::server_access::screen::stream::H264Sink for FrameSlot {
    type Decoder = CpuDecoder;
    fn create_decoder(&self) -> Self::Decoder {
        CpuDecoder {
            slot: self.clone(),
            decoder: openh264::decoder::Decoder::new().ok(),
        }
    }
    fn stats(&self) -> StreamStats {
        FrameSlot::stats(self)
    }
    fn update_stats(&self, stats: StreamStats) {
        FrameSlot::update_stats(self, stats)
    }
}

pub(super) mod webrtc {
    use super::{FrameSlot, ScreenCommand, TransportError};
    use po_client::cloud_access::{account::ScreenSocket, computers::sandbox::IceServerSpec};

    pub(in crate::features::cloud::screen) async fn run_session<F>(
        signal: ScreenSocket,
        ice_servers: Vec<IceServerSpec>,
        cmd_rx: async_channel::Receiver<ScreenCommand>,
        on_connected: F,
        slot: FrameSlot,
    ) -> Result<(), TransportError>
    where
        F: FnOnce() + Send + 'static,
    {
        {
            po_client::server_access::screen::stream::webrtc::run_session(
                signal,
                ice_servers,
                cmd_rx,
                on_connected,
                slot,
            )
            .await
        }
    }
}

#[cfg(all(test, target_os = "macos", feature = "live-tests"))]
#[path = "../../../../../../../tests/regression/screen/live/po_app/cloud/screen/transport/mod.rs"]
mod e2e_live_tests;

#[cfg(test)]
#[path = "../../../../../../../tests/regression/screen/integration/po_app/cloud/screen/transport/machine_screen.rs"]
mod integration_tests;
