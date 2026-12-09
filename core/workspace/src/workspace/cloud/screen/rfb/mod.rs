//! Pure RFB 3.8 client (`RFC 6143` + TigerVNC `Tight/JPEG`, `ContinuousUpdates`,
//! `Fence`, `Cursor`, and `ExtendedDesktopSize`) over a ticketed [`ScreenSocket`].
//!
//! Decodes directly into BGRA8 (`[B, G, R, 0xff]`, GPUI's native layout) and
//! strictly isolates the remote clipboard.
mod framebuffer;
mod tight;
mod zrle;

use super::{FrameSink, ScreenCommand, TransportError};
use crate::cloud::auth::{ScreenReceiver, ScreenSender, ScreenSocket};
use flate2::Decompress;
use framebuffer::Framebuffer;
use futures_util::{
    future::{Either, select},
    pin_mut,
};
use std::sync::{Arc, Mutex};
use tight::TightDecoder;
use zrle::{decode_zrle, inflate_stream};

pub(super) const MAX_PACKET_BYTES: usize = 32 * 1024 * 1024;
pub(super) const MAX_INFLATED_BYTES: usize = 32 * 1024 * 1024;

const ENC_RAW: i32 = 0;
const ENC_COPY_RECT: i32 = 1;
const ENC_ZLIB: i32 = 6;
const ENC_TIGHT: i32 = 7;
const ENC_ZRLE: i32 = 16;
/// Tight JPEG quality level 6 (~70% quality: sharp UI + 5–10× smaller photo/scroll updates).
const ENC_QUALITY_LEVEL_6: i32 = -26;
/// Fast zlib compression level 2 (low encoder CPU latency on cloud sandboxes).
const ENC_COMPRESS_LEVEL_2: i32 = -254;
const ENC_DESKTOP_SIZE: i32 = -223;
const ENC_CURSOR: i32 = -239;
const ENC_EXTENDED_DESKTOP_SIZE: i32 = -308;
const ENC_FENCE: i32 = -312;
const ENC_CONTINUOUS_UPDATES: i32 = -313;

const FENCE_FLAG_REQUEST: u32 = 1 << 31;
const FENCE_FLAG_SYNC_MASK: u32 = 0x07;

#[derive(Default)]
struct DesktopResizeState {
    screen: Option<(u32, u32)>,
    pending: Option<(u16, u16)>,
}

pub(super) struct ByteReader {
    rx: ScreenReceiver,
    buf: Vec<u8>,
    pos: usize,
}

impl ByteReader {
    pub fn new(rx: ScreenReceiver) -> Self {
        Self {
            rx,
            buf: Vec::with_capacity(65536),
            pos: 0,
        }
    }

    async fn ensure(&mut self, needed: usize) -> Result<(), TransportError> {
        if needed > MAX_PACKET_BYTES {
            return Err(TransportError::Protocol);
        }
        while self.buf.len() - self.pos < needed {
            if self.pos > 0 && (self.pos >= 65536 || self.pos * 2 >= self.buf.len()) {
                self.buf.drain(..self.pos);
                self.pos = 0;
            }
            let chunk = self.rx.recv().await.ok_or(TransportError::Closed)?;
            if !chunk.is_empty() {
                self.buf.extend_from_slice(&chunk);
            }
        }
        Ok(())
    }

    pub async fn read_exact(&mut self, len: usize) -> Result<Vec<u8>, TransportError> {
        self.ensure(len).await?;
        let out = self.buf[self.pos..self.pos + len].to_vec();
        self.pos += len;
        Ok(out)
    }

    pub async fn skip(&mut self, mut len: usize) -> Result<(), TransportError> {
        if len > MAX_PACKET_BYTES {
            return Err(TransportError::Protocol);
        }
        while len > 0 {
            let buffered = self.buf.len() - self.pos;
            if buffered > 0 {
                let step = buffered.min(len);
                self.pos += step;
                len -= step;
                if self.pos == self.buf.len() {
                    self.buf.clear();
                    self.pos = 0;
                }
            } else {
                self.ensure(1).await?;
            }
        }
        Ok(())
    }

