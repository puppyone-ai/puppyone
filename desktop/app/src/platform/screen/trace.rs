//! Opt-in local measurements. Keep the draw callback independent of I/O and
//! record only sizes, counters, durations and rates, never display IDs, keys or pixels.
use super::StreamStats;
use std::{
    cell::Cell,
    rc::Rc,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
struct State {
    last_frame: u64,
    first_paint_ms: Option<u64>,
    last_paint: Option<Instant>,
    max_paint_gap: Option<Duration>,
    since: Instant,
    count: u32,
}

pub(crate) struct Trace {
    stream: u32,
    started: Instant,
    sequence: u64,
    state: Rc<Cell<State>>,
}

impl Trace {
    pub(crate) fn start() -> Option<Self> {
        (std::env::var("PUPPYONE_SCREEN_DIAGNOSTICS").as_deref() == Ok("1"))
            .then(|| Self::at(Instant::now()))
    }
    fn at(started: Instant) -> Self {
        // Only an ordinal in this process. No remote identifier is logged.
        static NEXT: AtomicU32 = AtomicU32::new(1);
        Self {
            stream: NEXT.fetch_add(1, Ordering::Relaxed),
            started,
            sequence: 0,
            state: Rc::new(Cell::new(State {
                last_frame: 0,
                first_paint_ms: None,
                last_paint: None,
                max_paint_gap: None,
                since: started,
                count: 0,
            })),
        }
    }

    pub(crate) fn received(&mut self) {
        self.sequence = self.sequence.saturating_add(1);
    }

    pub(crate) fn sample(&self, stats: StreamStats, decoded: (u32, u32)) -> PaintSample {
        PaintSample {
            stream: self.stream,
            state: self.state.clone(),
            started: self.started,
            sequence: self.sequence,
            stats,
            decoded,
        }
    }
}

pub(crate) struct PaintSample {
    stream: u32,
    started: Instant,
    sequence: u64,
    stats: StreamStats,
    decoded: (u32, u32),
    state: Rc<Cell<State>>,
}

impl PaintSample {
    pub(crate) fn measure(
        self,
        now: Instant,
        w: f32,
        h: f32,
        scale: f32,
    ) -> Option<serde_json::Value> {
        let mut state = self.state.get();
        if self.sequence <= state.last_frame
            || ![w, h, scale].into_iter().all(|v| v.is_finite() && v > 0.)
        {
            return None;
        }
        state.last_frame = self.sequence;
        if let Some(last) = state.last_paint.replace(now) {
            let interval = now.saturating_duration_since(last);
            state.max_paint_gap = Some(state.max_paint_gap.unwrap_or_default().max(interval));
        }
        let first = state.first_paint_ms.is_none();
        if first {
            state.since = now;
            state.first_paint_ms =
                Some(now.saturating_duration_since(self.started).as_millis() as u64);
        } else {
            state.count += 1;
        }
        let elapsed = now.saturating_duration_since(state.since);
        if !first && elapsed < Duration::from_secs(1) {
            self.state.set(state);
            return None;
        }
        let fps = (!first).then(|| (f64::from(state.count) / elapsed.as_secs_f64()).round() as u32);
        let max_paint_gap_ms = state.max_paint_gap.take().map(|gap| gap.as_millis() as u64);
        state.count = 0;
        state.since = now;
        self.state.set(state);
        let s = self.stats;
        let sender = s.bitrate_kbps > 0;
        let receiving = s.first_decode_ms.is_some();
        let reported = |us: u32| (us > 0).then_some(us);
        Some(serde_json::json!({
            "stream": self.stream,
            "first_paint_ms":state.first_paint_ms,"first_decode_ms":s.first_decode_ms,
            "max_paint_gap_ms": max_paint_gap_ms,
            "video_payload_bytes":s.video_payload_bytes,
            "budget_kbps":s.budget_kbps, "coalesced":s.coalesced_frames,
            "encoded_px":s.encoded_size, "decoded_px":self.decoded,
            "paint_px":[(w*scale).round() as u32,(h*scale).round() as u32],
            "fps_limit":s.fps_limit,"encoder_fps":sender.then_some(s.encoder_fps),"skipped":s.skipped_frames,
            "decoded_fps":receiving.then_some(s.decoded_fps),"paint_fps":fps,
            "target_kbps":sender.then_some(s.bitrate_kbps),"received_kbps":receiving.then_some(s.received_kbps),
            "loss_permille":(sender || receiving).then_some(s.loss_permille),"input_rtt_us":s.input_rtt_us,
            "capture_us":reported(s.capture_us),"encode_us":reported(s.encode_us),
            "write_us":reported(s.write_us),"decode_us":reported(s.decode_us)
        }))
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/screen/unit/po_app/platform/screen/trace.rs"]
mod unit_tests;
