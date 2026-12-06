//! `useAgentStreamPresentation`: a streaming answer catches up with the
//! provider's text on word/phrase boundaries at 60fps while newly revealed
//! phrases bloom smoothly (`alpha 0.08 -> 1.0` over 220ms) and only the
//! affected transcript row redraws.
use super::view::{TranscriptModel, TranscriptView};
use crate::features::desktop_agent::domain::agent_stream_presentation::{
    next_agent_stream_text, should_smooth_first_chunk,
};
use gpui::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// `STREAM_FRAME_MS`: live text commits align to 60Hz paint.
pub(super) const STREAM_FRAME_MS: u64 = 16;

impl TranscriptModel {
    /// Samples the monotonic reveal clock (ms). Uses real wall-clock deltas in
    /// production while honoring `min_step_ms` on frame ticks so deterministic
    /// GPUI tests converge without sleeping.
    pub(super) fn sample_reveal_clock_ms(&mut self, min_step_ms: u64) -> u64 {
        let now = std::time::Instant::now();
        let real_delta = self
            .reveal_last_instant
            .map_or(0, |prev| now.saturating_duration_since(prev).as_millis() as u64);
        self.reveal_last_instant = Some(now);
        self.reveal_clock_ms = self
            .reveal_clock_ms
            .saturating_add(real_delta.max(min_step_ms));
        self.reveal_clock_ms
    }

    /// `useAgentStreamPresentation(text, streaming)`: the provider text stays
    /// authoritative; a streaming answer catches up in smooth phrases per frame,
    /// and settled answers show immediately.
    pub(super) fn presented_text(&self, id: &str, text: &str, streaming: bool) -> String {
        match self.stream_text.get(id) {
            Some(displayed) if streaming && text.starts_with(displayed.as_str()) => {
                displayed.clone()
            }
            _ => text.to_string(),
        }
    }
}

impl TranscriptView {
    /// Tracks streaming answers and drives 16ms frames while any answer is
    /// catching up OR finishing its 220ms ink reveal bloom.
    pub(super) fn sync_stream_presentation(&mut self, cx: &mut Context<Self>) {
        let needs_frames = {
            let mut m = self.model.borrow_mut();
            let now_ms = m.sample_reveal_clock_ms(0);
            let streaming: HashMap<String, String> = m
                .parts
                .iter()
                .filter(|(_, part)| part.kind == "assistant" && part.streaming)
                .map(|(id, part)| (id.clone(), part.text.clone()))
                .collect();
            m.stream_text.retain(|id, displayed| {
                streaming
                    .get(id)
                    .is_some_and(|text| text.starts_with(displayed.as_str()))
            });
            let mut reveal_kicked = false;
            let smooth_new_first_chunk = m.seeded && !m.reduce_motion;
            for (id, text) in &streaming {
                let inserted = !m.stream_text.contains_key(id);
                let prev_len = m.stream_text.get(id).map_or(0, String::len);
                m.stream_text.entry(id.clone()).or_insert_with(|| {
                    if smooth_new_first_chunk && should_smooth_first_chunk(text) {
                        // Start a freshly arriving large first chunk from empty so it
                        // glides in smoothly instead of popping onto the screen at once.
                        String::new()
                    } else {
                        text.clone()
                    }
                });
                if !m.reduce_motion {
                    m.reveal_states.entry(id.clone()).or_default();
                    if !text.is_empty() && (inserted || text.len() > prev_len) {
                        reveal_kicked = true;
                    }
                }
            }
            // Drop finished reveal trackers for parts no longer streaming once
            // their last phrase finishes blooming (or immediately under reduce_motion).
            if m.reduce_motion {
                m.reveal_states.clear();
            } else {
                let parts = Arc::clone(&m.parts);
                for (id, part) in parts.iter() {
                    if !part.streaming && m.reveal_states.contains_key(id) && !part.text.is_empty()
                    {
                        // A streaming answer just completed; keep frames running briefly
                        // so any final appended words finish their 220ms fade cleanly.
                        reveal_kicked = true;
                    }
                }
                m.reveal_states.retain(|id, state| {
                    parts.contains_key(id)
                        && (streaming.contains_key(id) || state.has_active(now_ms) || reveal_kicked)
                });
            }
            let text_lagging = m
                .stream_text
                .iter()
                .any(|(id, displayed)| streaming.get(id) != Some(displayed));
            let reveal_animating = !m.reduce_motion
                && (reveal_kicked
                    || m.reveal_states
                        .values_mut()
                        .any(|state| state.has_active(now_ms)));
            text_lagging || reveal_animating
        };
        if !needs_frames || self.stream_frames.is_some() {
            return;
        }
        self.stream_frames = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(STREAM_FRAME_MS))
                    .await;
                let more = this.update(cx, |s, cx| s.advance_stream_frame(cx));
                if !matches!(more, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// One 60Hz frame: advances lagging text by one phrase beat and repaints
    /// any row with active ink reveal spans, touching ONLY affected rows.
    fn advance_stream_frame(&mut self, cx: &mut Context<Self>) -> bool {
        let (rows_to_splice, text_grew, keep_going) = {
            let mut m = self.model.borrow_mut();
            let now_ms = m.sample_reveal_clock_ms(STREAM_FRAME_MS);
            let mut touched_parts: HashSet<String> = HashSet::new();
            let mut lagging = false;
            let mut text_grew = false;
            let parts = Arc::clone(&m.parts);
            for (id, displayed) in m.stream_text.iter_mut() {
                let Some(part) = parts.get(id) else {
                    continue;
                };
                if *displayed == part.text {
                    continue;
                }
                *displayed = next_agent_stream_text(displayed, &part.text);
                lagging |= *displayed != part.text;
                text_grew = true;
                touched_parts.insert(id.clone());
            }

            let mut reveal_active = false;
            if m.reduce_motion {
                m.reveal_states.clear();
            } else {
                let mut finished_ids = Vec::new();
                for (id, state) in m.reveal_states.iter_mut() {
                    let still_streaming = parts.get(id).is_some_and(|p| p.streaming);
                    if state.has_active(now_ms) {
                        reveal_active = true;
                        touched_parts.insert(id.clone());
                    } else if !still_streaming {
                        // Final settled frame so the block snaps cleanly onto the
                        // cached static layout path with zero alpha modulation.
                        touched_parts.insert(id.clone());
                        finished_ids.push(id.clone());
                    }
                }
                for id in finished_ids {
                    m.reveal_states.remove(&id);
                }
            }

            let rows: Vec<String> = m
                .rows
                .iter()
                .filter(|row| row.part_ids.iter().any(|id| touched_parts.contains(id)))
                .map(|row| row.row.id.clone())
                .collect();
            (rows, text_grew, lagging || reveal_active)
        };
        let spliced = !rows_to_splice.is_empty();
        for row in rows_to_splice {
            self.splice_row(&row, cx);
        }
        if text_grew && spliced && self.following() {
            self.list.scroll_to_end();
        }
        if !keep_going {
            self.stream_frames = None;
        }
        keep_going
    }
}
