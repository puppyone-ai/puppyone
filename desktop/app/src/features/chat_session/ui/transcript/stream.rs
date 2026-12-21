//! A streaming answer shows one finished paragraph at a time
//! ([`ParagraphGate`], the way Codex's TUI streams): finished lines go out one
//! per 60Hz frame, a backlog drains at once, each newly shown paragraph blooms
//! (`alpha 0.08 -> 1.0` over 220ms), and only the affected transcript row
//! redraws.
use super::view::{TranscriptModel, TranscriptView};
use crate::features::chat_session::domain::stream_presentation::{ParagraphGate, ParagraphUnfold};
use gpui::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// `STREAM_FRAME_MS`: live text commits align to 60Hz paint.
pub(super) const STREAM_FRAME_MS: u64 = 16;

impl TranscriptModel {
    /// Samples the monotonic reveal clock (ms). Uses real wall-clock deltas in
    /// production while honoring `min_step_ms` on frame ticks so deterministic
    /// GPUI tests converge without sleeping.
    pub(super) fn sample_reveal_clock_ms(&mut self, min_step_ms: u64) -> u64 {
        let now = std::time::Instant::now();
        let real_delta = self.reveal_last_instant.map_or(0, |prev| {
            now.saturating_duration_since(prev).as_millis() as u64
        });
        self.reveal_last_instant = Some(now);
        self.reveal_clock_ms = self
            .reveal_clock_ms
            .saturating_add(real_delta.max(min_step_ms));
        self.reveal_clock_ms
    }

