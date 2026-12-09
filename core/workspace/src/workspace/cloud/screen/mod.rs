//! A Cloud Computer's live screen, as data: the wire-level RFB client and the
//! frames and input it exchanges. Shared by desktop (which draws the frames
//! with GPUI, and adds WebRTC/H.264) and the phone apps (which draw them
//! natively); opening the stream itself is [`super::sandbox::SandboxTarget`].
pub mod keys;
pub mod rfb;

/// A decoded CPU BGRA8 desktop frame (`[B, G, R, 0xff]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Transport-agnostic user input and display control commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenCommand {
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
