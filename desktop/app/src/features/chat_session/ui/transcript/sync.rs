//! Incremental timeline reconciliation, jump-free `ListState` updates,
//! allocation-free row signature hashing, and offscreen row text lookup.
use super::super::markdown;
use super::super::tool_group_presentation::{AgentTranscriptRow, group_agent_tool_rows};
use super::live_tail::live_tail_for;
use super::transcript_layout::{AGENT_TIMELINE_SPACING, build_agent_timeline_layout};
use super::transcript_rows::{STANDARD_CONTROL_SIZE, build_agent_timeline};
use super::turn_header::{TURN_LIVE_KIND, hoist_turn_headers};
use super::view::{TranscriptModel, TranscriptView};
use crate::agent::contract::dto::Part;
use crate::features::chat_session::domain::history_presentation::agent_history_notice;
use gpui::SharedString;
use std::collections::HashMap;
use std::sync::Arc;

impl TranscriptView {
    /// Rebuilds the timeline and re-measures only rows whose content changed.
    /// Returns whether any row or live-tail state changed.
    pub(super) fn refresh(&mut self) -> bool {
        let mut m = self.model.borrow_mut();
        let timeline = build_agent_timeline(
            &m.input.projection,
            STANDARD_CONTROL_SIZE,
            m.input.pending.as_ref(),
        );
        let grouped = group_agent_tool_rows(&timeline.rows, &timeline.parts, STANDARD_CONTROL_SIZE);
        use crate::features::chat_session::domain::turn_feedback::{TurnFeedback, turn_feedback};
        let p = &m.input.projection;
        let feedback = turn_feedback(p);
        let mut tools = false;
        let inspect = p.running_turn().is_some_and(|turn| {
            let mut inspecting = m
                .open_turn_timelines
                .contains(&format!("row:turn-live:{turn}"));
            for r in grouped
                .iter()
                .filter(|r| r.tool_group && r.row.turn_id.as_deref() == Some(turn))
            {
                tools = true;
                inspecting |= m.open_folds.contains(&format!("{}:work", r.row.id))
                    || m.group_selected.contains_key(&r.row.id)
                    || (r.part_ids.len() == 1
                        && m.expanded
                            .contains(&format!("{}:{}", r.row.id, r.part_ids[0])));
            }
            inspecting
        });
        let owns = tools && !inspect && matches!(feedback, TurnFeedback::Working);
        let show_live = !owns
            && !matches!(feedback, TurnFeedback::Waiting | TurnFeedback::Attention)
            && !m.reply_owns_progress();
        m.tool_owns_progress = owns;
        let rows = hoist_turn_headers(
            grouped,
            &m.input.projection,
            STANDARD_CONTROL_SIZE,
            show_live,
        );
        for row in rows.iter().filter(|r| r.tool_group && r.part_ids.len() > 1) {
            if !m.expanded.is_empty()
                && m.expanded
                    .contains(&format!("{}:{}", row.row.id, row.part_ids[0]))
                && m.rows
                    .iter()
                    .any(|old| old.row.id == row.row.id && old.part_ids.len() == 1)
            {
                m.open_folds.insert(format!("{}:work", row.row.id));
            }
        }
        let layout_rows: Vec<_> = rows.iter().map(|row| row.row.clone()).collect();
        let layout =
            build_agent_timeline_layout(&layout_rows, &HashMap::new(), AGENT_TIMELINE_SPACING);
        m.gaps = layout.gaps.iter().map(|gap| *gap as f32).collect();
        let previous_parts = Arc::clone(&m.parts);
        let has_turn_live = rows.iter().any(|row| row.row.kind == TURN_LIVE_KIND);
        let tail = live_tail_for(&m.input, has_turn_live || m.tool_owns_progress);
        let history_notice = agent_history_notice(&m.input.projection);
        m.parts = Arc::new(timeline.parts);
        m.rows = Arc::new(rows);
        // Capture wall-clock send time once per optimistic pending submission so
        // its hover timestamp appears immediately without churning row hashes.
        let m = &mut *m;
        let part_keys: Vec<String> = m.parts.keys().cloned().collect();
        m.pending_times.retain(|id, _| m.parts.contains_key(id));
        let now_ms = crate::clock::now_ms() as f64;
        for id in part_keys {
            if id.starts_with("pending:") {
                m.pending_times.entry(id).or_insert(now_ms);
            }
        }
        if m.rows.is_empty() {
            // Reset seeding while a conversation is empty/loading so the first
            // hydrated snapshot of a saved chat never flashes tools & answers
            // in from opacity 0.
            m.seeded = false;
            m.seen_parts.clear();
            m.entering.clear();
        } else if !m.seeded {
            m.seeded = true;
            let shown: Vec<String> = m
                .rows
                .iter()
                .flat_map(|row| row.part_ids.iter().cloned())
                .collect();
            m.seen_parts.extend(shown);
        }
        let mut next: Vec<(String, blake3::Hash)> = m
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| (row.row.id.clone(), m.row_signature(index, row)))
            .collect();
        if tail.connection.is_some() || tail.working.is_some() {
            let mut hasher = blake3::Hasher::new();
            hasher.update(format!("{:?}", tail.connection).as_bytes());
            if let Some((label, summary)) = &tail.working {
                hasher.update(label.as_bytes());
                hasher.update(
                    summary
                        .as_ref()
                        .map(|s| s.1.as_str())
                        .unwrap_or_default()
                        .as_bytes(),
                );
            }
            hasher.update(&[u8::from(m.run_summary_open)]);
            next.push(("live-tail".into(), hasher.finalize()));
        }
        if let Some(first) = next.first_mut()
            && let Some(notice) = history_notice
        {
            let mut hasher = blake3::Hasher::new();
            hasher.update(first.1.as_bytes());
            hasher.update(&[1, u8::from(m.history_notice_open)]);
            hasher.update(notice.kind.as_bytes());
            hasher.update(notice.message_key.as_bytes());
            for reason in notice.reason_keys {
                hasher.update(reason.as_bytes());
            }
            first.1 = hasher.finalize();
        }
        let previous = std::mem::take(&mut m.row_signatures);
        let changed = next != previous;
        let mut reset_conversation = false;
        if changed {
            // Preserve cached row heights and scroll position whenever rows
            // share a leading ID prefix (including when trailing `live-tail`
            // appears or disappears mid-turn).
            let common_prefix = previous
                .iter()
                .zip(next.iter())
                .take_while(|(a, b)| a.0 == b.0)
                .count();
            if common_prefix == 0 && !previous.is_empty() {
                reset_conversation = true;
                self.list.reset(next.len());
                self.selection.invalidate_cached_rows();
                m.language_latch.clear();
                m.stream_text.clear();
                m.stream_gates.clear();
                m.reveal_states.clear();
                m.unfold_states.clear();
                m.unread_parts.clear();
                self.scroll.clear_unread();
                m.unread_epoch = self.scroll.unread_epoch();
                m.copied_part = None;
                self.copied_reset = None;
                m.pending_times.clear();
                m.progress = Default::default();
                m.expanded.clear();
                m.group_selected.clear();
                m.open_folds.clear();
                m.full_answers.clear();
                m.expanded_detail_outputs.clear();
                m.open_turn_timelines.clear();
                m.turn_timeline_table.clear();
                m.disclosures.clear();
                m.entering.clear();
                m.seen_parts.clear();
                let seen: Vec<String> = m
                    .rows
                    .iter()
                    .flat_map(|row| row.part_ids.iter().cloned())
                    .collect();
                m.seen_parts.extend(seen);
            } else {
                for index in 0..common_prefix {
                    if previous[index].1 != next[index].1 {
                        self.list.remeasure_items(m.turn_start(index)..index + 1);
                    }
                }
                if common_prefix < previous.len() || common_prefix < next.len() {
                    self.list
                        .splice(common_prefix..previous.len(), next.len() - common_prefix);
                    if m.skin.turn_layout().is_some() && common_prefix > 0 {
                        self.list
                            .remeasure_items(m.turn_start(common_prefix - 1)..common_prefix);
                    }
                    self.selection.invalidate_cached_rows_from(common_prefix);
                }
            }
            self.sync_selection_row_source(m);
        }
        let has_rows = !m.rows.is_empty();
        self.scroll.set_has_rows(has_rows);
        // Sync unread state cleanly with wheel-triggered clears without touching
        // `TranscriptView` inside the scroll handler.
        let bridge_epoch = self.scroll.unread_epoch();
        if bridge_epoch != m.unread_epoch {
            m.unread_parts.clear();
            m.unread_epoch = bridge_epoch;
        }
        if !self.following() && changed && !reset_conversation && !previous.is_empty() {
            for row in m.rows.iter() {
                if row.row.kind == TURN_LIVE_KIND {
                    continue;
                }
                for part_id in &row.part_ids {
                    let Some(curr) = m.parts.get(part_id) else {
                        continue;
                    };
                    let materialized = match previous_parts.get(part_id) {
                        None => true,
                        Some(prev) => {
                            curr.text.len() > prev.text.len()
                                || curr.output.len() > prev.output.len()
                                || curr.status != prev.status
                        }
                    };
                    if materialized {
                        m.unread_parts.insert(part_id.clone());
                    }
                }
            }
            self.scroll.set_unread(m.unread_parts.len().min(99));
        }
        m.row_signatures = next;
        if self.following() && changed {
            m.unread_parts.clear();
            self.scroll.clear_unread();
            m.unread_epoch = self.scroll.unread_epoch();
            self.list.scroll_to_end();
        }
        changed
    }

    fn sync_selection_row_source(&self, m: &TranscriptModel) {
        let rows = Arc::clone(&m.rows);
        let parts = Arc::clone(&m.parts);
        let count = rows.len();
        self.selection.set_row_source(count, move |index| {
            let row = rows.get(index)?;
            let part = parts.get(row.part_ids.first()?)?;
            match part.kind.as_str() {
                "user" => (!part.text.is_empty()).then(|| part.text.clone()),
                "assistant" => {
                    let plain = markdown::plain_text(&part.text);
                    (!plain.is_empty()).then_some(plain)
                }
                _ => None,
            }
        });
    }

    /// Re-measure one row after its disclosure state or streaming frame changed,
    /// preserving the list's scroll offset inside the row, and dirty the cached
    /// list host so it repaints on the next frame.
    pub(super) fn splice_row(&mut self, row_id: &str, cx: &mut gpui::Context<Self>) {
        let mut m = self.model.borrow_mut();
        if let Some(index) = m.rows.iter().position(|r| r.row.id == row_id) {
            self.list.remeasure_items(m.turn_start(index)..index + 1);
            let signature = m.row_signature(index, &m.rows[index]);
            if let Some(entry) = m.row_signatures.get_mut(index) {
                entry.1 = signature;
            }
        }
        drop(m);
        self.notify_list(cx);
    }
}