    /// The provider text stays authoritative; a streaming answer shows the
    /// paragraphs its gate let through, and settled answers show immediately.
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
    /// Tracks streaming answers and drives 16ms frames while any answer has
    /// paragraphs left to show OR is finishing its 220ms ink reveal bloom.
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
            // A stream that finished, or rewrote what it had sent, drops its gate.
            let stale: Vec<String> = m
                .stream_text
                .iter()
                .filter(|(id, displayed)| {
                    !streaming.get(*id).is_some_and(|text| {
                        text.starts_with(displayed.as_str())
                            && m.stream_gates.get(*id).is_some_and(|g| g.fits(text))
                    })
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in stale {
                m.stream_text.remove(&id);
                m.stream_gates.remove(&id);
            }
            let mut reveal_kicked = false;
            let seeded = m.seeded;
            for (id, text) in &streaming {
                let inserted = !m.stream_text.contains_key(id);
                let prev_len = m.stream_text.get(id).map_or(0, String::len);
                if inserted {
                    // A new answer in a conversation already on screen starts
                    // empty and shows paragraph by paragraph; an answer already
                    // under way when the conversation opened shows its
                    // finished paragraphs at once.
                    let gate = if seeded {
                        ParagraphGate::default()
                    } else {
                        ParagraphGate::primed(text, now_ms)
                    };
                    m.stream_text
                        .insert(id.clone(), text[..gate.shown()].to_string());
                    m.stream_gates.insert(id.clone(), gate);
                } else if let Some(gate) = m.stream_gates.get_mut(id) {
                    gate.observe(text, now_ms);
                }
                if !m.reduce_motion {
                    m.reveal_states.entry(id.clone()).or_default();
                    let primed = !seeded;
                    m.unfold_states
                        .entry(id.clone())
                        .or_insert_with(|| Rc::new(RefCell::new(ParagraphUnfold::new(primed))));
                    if !text.is_empty() && (inserted || text.len() > prev_len) {
                        reveal_kicked = true;
                    }
                }
            }
            // Drop finished reveal and unfold trackers for parts no longer
            // streaming once their last paragraph finishes unfolding/blooming
            // (or immediately under reduce_motion).
            let mut unfold_kicked = false;
            if m.reduce_motion {
                m.reveal_states.clear();
                m.unfold_states.clear();
            } else {
                let parts = Arc::clone(&m.parts);
                for (id, part) in parts.iter() {
                    if !part.streaming && m.reveal_states.contains_key(id) && !part.text.is_empty()
                    {
                        // A streaming answer just completed; keep frames running briefly
                        // so any final appended words finish their 220ms fade cleanly.
                        reveal_kicked = true;
                    }
                    if !part.streaming
                        && let Some(unfold) = m.unfold_states.get(id)
                        && !part.text.is_empty()
                    {
                        let state = unfold.borrow();
                        if state.is_animating() || part.text.len() > state.last_text_len() {
                            unfold_kicked = true;
                        }
                    }
                }
                m.reveal_states.retain(|id, state| {
                    parts.contains_key(id)
                        && (streaming.contains_key(id) || state.has_active(now_ms) || reveal_kicked)
                });
                m.unfold_states.retain(|id, unfold| {
                    let Some(part) = parts.get(id) else {
                        return false;
                    };
                    if streaming.contains_key(id) {
                        return true;
                    }
                    let state = unfold.borrow();
                    state.is_animating()
                        || (!part.text.is_empty() && part.text.len() > state.last_text_len())
                });
            }
            let text_lagging = m
                .stream_gates
                .iter()
                .any(|(id, gate)| streaming.get(id).is_some_and(|text| gate.is_pending(text)));
            let reveal_animating = !m.reduce_motion
                && (reveal_kicked
                    || m.reveal_states
                        .values_mut()
                        .any(|state| state.has_active(now_ms)));
            let unfold_animating = !m.reduce_motion
                && (unfold_kicked
                    || m.unfold_states
                        .values()
                        .any(|state| state.borrow().is_animating()));
            text_lagging || reveal_animating || unfold_animating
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

    /// One 60Hz frame: lets each streaming answer's gate show its next finished
    /// paragraph and repaints any row with active ink reveal spans, touching
    /// ONLY affected rows.
    fn advance_stream_frame(&mut self, cx: &mut Context<Self>) -> bool {
        let (rows_to_splice, should_follow, keep_going, handoff) = {
            let mut m = self.model.borrow_mut();
            let now_ms = m.sample_reveal_clock_ms(STREAM_FRAME_MS);
            let mut touched_parts: HashSet<String> = HashSet::new();
            let mut lagging = false;
            let mut text_grew = false;
            let mut first_paragraph = false;
            let mut height_grew = false;
            let parts = Arc::clone(&m.parts);
            let model = &mut *m;
            for (id, gate) in model.stream_gates.iter_mut() {
                let Some(part) = parts.get(id) else {
                    continue;
                };
                let shown = gate.advance(&part.text, now_ms);
                lagging |= gate.is_pending(&part.text);
                if model.stream_text.get(id).map(String::len) != Some(shown) {
                    first_paragraph |=
                        shown > 0 && model.stream_text.get(id).is_none_or(String::is_empty);
                    model
                        .stream_text
                        .insert(id.clone(), part.text[..shown].to_string());
                    text_grew = true;
                    touched_parts.insert(id.clone());
                }
            }

            let mut reveal_active = false;
            let mut unfold_active = false;
            if m.reduce_motion {
                m.reveal_states.clear();
                m.unfold_states.clear();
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

                let mut finished_unfolds = Vec::new();
                for (id, unfold) in m.unfold_states.iter() {
                    let part = parts.get(id);
                    let still_streaming = part.is_some_and(|p| p.streaming);
                    let mut state = unfold.borrow_mut();
                    let advanced = state.advance(STREAM_FRAME_MS, still_streaming);
                    let pending_growth = part.is_some_and(|p| {
                        let shown_len = if still_streaming {
                            m.stream_text.get(id).map_or(p.text.len(), String::len)
                        } else {
                            p.text.len()
                        };
                        shown_len > state.last_text_len()
                    });
                    if advanced {
                        height_grew = true;
                        touched_parts.insert(id.clone());
                    }
                    if state.is_animating() || pending_growth {
                        unfold_active = true;
                    } else if !still_streaming {
                        touched_parts.insert(id.clone());
                        finished_unfolds.push(id.clone());
                    }
                }
                for id in finished_unfolds {
                    m.unfold_states.remove(&id);
                }
            }

            let rows: Vec<String> = m
                .rows
                .iter()
                .filter(|row| row.part_ids.iter().any(|id| touched_parts.contains(id)))
                .map(|row| row.row.id.clone())
                .collect();
            (
                rows,
                text_grew || height_grew,
                lagging || reveal_active || unfold_active,
                first_paragraph && m.reply_owns_progress(),
            )
        };
        // Reconcile the structural change once. Later frames only remeasure
        // the affected message, as before.
        let reconciled = handoff && self.refresh();
        if reconciled {
            self.sync_live_timeline_ticker(cx);
            self.notify_list(cx);
        }
        let spliced = !rows_to_splice.is_empty();
        // Replacing the header already invalidates the reply and follows the
        // tail. Other concurrent reveals may still need their own measurement.
        if !reconciled || rows_to_splice.len() > 1 {
            for row in rows_to_splice {
                self.splice_row(&row, cx);
            }
        }
        if !reconciled && should_follow && spliced && self.following() {
            self.list.scroll_to_end();
        }
        if !keep_going {
            self.stream_frames = None;
        }
        keep_going
    }
}