    pub async fn u8(&mut self) -> Result<u8, TransportError> {
        self.ensure(1).await?;
        let v = self.buf[self.pos];
        self.pos += 1;
        Ok(v)
    }

    pub async fn u16_be(&mut self) -> Result<u16, TransportError> {
        self.ensure(2).await?;
        let v = u16::from_be_bytes([self.buf[self.pos], self.buf[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }

    pub async fn u32_be(&mut self) -> Result<u32, TransportError> {
        self.ensure(4).await?;
        let b = &self.buf[self.pos..self.pos + 4];
        let v = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        self.pos += 4;
        Ok(v)
    }

    pub async fn i32_be(&mut self) -> Result<i32, TransportError> {
        Ok(self.u32_be().await? as i32)
    }
}

pub async fn run_session(
    socket: ScreenSocket,
    commands: async_channel::Receiver<ScreenCommand>,
    on_connected: impl FnOnce(),
    frames: impl FrameSink,
) -> Result<(), TransportError> {
    let (tx, rx) = socket.into_split();
    let mut reader = ByteReader::new(rx);
    let mut fb = negotiate(&tx, &mut reader).await?;
    on_connected();

    let resize_state = Arc::new(Mutex::new(DesktopResizeState::default()));
    let read_fut = read_loop(tx.clone(), reader, &mut fb, frames, resize_state.clone());
    let send_fut = command_loop(tx, commands, resize_state);
    pin_mut!(read_fut, send_fut);
    match select(read_fut, send_fut).await {
        Either::Left((res, _)) => res,
        Either::Right((res, _)) => res,
    }
}

async fn negotiate(
    tx: &ScreenSender,
    reader: &mut ByteReader,
) -> Result<Framebuffer, TransportError> {
    let greeting = reader.read_exact(12).await?;
    if &greeting[..4] != b"RFB " || greeting[11] != b'\n' {
        return Err(TransportError::Protocol);
    }
    let minor = std::str::from_utf8(&greeting[8..11])
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or(TransportError::Protocol)?;
    let (version_reply, minor_ver): (&[u8; 12], u16) = if minor >= 8 {
        (b"RFB 003.008\n", 8)
    } else if minor == 7 {
        (b"RFB 003.007\n", 7)
    } else if minor >= 3 {
        (b"RFB 003.003\n", 3)
    } else {
        return Err(TransportError::Protocol);
    };
    tx.send(version_reply.to_vec())
        .await
        .map_err(|_| TransportError::Closed)?;

    if minor_ver >= 7 {
        let count = usize::from(reader.u8().await?);
        if count == 0 {
            let reason_len = reader.u32_be().await? as usize;
            reader.skip(reason_len).await?;
            return Err(TransportError::Auth);
        }
        let types = reader.read_exact(count).await?;
        if !types.contains(&1) {
            return Err(TransportError::Auth);
        }
        tx.send(vec![1])
            .await
            .map_err(|_| TransportError::Closed)?;
        if minor_ver == 8 && reader.u32_be().await? != 0 {
            let reason_len = reader.u32_be().await? as usize;
            reader.skip(reason_len).await?;
            return Err(TransportError::Auth);
        }
    } else if reader.u32_be().await? != 1 {
        return Err(TransportError::Auth);
    }

    // ClientInit: shared = 1 so reconnects never evict the desktop session.
    tx.send(vec![1])
        .await
        .map_err(|_| TransportError::Closed)?;
    let width = reader.u16_be().await?;
    let height = reader.u16_be().await?;
    reader.skip(16).await?;
    let name_len = reader.u32_be().await? as usize;
    if name_len > 65536 {
        return Err(TransportError::Protocol);
    }
    reader.skip(name_len).await?;
    let fb = Framebuffer::new(width, height)?;

    // SetPixelFormat (32bpp, depth 24, LE, R<<16 | G<<8 | B -> wire [B, G, R, _]),
    // SetEncodings (CopyRect + Tight/JPEG + ZRLE + ContinuousUpdates + Fence + Cursor),
    // and the initial non-incremental FramebufferUpdateRequest.
    let mut init_batch = Vec::with_capacity(96);
    init_batch.extend_from_slice(&[
        0, 0, 0, 0, // SetPixelFormat + pad
        32, 24, 0, 1, // 32bpp, 24-bit depth, little-endian, true-colour
        0, 255, 0, 255, 0, 255, // r/g/b max = 255
        16, 8, 0, // shifts: R=16, G=8, B=0 -> LE bytes [B, G, R, X]
        0, 0, 0, // pad
    ]);
    let encodings = [
        ENC_COPY_RECT,
        ENC_TIGHT,
        ENC_ZRLE,
        ENC_ZLIB,
        ENC_RAW,
        ENC_COMPRESS_LEVEL_2,
        ENC_QUALITY_LEVEL_6,
        ENC_CONTINUOUS_UPDATES,
        ENC_FENCE,
        ENC_CURSOR,
        ENC_EXTENDED_DESKTOP_SIZE,
        ENC_DESKTOP_SIZE,
    ];
    init_batch.extend_from_slice(&[2, 0]);
    init_batch.extend_from_slice(&(encodings.len() as u16).to_be_bytes());
    for enc in encodings {
        init_batch.extend_from_slice(&enc.to_be_bytes());
    }
    append_fb_request(&mut init_batch, false, width, height);
    tx.send(init_batch)
        .await
        .map_err(|_| TransportError::Closed)?;
    Ok(fb)
}

fn append_fb_request(out: &mut Vec<u8>, incremental: bool, width: u16, height: u16) {
    out.push(3);
    out.push(u8::from(incremental));
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&height.to_be_bytes());
}

fn encode_enable_continuous_updates(enable: bool, width: u16, height: u16) -> Vec<u8> {
    let mut msg = Vec::with_capacity(10);
    msg.push(150);
    msg.push(u8::from(enable));
    msg.extend_from_slice(&0u16.to_be_bytes());
    msg.extend_from_slice(&0u16.to_be_bytes());
    msg.extend_from_slice(&width.to_be_bytes());
    msg.extend_from_slice(&height.to_be_bytes());
    msg
}

fn encode_fence_reply(flags: u32, payload: &[u8]) -> Vec<u8> {
    let reply_flags = flags & FENCE_FLAG_SYNC_MASK;
    let mut msg = Vec::with_capacity(9 + payload.len());
    msg.extend_from_slice(&[248, 0, 0, 0]);
    msg.extend_from_slice(&reply_flags.to_be_bytes());
    msg.push(payload.len().min(64) as u8);
    msg.extend_from_slice(&payload[..payload.len().min(64)]);
    msg
}

fn encode_set_desktop_size(width: u16, height: u16, id: u32, flags: u32) -> Vec<u8> {
    let w = (width & !1).clamp(320, 4096);
    let h = (height & !1).clamp(240, 4096);
    let mut msg = Vec::with_capacity(24);
    msg.extend_from_slice(&[251, 0]);
    msg.extend_from_slice(&w.to_be_bytes());
    msg.extend_from_slice(&h.to_be_bytes());
    msg.extend_from_slice(&[1, 0]);
    msg.extend_from_slice(&id.to_be_bytes());
    msg.extend_from_slice(&0u16.to_be_bytes());
    msg.extend_from_slice(&0u16.to_be_bytes());
    msg.extend_from_slice(&w.to_be_bytes());
    msg.extend_from_slice(&h.to_be_bytes());
    msg.extend_from_slice(&flags.to_be_bytes());
    msg
}

async fn command_loop(
    tx: ScreenSender,
    commands: async_channel::Receiver<ScreenCommand>,
    resize_state: Arc<Mutex<DesktopResizeState>>,
) -> Result<(), TransportError> {
    while let Ok(cmd) = commands.recv().await {
        let packet = match cmd {
            ScreenCommand::Pointer { mask, x, y } => {
                let [xh, xl] = x.to_be_bytes();
                let [yh, yl] = y.to_be_bytes();
                Some(vec![5, mask, xh, xl, yh, yl])
            }
            ScreenCommand::Key { down, keysym } => {
                let [k0, k1, k2, k3] = keysym.to_be_bytes();
                Some(vec![4, u8::from(down), 0, 0, k0, k1, k2, k3])
            }
            ScreenCommand::Resize { width, height } => {
                let screen = {
                    let mut state = resize_state.lock().unwrap();
                    if let Some(screen) = state.screen {
                        Some(screen)
                    } else {
                        state.pending = Some((width, height));
                        None
                    }
                };
                screen.map(|(id, flags)| encode_set_desktop_size(width, height, id, flags))
            }
        };
        if let Some(bytes) = packet {
            tx.send(bytes).await.map_err(|_| TransportError::Closed)?;
        }
    }
    Ok(())
}

async fn read_loop(
    tx: ScreenSender,
    mut reader: ByteReader,
    fb: &mut Framebuffer,
    frames: impl FrameSink,
    resize_state: Arc<Mutex<DesktopResizeState>>,
) -> Result<(), TransportError> {
    let mut zlib = Decompress::new(true);
    let mut zrle = Decompress::new(true);
    let mut tight = TightDecoder::new();
    let mut inflate_buf = Vec::new();
    let mut continuous_updates = false;

    loop {
        match reader.u8().await? {
            0 => {
                let _ = reader.u8().await?;
                let rects = reader.u16_be().await?;
                let mut painted = false;
                let mut resized = false;
                let mut deferred_resize: Option<Vec<u8>> = None;
                for _ in 0..rects {
                    let x = reader.u16_be().await?;
                    let y = reader.u16_be().await?;
                    let w = reader.u16_be().await?;
                    let h = reader.u16_be().await?;
                    let enc = reader.i32_be().await?;
                    match enc {
                        ENC_RAW => {
                            fb.check_rect(x, y, w, h)?;
                            let raw = reader
                                .read_exact(usize::from(w) * usize::from(h) * 4)
                                .await?;
                            fb.blit_bgra(x, y, w, h, &raw)?;
                            painted = true;
                        }
                        ENC_COPY_RECT => {
                            let sx = reader.u16_be().await?;
                            let sy = reader.u16_be().await?;
                            fb.copy_rect(x, y, w, h, sx, sy)?;
                            painted = true;
                        }
                        ENC_ZLIB => {
                            fb.check_rect(x, y, w, h)?;
                            let len = reader.u32_be().await? as usize;
                            let compressed = reader.read_exact(len).await?;
                            let expected = usize::from(w) * usize::from(h) * 4;
                            inflate_stream(
                                &mut zlib,
                                &compressed,
                                Some(expected),
                                &mut inflate_buf,
                            )?;
                            fb.blit_bgra(x, y, w, h, &inflate_buf)?;
                            painted = true;
                        }
                        ENC_TIGHT => {
                            tight.decode_rect(&mut reader, fb, x, y, w, h).await?;
                            painted = true;
                        }
                        ENC_ZRLE => {
                            fb.check_rect(x, y, w, h)?;
                            let len = reader.u32_be().await? as usize;
                            let compressed = reader.read_exact(len).await?;
                            inflate_stream(&mut zrle, &compressed, None, &mut inflate_buf)?;
                            decode_zrle(fb, x, y, w, h, &inflate_buf)?;
                            painted = true;
                        }
                        ENC_DESKTOP_SIZE => {
                            if (w, h) != (fb.width, fb.height) {
                                *fb = Framebuffer::new(w, h)?;
                                resized = true;
                            }
                        }
                        ENC_CURSOR => {
                            // RFC 6143 §7.8.1 Cursor pseudo-encoding: advertising -239
                            // instructs Xvnc to stop compositing a lagging software pointer
                            // into framebuffer frames so the user interacts with one
                            // zero-latency native cursor.
                            let pixels = usize::from(w)
                                .checked_mul(usize::from(h))
                                .and_then(|n| n.checked_mul(4))
                                .ok_or(TransportError::Protocol)?;
                            let mask = usize::from(w)
                                .div_ceil(8)
                                .checked_mul(usize::from(h))
                                .ok_or(TransportError::Protocol)?;
                            let total = pixels.checked_add(mask).ok_or(TransportError::Protocol)?;
                            reader.skip(total).await?;
                        }
                        ENC_EXTENDED_DESKTOP_SIZE => {
                            let screens = usize::from(reader.u8().await?);
                            reader.skip(3).await?;
                            let mut first = None;
                            for i in 0..screens {
                                let id = reader.u32_be().await?;
                                reader.skip(8).await?;
                                let flags = reader.u32_be().await?;
                                if i == 0 {
                                    first = Some((id, flags));
                                }
                            }
                            let (id, flags) = first.unwrap_or((0, 0));
                            {
                                let mut state = resize_state.lock().unwrap();
                                state.screen = Some((id, flags));
                                if let Some((pw, ph)) = state.pending.take() {
                                    deferred_resize =
                                        Some(encode_set_desktop_size(pw, ph, id, flags));
                                }
                            }
                            // x == 1 && y != 0 indicates a rejected client resize; keep current dimensions.
                            let rejected = x == 1 && y != 0;
                            if !rejected && (w, h) != (fb.width, fb.height) {
                                *fb = Framebuffer::new(w, h)?;
                                resized = true;
                            }
                        }
                        _ => return Err(TransportError::Protocol),
                    }
                }
                if painted {
                    frames.publish(fb.snapshot());
                }
                if let Some(msg) = deferred_resize {
                    tx.send(msg).await.map_err(|_| TransportError::Closed)?;
                }
                if continuous_updates {
                    if resized {
                        // Refresh continuous update bounds and pull full frame for the new size.
                        let mut batch = encode_enable_continuous_updates(true, fb.width, fb.height);
                        append_fb_request(&mut batch, false, fb.width, fb.height);
                        tx.send(batch).await.map_err(|_| TransportError::Closed)?;
                    }
                } else {
                    let mut req = Vec::with_capacity(10);
                    append_fb_request(&mut req, !resized, fb.width, fb.height);
                    tx.send(req).await.map_err(|_| TransportError::Closed)?;
                }
            }
            1 => {
                // SetColourMapEntries (unused in true-colour mode): pad + first_colour + count.
                let _ = reader.u8().await?;
                let _ = reader.u16_be().await?;
                let count = usize::from(reader.u16_be().await?);
                reader.skip(count.saturating_mul(6)).await?;
            }
            2 => {} // Bell.
            3 => {
                // ServerCutText: intentionally discarded so remote clipboards never leak locally.
                reader.skip(3).await?;
                let len = reader.u32_be().await? as usize;
                reader.skip(len).await?;
            }
            150 => {
                // EndOfContinuousUpdates: TigerVNC signals ContinuousUpdates support.
                // Enable streaming immediately so the server pushes dirty frames without
                // waiting 1 RTT per FramebufferUpdateRequest.
                if !continuous_updates {
                    continuous_updates = true;
                    let msg = encode_enable_continuous_updates(true, fb.width, fb.height);
                    tx.send(msg).await.map_err(|_| TransportError::Closed)?;
                }
            }
            248 => {
                // TigerVNC Fence: echo server congestion/RTT probes immediately so
                // ContinuousUpdates paces smoothly at line rate without bufferbloat.
                reader.skip(3).await?;
                let flags = reader.u32_be().await?;
                let len = usize::from(reader.u8().await?);
                if len > 64 {
                    return Err(TransportError::Protocol);
                }
                let payload = reader.read_exact(len).await?;
                if flags & FENCE_FLAG_REQUEST != 0 {
                    tx.send(encode_fence_reply(flags, &payload))
                        .await
                        .map_err(|_| TransportError::Closed)?;
                }
            }
            _ => return Err(TransportError::Protocol),
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;
    use flate2::{Compress, FlushCompress};

    fn deflate_sync(comp: &mut Compress, raw: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; raw.len() + 64];
        let before = comp.total_out();
        comp.compress(raw, &mut out, FlushCompress::Sync).unwrap();
        out.truncate((comp.total_out() - before) as usize);
        out
    }

    /// The latest frame and a wake, like desktop's frame slot.
    #[derive(Clone)]
    struct TestSlot(Arc<Mutex<Option<super::super::ScreenFrame>>>, async_channel::Sender<()>);
    impl TestSlot {
        fn pair() -> (Self, async_channel::Receiver<()>) {
            let (wake, rx) = async_channel::bounded(1);
            (Self(Arc::default(), wake), rx)
        }
    }
    impl FrameSink for TestSlot {
        fn publish(&self, frame: super::super::ScreenFrame) {
            *self.0.lock().unwrap() = Some(frame);
            let _ = self.1.try_send(());
        }
    }

    fn block_on<F: std::future::Future>(fut: F) -> F::Output {
        struct ThreadWaker(std::thread::Thread);
        impl std::task::Wake for ThreadWaker {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = std::task::Waker::from(Arc::new(ThreadWaker(std::thread::current())));
        let mut cx = std::task::Context::from_waker(&waker);
        let mut fut = std::pin::pin!(fut);
        loop {
            match fut.as_mut().poll(&mut cx) {
                std::task::Poll::Ready(out) => return out,
                std::task::Poll::Pending => std::thread::park(),
            }
        }
    }

    #[test]
    fn rfb_session_handles_continuous_updates_fence_tight_cursor_zrle_copyrect_resize_and_input() {
        let (client_sock, server_sock) = ScreenSocket::pair();
        let (cmd_tx, cmd_rx) = async_channel::unbounded();
        let (slot, wake_rx) = TestSlot::pair();

        let server = std::thread::spawn(move || {
            block_on(async move {
                // Fragmented greeting across 2 WebSocket frames.
                server_sock.send(b"RFB 00".to_vec()).await.unwrap();
                server_sock.send(b"3.008\n".to_vec()).await.unwrap();
                assert_eq!(server_sock.recv().await.unwrap(), b"RFB 003.008\n");

                // Security types: [1 (None)] -> SecurityResult 0.
                server_sock.send(vec![1, 1]).await.unwrap();
                assert_eq!(server_sock.recv().await.unwrap(), vec![1]);
                server_sock.send(0u32.to_be_bytes().to_vec()).await.unwrap();

                // ClientInit (shared = 1) -> ServerInit (4x2 desktop named "po").
                assert_eq!(server_sock.recv().await.unwrap(), vec![1]);
                let mut init = Vec::new();
                init.extend_from_slice(&4u16.to_be_bytes());
                init.extend_from_slice(&2u16.to_be_bytes());
                init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
                init.extend_from_slice(&2u32.to_be_bytes());
                init.extend_from_slice(b"po");
                server_sock.send(init).await.unwrap();

                // Receive SetPixelFormat + SetEncodings + initial FramebufferUpdateRequest.
                let setup = server_sock.recv().await.unwrap();
                assert_eq!(setup[0], 0);
                for enc in [ENC_TIGHT, ENC_CONTINUOUS_UPDATES, ENC_FENCE, ENC_CURSOR] {
                    assert!(
                        setup.windows(4).any(|w| w == enc.to_be_bytes()),
                        "SetEncodings must advertise {enc}"
                    );
                }

                // Announce ContinuousUpdates support (server message 150) + Fence request (248).
                server_sock.send(vec![150]).await.unwrap();
                let enable_cu = server_sock.recv().await.unwrap();
                assert_eq!(enable_cu, vec![150, 1, 0, 0, 0, 0, 0, 4, 0, 2]);

                let mut fence_req = vec![248, 0, 0, 0];
                fence_req.extend_from_slice(&(FENCE_FLAG_REQUEST | 0x01).to_be_bytes());
                fence_req.push(2);
                fence_req.extend_from_slice(b"ok");
                server_sock.send(fence_req).await.unwrap();
                let fence_reply = server_sock.recv().await.unwrap();
                assert_eq!(fence_reply[0], 248);
                assert_eq!(u32::from_be_bytes(fence_reply[4..8].try_into().unwrap()), 0x01);
                assert_eq!(&fence_reply[8..], &[2, b'o', b'k']);

                // Send ServerCutText (ignored), then ExtendedDesktopSize + Cursor + Tight Fill + ZRLE + CopyRect.
                let mut cut = vec![3, 0, 0, 0];
                cut.extend_from_slice(&6u32.to_be_bytes());
                cut.extend_from_slice(b"secret");
                server_sock.send(cut).await.unwrap();

                let mut zrle_comp = Compress::new(flate2::Compression::default(), true);
                let zrle_tile = deflate_sync(&mut zrle_comp, &[1, 0x11, 0x22, 0x33]);

                let mut update = vec![0, 0];
                update.extend_from_slice(&5u16.to_be_bytes());
                // Rect 1: ExtendedDesktopSize (4x2, screen id = 7, flags = 0).
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&4u16.to_be_bytes());
                update.extend_from_slice(&2u16.to_be_bytes());
                update.extend_from_slice(&ENC_EXTENDED_DESKTOP_SIZE.to_be_bytes());
                update.extend_from_slice(&[1, 0, 0, 0]);
                update.extend_from_slice(&7u32.to_be_bytes());
                update.extend_from_slice(&[0; 8]);
                update.extend_from_slice(&0u32.to_be_bytes());
                // Rect 2: Cursor pseudo-encoding (-239) with non-byte-aligned width 9x2 (76 bytes).
                update.extend_from_slice(&1u16.to_be_bytes());
                update.extend_from_slice(&1u16.to_be_bytes());
                update.extend_from_slice(&9u16.to_be_bytes());
                update.extend_from_slice(&2u16.to_be_bytes());
                update.extend_from_slice(&ENC_CURSOR.to_be_bytes());
                update.extend_from_slice(&[0xaa; 76]);
                // Rect 3: Tight Fill at (0, 0, 2, 2).
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&2u16.to_be_bytes());
                update.extend_from_slice(&2u16.to_be_bytes());
                update.extend_from_slice(&ENC_TIGHT.to_be_bytes());
                update.extend_from_slice(&[0x80, 0x44, 0x55, 0x66]);
                // Rect 4: ZRLE solid at (0, 0, 2, 2) with CPIXEL [0x11, 0x22, 0x33].
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&2u16.to_be_bytes());
                update.extend_from_slice(&2u16.to_be_bytes());
                update.extend_from_slice(&ENC_ZRLE.to_be_bytes());
                update.extend_from_slice(&(zrle_tile.len() as u32).to_be_bytes());
                update.extend_from_slice(&zrle_tile);
                // Rect 5: CopyRect from (0, 0) to (2, 0, 2, 2).
                update.extend_from_slice(&2u16.to_be_bytes());
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&2u16.to_be_bytes());
                update.extend_from_slice(&2u16.to_be_bytes());
                update.extend_from_slice(&ENC_COPY_RECT.to_be_bytes());
                update.extend_from_slice(&0u16.to_be_bytes());
                update.extend_from_slice(&0u16.to_be_bytes());
                server_sock.send(update).await.unwrap();

                // Because ContinuousUpdates is active, client does NOT send a lockstep
                // FramebufferUpdateRequest; the next packets are directly client commands!
                let resize_pkt = server_sock.recv().await.unwrap();
                assert_eq!(resize_pkt[0], 251);
                let ptr_pkt = server_sock.recv().await.unwrap();
                assert_eq!(ptr_pkt, vec![5, 1, 0, 3, 0, 1]);
                let key_pkt = server_sock.recv().await.unwrap();
                assert_eq!(key_pkt, vec![4, 1, 0, 0, 0, 0, 0, b'a']);
            })
        });

        block_on(async move {
            let connected = Arc::new(Mutex::new(false));
            let flag = connected.clone();
            let session_task = std::thread::spawn(move || {
                block_on(run_session(
                    client_sock,
                    cmd_rx,
                    move || *flag.lock().unwrap() = true,
                    slot.clone(),
                ))
            });

            wake_rx.recv().await.unwrap();
            assert!(*connected.lock().unwrap());
            cmd_tx
                .send(ScreenCommand::Resize {
                    width: 1281,
                    height: 721,
                })
                .await
                .unwrap();
            cmd_tx
                .send(ScreenCommand::Pointer {
                    mask: 1,
                    x: 3,
                    y: 1,
                })
                .await
                .unwrap();
            cmd_tx
                .send(ScreenCommand::Key {
                    down: true,
                    keysym: u32::from(b'a'),
                })
                .await
                .unwrap();
            server.join().unwrap();
            cmd_tx.close();
            let _ = session_task.join().unwrap();
        });
    }
}