impl TranscriptModel {
    pub(super) fn row_signature(&self, index: usize, row: &AgentTranscriptRow) -> blake3::Hash {
        let mut hasher = blake3::Hasher::new();
        hasher.update(row.row.id.as_bytes());
        hasher.update(row.row.kind.as_bytes());
        // A row's height also depends on its neighbours: the gap under it and,
        // for answer text, whether the reply carries on (no footer then) or
        // whether a streaming reply is still buffered empty.
        hasher.update(&self.row_gap(index).to_le_bytes());
        hasher.update(&[
            u8::from(self.reply_continues_after(index)),
            u8::from(self.is_empty_assistant(index)),
        ]);
        for id in &row.part_ids {
            hasher.update(id.as_bytes());
            if self.progress.focus.as_ref() == Some(id) {
                hasher.update(b"tool-focus");
            }
            if let Some(part) = self.parts.get(id) {
                hash_part(&mut hasher, part);
            }
            if self.full_answers.contains(id) {
                hasher.update(b"full");
            }
        }
        if let Some((copied_key, copied_row)) = &self.copied_part
            && copied_row == &row.row.id
        {
            hasher.update(b"copied:");
            hasher.update(copied_key.as_bytes());
        }
        hasher.update(
            self.group_selected
                .get(&row.row.id)
                .map_or("", String::as_str)
                .as_bytes(),
        );
        for key in self
            .open_folds
            .iter()
            .filter(|k| k.starts_with(&row.row.id))
        {
            hasher.update(key.as_bytes());
        }
        for key in self.expanded.iter().filter(|k| k.starts_with(&row.row.id)) {
            hasher.update(key.as_bytes());
        }
        for key in self
            .expanded_detail_outputs
            .iter()
            .filter(|k| k.starts_with(&row.row.id))
        {
            hasher.update(b"detail-all:");
            hasher.update(key.as_bytes());
        }
        if let Some(tid) = row.row.turn_id.as_deref()
            && let Some(origin) = self.input.chat_run_origins.get(tid)
        {
            hasher.update(origin.platform_wire.as_bytes());
            hasher.update(&[0]);
            hasher.update(origin.asker_label.as_bytes());
            hasher.update(&[0]);
            hasher.update(origin.chat_name.as_bytes());
        }
        if matches!(row.row.kind.as_str(), "turn-summary" | TURN_LIVE_KIND) {
            hasher.update(&[
                u8::from(self.open_turn_timelines.contains(&row.row.id)),
                u8::from(self.turn_timeline_table.contains(&row.row.id)),
            ]);
            if let Some(tid) = row.row.turn_id.as_deref() {
                let mut turn_parts: Vec<&Arc<Part>> = self
                    .parts
                    .values()
                    .filter(|p| p.turn_id.as_deref() == Some(tid))
                    .collect();
                turn_parts.sort_by_key(|p| p.sequence);
                for part in turn_parts {
                    hasher.update(part.id.as_bytes());
                    hasher.update(part.status.as_bytes());
                    hasher.update(&part.updated_sequence.unwrap_or(part.sequence).to_le_bytes());
                }
            }
        }
        hasher.finalize()
    }

