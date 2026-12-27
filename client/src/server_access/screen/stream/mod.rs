//! A negotiated personal, virtual or Cloud screen: the wire-level RFB and WebRTC
//! H.264 clients and the frames and input they exchange. Shared by desktop
//! (which decodes H.264 via VideoToolbox and draws frames with GPUI) and the
//! phone apps (which decode and draw natively). The caller supplies a live transport.
pub mod keys;
pub mod rfb;
#[cfg(feature = "screen-webrtc")]
pub mod webrtc;

/// A decoded CPU BGRA8 desktop frame (`[B, G, R, 0xff]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Live transport quality telemetry (bitrate, loss, encoder FPS) for HUD diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamStats {
    /// Sender target, distinct from payload received in the last window.
    pub bitrate_kbps: u32,
    pub received_kbps: u32,
    /// Cumulative RTP video payload through the last receive window on this
    /// track. Excludes transport headers, input and TURN encapsulation.
    pub video_payload_bytes: Option<u64>,
    pub loss_permille: u32,
    pub encoder_fps: u32,
    pub decoded_fps: u32,
    /// Optional for older senders. These are encoded pixels, not window points.
    pub encoded_size: Option<(u32, u32)>,
    pub fps_limit: Option<u32>,
    pub skipped_frames: Option<u32>,
    /// Raw capture updates merged while a previous picture was in flight.
    pub coalesced_frames: Option<u32>,
    /// Wire allocation across displays, distinct from the codec target.
    /// Zero suspends a read-only preview. Older or ungrouped senders omit it.
    pub budget_kbps: Option<u32>,
    /// Monotonic time from transport startup to first successful decode.
    pub first_decode_ms: Option<u32>,
    /// Ordered data channel round trip, independent of video and OS input.
    pub input_rtt_us: Option<u32>,
    /// Per-frame averages. A zero value means not reported.
    pub capture_us: u32,
    pub encode_us: u32,
    pub write_us: u32,
    pub decode_us: u32,
}

/// Transport-agnostic user input and display control commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenCommand {
    Control(bool),
    Pointer { mask: u8, x: u16, y: u16 },
    Key { down: bool, keysym: u32 },
    Resize { width: u16, height: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportError {
    Closed,
    Protocol,
    Auth,
}

/// Where a transport hands each finished frame (the latest one wins).
pub trait FrameSink: Send {
    fn publish(&self, frame: ScreenFrame);
}

/// Platform H.264 Annex-B decoder created for one WebRTC video track
/// (VideoToolbox on macOS/iOS, MediaCodec on Android).
pub trait H264Decoder: Send + 'static {
    /// Decodes one Annex-B access unit and publishes the resulting frame.
    /// Returns `true` when a frame was produced.
    fn decode_annex_b(&mut self, annex_b: &[u8]) -> bool;
}

/// Platform display + telemetry target for the core WebRTC H.264 transport.
pub trait H264Sink: Clone + Send + Sync + 'static {
    type Decoder: H264Decoder;

    fn create_decoder(&self) -> Self::Decoder;
    fn update_stats(&self, stats: StreamStats);
}
