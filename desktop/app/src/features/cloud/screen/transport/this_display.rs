//! This Mac's own display through the same viewer as every other machine.
//! A minimal in-process RFB 3.8 source answers each update request with the
//! next changed frame. It never accepts input and never touches the disk.
use crate::{
    cloud::auth::{Cancellation, ScreenReceiver, ScreenSender, ScreenSocket},
    workspace::{
        cloud::sandbox::ConnectedScreen,
        hosts::remote::runtime,
        screen::{
            DisplayInfo, ScreenCapabilities, ScreenFailure, ScreenPort, ScreenSession, ScreenTarget,
        },
    },
};
use puppyone_stream::{
    capture::{FrameSource, frame_fingerprint},
    desktop,
};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

/// Where a session connects: a machine reached by its own transport, or the
/// display of the computer this window runs on.
#[derive(Clone)]
pub(in crate::features::cloud::screen) enum Connector {
    Machine(ScreenTarget),
    ThisDisplay(Option<String>),
}

impl Connector {
    pub fn connect(
        &self,
        prefer_webrtc: bool,
        cancel: &Cancellation,
    ) -> Result<ScreenSession, ScreenFailure> {
        match self {
            Self::Machine(target) => target.connect(prefer_webrtc, cancel),
            Self::ThisDisplay(display) => open(display.as_deref(), cancel),
        }
    }
}

/// Large enough to read a full-width drawer or the lightbox, small enough to
/// keep a raw frame cheap to copy.
const MAX_WIDTH: u32 = 1600;
const MAX_HEIGHT: u32 = 1000;
/// A preview, not a recording: at most a few frames a second, only on change.
const FRAME_INTERVAL: Duration = Duration::from_millis(180);

fn open(display: Option<&str>, cancel: &Cancellation) -> Result<ScreenSession, ScreenFailure> {
    cancel.check().map_err(|_| ScreenFailure::Failed)?;
    let synthetic = cfg!(test);
    // Asked only after the person turns this screen on.
    if !synthetic && !desktop::permission(false, true) {
        return Err(ScreenFailure::Disabled);
    }
    let displays = if synthetic {
        vec!["test".to_owned()]
    } else {
        desktop::displays()
    };
    let chosen = display
        .and_then(|id| displays.iter().find(|d| d.as_str() == id))
        .or_else(|| displays.first())
        .ok_or(ScreenFailure::NoDesktop)?
        .clone();
    let (viewer, server) = ScreenSocket::pair();
    let (opened, ready) = mpsc::channel();
    let stop = cancel.clone();
    // The platform capture stays on the thread that opened it.
    std::thread::Builder::new()
        .name("this-display".into())
        .spawn(move || {
            let started = FrameSource::open(&chosen, synthetic).and_then(|mut source| {
                let first = source.grab(&mut Vec::new())?;
                Ok((source, fit(first.width, first.height)))
            });
            match started {
                Ok((source, size)) => {
                    if opened.send(Ok(())).is_ok() {
                        serve(server, source, size, stop);
                    }
                }
                Err(_) => {
                    let _ = opened.send(Err(ScreenFailure::Disabled));
                }
            }
        })
        .map_err(|_| ScreenFailure::Failed)?;
    ready
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| ScreenFailure::Failed)??;
    Ok(ScreenSession {
        transport: ConnectedScreen::Vnc(viewer),
        capabilities: Some(ScreenCapabilities {
            displays: displays.into_iter().map(|id| DisplayInfo { id }).collect(),
            control: false,
        }),
    })
}

/// The largest even size within the preview bounds, aspect preserved.
fn fit(width: u32, height: u32) -> (u16, u16) {
    let (width, height) = (width.max(2), height.max(2));
    let scale = (MAX_WIDTH as f32 / width as f32)
        .min(MAX_HEIGHT as f32 / height as f32)
        .min(1.);
    let even = |v: f32| ((v.round() as u32).max(2) & !1).min(u32::from(u16::MAX)) as u16;
    (even(width as f32 * scale), even(height as f32 * scale))
}

struct Inbox {
    rx: ScreenReceiver,
    buf: Vec<u8>,
}

impl Inbox {
    /// At least `n` buffered bytes, or `None` once the viewer is gone.
    fn fill(&mut self, n: usize) -> Option<()> {
        while self.buf.len() < n {
            let chunk = runtime().block_on(self.rx.recv())?;
            self.buf.extend_from_slice(&chunk);
        }
        Some(())
    }
    fn take(&mut self, n: usize) -> Option<Vec<u8>> {
        self.fill(n)?;
        Some(self.buf.drain(..n).collect())
    }
}

fn send(tx: &ScreenSender, bytes: Vec<u8>) -> Option<()> {
    runtime().block_on(tx.send(bytes)).ok()
}