    /// Resolves and latches a CJK content language for an assistant part from
    /// its full received text so streaming never oscillates font fallbacks.
    pub(super) fn resolved_language(&mut self, part_id: &str, full_text: &str) -> SharedString {
        if let Some(latched) = self.language_latch.get(part_id) {
            return latched.clone();
        }
        let detected = markdown::language(full_text);
        if matches!(detected.as_ref(), "zh-Hans" | "zh-Hant" | "ja" | "ko") {
            self.language_latch
                .insert(part_id.to_owned(), detected.clone());
        }
        detected
    }
}

fn hash_part(hasher: &mut blake3::Hasher, part: &Part) {
    hasher.update(part.id.as_bytes());
    hasher.update(&[0]);
    hasher.update(part.kind.as_bytes());
    hasher.update(&[0]);
    hasher.update(&part.sequence.to_le_bytes());
    hasher.update(&part.updated_sequence.unwrap_or(-1).to_le_bytes());
    hasher.update(&[u8::from(part.streaming), part.truncated.map_or(2, u8::from)]);
    hasher.update(part.status.as_bytes());
    hasher.update(&[0]);
    hasher.update(part.text.as_bytes());
    hasher.update(&[0]);
    hasher.update(part.output.as_bytes());
    hasher.update(&[0]);
    hasher.update(part.label.as_bytes());
    hasher.update(&[0]);
    if let Some(v) = &part.label_code {
        hasher.update(v.as_bytes());
    }
    hasher.update(&[0]);
    if let Some(v) = &part.event_type {
        hasher.update(v.as_bytes());
    }
    hasher.update(&[0]);
    if let Some(v) = &part.delivery_status {
        hasher.update(v.as_bytes());
    }
    hasher.update(&[0]);
    if let Some(v) = &part.sender_id {
        hasher.update(v.as_bytes());
    }
    hasher.update(&[0]);
    if let Some(v) = &part.sender_name {
        hasher.update(v.as_bytes());
    }
    hasher.update(&[part.sender_is_self.map_or(2, u8::from)]);
    hasher.update(&[0]);
    if let Some(v) = &part.handoff_by {
        hasher.update(v.as_bytes());
    }
    hasher.update(&[0]);
    if let Some(v) = &part.terminal_state {
        hasher.update(v.as_bytes());
    }
    hasher.update(&[0]);
    if let Some(v) = &part.completion_quality {
        hasher.update(v.as_bytes());
    }
    if let Some(ms) = part.duration_ms {
        hasher.update(&ms.to_le_bytes());
    }
    if let Some(ms) = part.created_at_ms {
        hasher.update(&ms.to_le_bytes());
    }
    if let Some(refs) = &part.references {
        hasher.update(format!("{refs:?}").as_bytes());
    }
    if let Some(mentions) = &part.prompt_mentions {
        hasher.update(format!("{mentions:?}").as_bytes());
    }
    if part.detail.view() != crate::agent::contract::dto::RecordRef::empty() {
        hasher.update(format!("{:?}", part.detail).as_bytes());
    }
}
