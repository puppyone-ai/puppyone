//! Latest-frame handoff for GPUI. The wire protocols, command semantics
//! and stream statistics are shared in the Client's Server Access layer.

#[cfg(target_os = "macos")]
use crate::platform::videotoolbox::{HardwarePixelBuffer, VideoToolboxDecoder};
pub(crate) use po_client::server_access::screen::stream::ScreenFrame;
use po_client::server_access::screen::stream::StreamStats;

#[cfg(target_os = "macos")]
pub(crate) const WEBRTC_LABEL: &str = "WebRTC H.264 · VideoToolbox";
#[cfg(not(target_os = "macos"))]
pub(crate) const WEBRTC_LABEL: &str = "WebRTC H.264 · OpenH264";

use std::sync::{Arc, Mutex};

/// Decoded frame payload handed from any background transport to GPUI.
#[derive(Clone)]
pub(crate) enum FramePayload {
    Cpu(ScreenFrame),
    #[cfg(target_os = "macos")]
    Hardware(HardwarePixelBuffer),
}

/// Latest-frame handoff slot from background decoder thread to GPUI UI loop.
/// Overwriting keeps latency bounded by dropping stale unrendered frames.
#[derive(Clone)]
pub(crate) struct FrameSlot {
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
pub(crate) struct VideoToolboxSlotDecoder {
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

    fn update_stats(&self, stats: StreamStats) {
        FrameSlot::update_stats(self, stats);
    }
}

#[cfg(any(test, not(target_os = "macos")))]
pub(crate) struct CpuDecoder {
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
    fn update_stats(&self, stats: StreamStats) {
        FrameSlot::update_stats(self, stats)
    }
}

#[cfg(all(test, target_os = "macos", feature = "live-tests"))]
#[path = "../../../../../tests/regression/screen/live/po_app/platform/screen/mod.rs"]
mod e2e_live_tests;

#[cfg(test)]
#[path = "../../../../../tests/regression/screen/integration/po_app/platform/screen/machine_screen.rs"]
mod integration_tests;
