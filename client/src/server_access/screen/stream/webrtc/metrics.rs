//! The data channel and the RTP track are independent. Publish one snapshot
//! per receive window without reading (or racing) a UI's previous snapshot.
use super::super::StreamStats;
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Deserialize)]
struct Sender {
    w: Option<u32>,
    h: Option<u32>,
    fps_limit: Option<u32>,
    skipped: Option<u32>,
    coalesced: Option<u32>,
    budget_kbps: Option<u32>,
    #[serde(default)]
    probe: bool,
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
#[serde(tag = "t")]
enum Report {
    #[serde(rename = "s")]
    Stats(Sender),
    #[serde(rename = "pong")]
    Pong { n: u32 },
}

const MAX_AGE: Duration = Duration::from_secs(3);

#[derive(Default)]
struct ReportState {
    sender: Option<(Instant, Sender)>,
    next: u32,
    pending: Option<(u32, Instant)>,
    round_trip: Option<(Instant, u32)>,
    first_decode_ms: Option<u32>,
    last_pause: Option<Instant>,
}

#[derive(Clone)]
pub(super) struct SenderReports {
    started: Instant,
    state: Arc<Mutex<ReportState>>,
}

impl SenderReports {
    pub(super) fn new(started: Instant) -> Self {
        Self {
            started,
            state: Default::default(),
        }
    }

    pub(super) fn first_decode(&self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.started);
        self.state
            .lock()
            .unwrap()
            .first_decode_ms
            .get_or_insert(elapsed.as_millis().min(u128::from(u32::MAX)) as u32);
    }

    /// Only the preview watchdog can consume this grace period. It is
    /// independent of connection readiness and of the Server's access lease.
    pub(super) fn preview_grace(&self, now: Instant) -> Option<Duration> {
        let last = self.state.lock().unwrap().last_pause?;
        let grace = Duration::from_secs(15).saturating_sub(now.saturating_duration_since(last));
        (!grace.is_zero()).then_some(grace)
    }

    /// At most one small outstanding probe. No clock synchronization, input
    /// events or external server are necessary. Older senders do not opt in.
    pub(super) fn receive(&self, payload: &[u8], now: Instant) -> Option<String> {
        if payload.len() > 1024 {
            return None;
        }
        let report = serde_json::from_slice::<Report>(payload).ok()?;
        let mut state = self.state.lock().unwrap();
        match report {
            Report::Stats(sender) => {
                if sender.loss > 1000 || sender.fps > 240 {
                    return None;
                }
                if sender.budget_kbps == Some(0) {
                    if sender.br != 0 || sender.fps_limit != Some(0) {
                        return None;
                    }
                    state.last_pause = Some(now);
                }
                state.sender = Some((now, sender));
                if sender.probe
                    && state
                        .pending
                        .is_none_or(|(_, at)| now.saturating_duration_since(at) >= MAX_AGE)
                    && state.round_trip.is_none_or(|(at, _)| {
                        now.saturating_duration_since(at) >= Duration::from_secs(1)
                    })
                {
                    state.next = state.next.wrapping_add(1);
                    state.pending = Some((state.next, now));
                    return Some(serde_json::json!({"t":"ping","n":state.next}).to_string());
                }
            }
            Report::Pong { n } => {
                if let Some((id, at)) = state.pending
                    && n == id
                {
                    state.pending = None;
                    let elapsed = now.checked_duration_since(at)?;
                    if elapsed < MAX_AGE {
                        state.round_trip = Some((now, elapsed.as_micros() as u32));
                    }
                }
            }
        }
        None
    }
}

#[derive(Default)]
pub(super) struct ReceiveWindow {
    /// Retained across one-second snapshots, reset for every new track.
    completed_bytes: u64,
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
        self.completed_bytes = window.completed_bytes.saturating_add(window.bytes);
        let secs = elapsed.as_secs_f64().max(0.001);
        let total = window.packets + window.missing;
        let mut snapshot = StreamStats {
            video_payload_bytes: Some(self.completed_bytes),
            received_kbps: (window.bytes as f64 * 8.0 / (1000.0 * secs)).round() as u32,
            decoded_fps: (window.frames as f64 / secs).round() as u32,
            loss_permille: (window.missing * 1000).checked_div(total).unwrap_or(0) as u32,
            decode_us: window.decode_us.checked_div(window.frames).unwrap_or(0) as u32,
            ..Default::default()
        };
        let state = reports.state.lock().unwrap();
        snapshot.first_decode_ms = state.first_decode_ms;
        snapshot.input_rtt_us = state
            .round_trip
            .filter(|(at, _)| now.saturating_duration_since(*at) <= MAX_AGE)
            .map(|(_, us)| us);
        if let Some((at, sender)) = state.sender
            && now.saturating_duration_since(at) <= MAX_AGE
        {
            snapshot.bitrate_kbps = sender.br;
            snapshot.loss_permille = snapshot.loss_permille.max(sender.loss);
            snapshot.encoder_fps = sender.fps;
            snapshot.encoded_size = sender
                .w
                .zip(sender.h)
                .filter(|(w, h)| (1..=65_535).contains(w) && (1..=65_535).contains(h));
            snapshot.fps_limit = sender.fps_limit.filter(|fps| (1..=60).contains(fps));
            snapshot.skipped_frames = sender.skipped;
            snapshot.coalesced_frames = sender.coalesced;
            snapshot.budget_kbps = sender.budget_kbps;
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
