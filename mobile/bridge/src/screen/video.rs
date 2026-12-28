//! Shared native H.264 output for every admitted video route.
use super::*;
use po_client::server_access::screen::stream::{H264Decoder, H264Sink, StreamStats};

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

#[derive(Clone)]
pub(super) struct Video(pub(super) Arc<Inner>, pub(super) u64);
impl H264Sink for Video {
    type Decoder = Self;
    fn create_decoder(&self) -> Self {
        self.clone()
    }
    fn update_stats(&self, _: StreamStats) {}
}
impl H264Decoder for Video {
    fn decode_annex_b(&mut self, data: &[u8]) -> bool {
        let Some(output) = &self.0.output else {
            return false;
        };
        if !self.0.accepts_frame(self.1) {
            return false;
        }
        let Some(size) = output.decode(data.to_vec(), self.1) else {
            return false;
        };
        if !self.0.accepts_frame(self.1) || size.width == 0 || size.height == 0 {
            return false;
        }
        self.0.set(
            self.1,
            ScreenState::Live {
                width: size.width,
                height: size.height,
            },
        );
        true
    }
}