fn serve(socket: ScreenSocket, mut source: FrameSource, size: (u16, u16), cancel: Cancellation) {
    let (tx, rx) = socket.into_split();
    let mut inbox = Inbox {
        rx,
        buf: Vec::new(),
    };
    if handshake(&tx, &mut inbox, size).is_none() {
        tx.close();
        return;
    }
    let (requests, pending) = mpsc::channel::<bool>();
    std::thread::Builder::new()
        .name("this-display-input".into())
        .spawn(move || read_requests(inbox, requests))
        .ok();
    let mut buffer = Vec::new();
    let mut last = None;
    let mut sent_at = Instant::now() - FRAME_INTERVAL;
    while let Ok(incremental) = pending.recv() {
        loop {
            if cancel.is_cancelled() {
                tx.close();
                return;
            }
            std::thread::sleep(FRAME_INTERVAL.saturating_sub(sent_at.elapsed()));
            // Without change events, compare fingerprints below instead.
            if incremental
                && source.has_damage_ext()
                && !source.wait_damage(Duration::from_millis(500))
            {
                match pending.try_recv() {
                    Err(mpsc::TryRecvError::Disconnected) => return,
                    _ => continue,
                }
            }
            let Ok(frame) = source.grab(&mut buffer) else {
                tx.close();
                return;
            };
            let hash = frame_fingerprint(&frame.bgra);
            if incremental && last == Some(hash) {
                sent_at = Instant::now();
                // Nothing moved. A new request means the viewer went away or
                // restarted; otherwise keep the request open until it does.
                match pending.try_recv() {
                    Err(mpsc::TryRecvError::Disconnected) => return,
                    _ => continue,
                }
            }
            last = Some(hash);
            let Some(update) = update(frame.width, frame.height, frame.bgra, size) else {
                tx.close();
                return;
            };
            if send(&tx, update).is_none() {
                return;
            }
            sent_at = Instant::now();
            break;
        }
    }
}

fn handshake(tx: &ScreenSender, inbox: &mut Inbox, (w, h): (u16, u16)) -> Option<()> {
    send(tx, b"RFB 003.008\n".to_vec())?;
    inbox.take(12)?;
    send(tx, vec![1, 1])?;
    inbox.take(1)?;
    send(tx, 0u32.to_be_bytes().to_vec())?;
    inbox.take(1)?;
    let name = b"This Mac";
    let mut init = Vec::with_capacity(24 + name.len());
    init.extend_from_slice(&w.to_be_bytes());
    init.extend_from_slice(&h.to_be_bytes());
    // 32bpp, depth 24, little-endian, true colour, R<<16 | G<<8 | B: BGRA on the wire.
    init.extend_from_slice(&[32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 16, 8, 0, 0, 0, 0]);
    init.extend_from_slice(&(name.len() as u32).to_be_bytes());
    init.extend_from_slice(name);
    send(tx, init)
}

/// Consumes every client message. Update requests are forwarded; pointer and
/// key events are discarded: this display offers no control.
fn read_requests(mut inbox: Inbox, requests: mpsc::Sender<bool>) {
    let u16_at = |b: &[u8], i: usize| usize::from(u16::from_be_bytes([b[i], b[i + 1]]));
    loop {
        let Some(()) = inbox.fill(1) else { return };
        let length = match inbox.buf[0] {
            0 => 20,
            3 | 150 => 10,
            2 => {
                let Some(()) = inbox.fill(4) else { return };
                4 + 4 * u16_at(&inbox.buf, 2)
            }
            4 => 8,
            5 => 6,
            6 => {
                let Some(()) = inbox.fill(8) else { return };
                let len =
                    u32::from_be_bytes([inbox.buf[4], inbox.buf[5], inbox.buf[6], inbox.buf[7]]);
                if len > 1 << 20 {
                    return;
                }
                8 + len as usize
            }
            248 => {
                let Some(()) = inbox.fill(9) else { return };
                9 + usize::from(inbox.buf[8])
            }
            251 => {
                let Some(()) = inbox.fill(8) else { return };
                8 + 16 * usize::from(inbox.buf[6])
            }
            _ => return,
        };
        let Some(message) = inbox.take(length) else {
            return;
        };
        if message[0] == 3 && requests.send(message[1] != 0).is_err() {
            return;
        }
    }
}

/// One Raw rectangle covering the whole preview.
fn update(width: u32, height: u32, bgra: Vec<u8>, (w, h): (u16, u16)) -> Option<Vec<u8>> {
    let picture = image::RgbaImage::from_raw(width, height, bgra)?;
    let pixels = if (width, height) == (u32::from(w), u32::from(h)) {
        picture.into_raw()
    } else {
        image::imageops::thumbnail(&picture, u32::from(w), u32::from(h)).into_raw()
    };
    let mut message = Vec::with_capacity(16 + pixels.len());
    message.extend_from_slice(&[0, 0]);
    message.extend_from_slice(&1u16.to_be_bytes());
    message.extend_from_slice(&[0, 0, 0, 0]);
    message.extend_from_slice(&w.to_be_bytes());
    message.extend_from_slice(&h.to_be_bytes());
    message.extend_from_slice(&0i32.to_be_bytes());
    message.extend_from_slice(&pixels);
    Some(message)
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/cloud/unit/po_app/cloud/screen/transport/this_display.rs"]
mod unit_tests;
