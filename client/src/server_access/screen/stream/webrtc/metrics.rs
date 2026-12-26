//! The data channel and the RTP track are independent. Publish one snapshot
//! per receive window without reading (or racing) a UI's previous snapshot.
use super::super::StreamStats;
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Deserialize)]
struct Sender {
    #[serde(rename = "t")]
    _kind: ReportKind,
    br: u32,
    fps: u32,
    loss: u32,
    #[serde(default)]
    capture_us: u32,
    #[serde(default)]
    encode_us: u32,
    #[serde(default)]
    write_us: u32,
}

#[derive(Clone, Copy, Deserialize)]
enum ReportKind {
    #[serde(rename = "s")]
    Stats,
}

#[derive(Clone, Default)]
pub(super) struct SenderReports(Arc<Mutex<Option<(Instant, Sender)>>>);

impl SenderReports {
    pub(super) fn receive(&self, payload: &[u8], now: Instant) {
        if payload.len() <= 1024
            && let Ok(sender) = serde_json::from_slice::<Sender>(payload)
            && sender.loss <= 1000
        {
            *self.0.lock().unwrap() = Some((now, sender));
        }
    }
}

#[derive(Default)]
pub(super) struct ReceiveWindow {
    bytes: u64,
    packets: u64,
    missing: u64,
    frames: u64,
    decode_us: u64,
}

impl ReceiveWindow {
    pub(super) fn packet(&mut self, bytes: usize, missing: u16) {
        self.bytes += bytes as u64;
        self.packets += 1;
        self.missing += u64::from(missing);
    }

    pub(super) fn decoded(&mut self, elapsed: Duration) {
        self.frames += 1;
        self.decode_us += elapsed.as_micros() as u64;
    }

    pub(super) fn finish(
        &mut self,
        reports: &SenderReports,
        now: Instant,
        elapsed: Duration,
    ) -> StreamStats {
        let window = std::mem::take(self);
        let secs = elapsed.as_secs_f64().max(0.001);
        let total = window.packets + window.missing;
        let mut snapshot = StreamStats {
            received_kbps: (window.bytes as f64 * 8.0 / (1000.0 * secs)).round() as u32,
            decoded_fps: (window.frames as f64 / secs).round() as u32,
            loss_permille: (window.missing * 1000).checked_div(total).unwrap_or(0) as u32,
            decode_us: window.decode_us.checked_div(window.frames).unwrap_or(0) as u32,
            ..Default::default()
        };
        if let Some((at, sender)) = *reports.0.lock().unwrap()
            && now.saturating_duration_since(at) <= Duration::from_secs(3)
        {
            snapshot.bitrate_kbps = sender.br;
            snapshot.loss_permille = snapshot.loss_permille.max(sender.loss);
            snapshot.encoder_fps = sender.fps;
            snapshot.capture_us = sender.capture_us;
            snapshot.encode_us = sender.encode_us;
            snapshot.write_us = sender.write_us;
        }
        snapshot
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/screen/unit/po_client/server_access/screen/stream/webrtc/metrics.rs"]
mod unit_tests;
