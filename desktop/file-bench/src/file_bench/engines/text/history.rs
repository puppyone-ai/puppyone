//! Undo history (CodeMirror `history()`, `TA-02`, `TA-05`): consecutive input
//! of the same kind within the group delay composes into a single `ChangeSet`
//! and a single `inverse` `ChangeSet`; commands, paste and external content
//! always start a new step. Undo and redo apply one `ChangeSet` in one shot,
//! and history classification reads hierarchical `Transaction` annotations.
//!
//! An IME composition is one step: its provisional edits are not recorded
//! while it is open, and when it ends the document before it and the
//! document after it become a single sealed `"input.type"` step (nothing when
//! the composition was cancelled), so undo never shows intermediate preedit
//! text such as pinyin letters.
use super::{
    buffer::Buffer,
    change::ChangeSet,
    rope::Rope,
    selection::Selection,
    state::{Annotation, Applied, EditorState, StateEffect, Transaction, UserEvent},
};
use std::{
    ops::Range,
    time::{Duration, Instant},
};

/// CodeMirror `newGroupDelay`.
pub const GROUP_DELAY: Duration = Duration::from_millis(500);
/// Bound on retained steps (product `DOCUMENT_HISTORY_POLICY.maxEntries`).
pub const MAX_STEPS: usize = 200;
/// Bound on retained change bytes (`DOCUMENT_HISTORY_POLICY.maxBytes`).
pub const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupKind {
    Input,
    Delete,
}

fn group_kind(applied: &Applied) -> Option<GroupKind> {
    if applied.is_annotation(Annotation::INPUT_PASTE)
        || applied.is_annotation(Annotation::INPUT_COMPOSE)
        || applied.is_annotation(Annotation::COMMAND)
    {
        return None;
    }
    if applied.is_annotation(Annotation::INPUT) {
        Some(GroupKind::Input)
    } else if applied.is_annotation(Annotation::DELETE) {
        Some(GroupKind::Delete)
    } else {
        None
    }
}

#[derive(Clone, Debug)]
struct Step {
    /// Single composed forward `ChangeSet` (`A -> B`), for redo.
    changes: ChangeSet,
    /// Single composed inverse `ChangeSet` (`B -> A`), for undo.
    inverse: ChangeSet,
    selection_before: Selection,
    selection_after: Selection,
    /// The step's invertible effects, in order: replayed on redo, their
    /// inverses (in reverse order) on undo.
    effects: Vec<StateEffect>,
    group: Option<GroupKind>,
    at: Instant,
    /// Later input never joins this step (a committed composition).
    sealed: bool,
}

/// An open IME composition: the `O(1)` rope snapshot and selection before it,
/// plus the incrementally composed [`ChangeSet`] so `end_composition` stays
/// `O(|edit|)` even when a rope leaf splits mid-composition (`TA-16`, `TA-81`).
struct Composing {
    doc: Buffer,
    selection: Selection,
    recorded_rev: u64,
    changes: ChangeSet,
}

#[derive(Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    composing: Option<Composing>,
}

/// Ticket returned by [`History::begin_step`] so undo/redo transactions can
/// pass through `EditorView::dispatch` (`TA-06`) and commit or roll back cleanly.
pub struct StepTicket {
    step: Step,
    redo: bool,
}

/// Trim unchanged UTF-8 character-boundary prefix and suffix from a single
/// composed change in `O(|old| + |insert|)` without touching untouched rope leaves.
fn minimal_from_composed(before: &Buffer, changes: &ChangeSet) -> Option<ChangeSet> {
    let slice = changes.changes();
    if slice.is_empty() {
        return None;
    }
    if slice.len() > 1 {
        return Some(changes.clone());
    }
    let ch = &slice[0];
    let old_cow = before.slice_cow(ch.range.clone());
    let old = old_cow.as_ref();
    let new = ch.insert.as_str();
    if old == new {
        return None;
    }
    let mut prefix = old
        .as_bytes()
        .iter()
        .zip(new.as_bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while prefix > 0 && (!old.is_char_boundary(prefix) || !new.is_char_boundary(prefix)) {
        prefix -= 1;
    }
    let room = (old.len() - prefix).min(new.len() - prefix);
    let mut suffix = old.as_bytes()[old.len() - room..]
        .iter()
        .rev()
        .zip(new.as_bytes()[new.len() - room..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while suffix > 0
        && (!old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix))
    {
        suffix -= 1;
    }
    let old_end = old.len() - suffix;
    let new_end = new.len() - suffix;
    if prefix == old_end && prefix == new_end {
        return None;
    }
    Some(ChangeSet::replace(
        ch.range.start + prefix..ch.range.start + old_end,
        new[prefix..new_end].to_owned(),
    ))
}

/// The single replacement turning `before` into `after` (common prefix and
/// suffix trimmed on character boundaries in `O(log n + |changed|)` without
/// materialising `flat`); `None` when they are equal.
pub fn minimal_diff_buffers(before: &Buffer, after: &Buffer) -> Option<ChangeSet> {
    if before.rope().ptr_eq(after.rope()) {
        return None;
    }
    let raw_prefix = before.rope().common_prefix_bytes(after.rope());
    if raw_prefix == before.len() && before.len() == after.len() {
        return None;
    }
    let mut prefix = before.clamp(raw_prefix.min(before.len()).min(after.len()));
    while prefix > 0 && after.clamp(prefix) != prefix {
        prefix = before.clamp(prefix - 1);
    }
    let room = before.len().min(after.len()) - prefix;
    let mut suffix = before.rope().common_suffix_bytes(after.rope(), room);
    while suffix > 0
        && (before.clamp(before.len() - suffix) != before.len() - suffix
            || after.clamp(after.len() - suffix) != after.len() - suffix)
    {
        suffix -= 1;
    }
    let insert = after.slice_cow(prefix..after.len() - suffix);
    Some(ChangeSet::replace(
        prefix..before.len() - suffix,
        insert.into_owned(),
    ))
}

/// Minimal `ChangeSet` turning `before` into `after` without materialising
/// `before`'s flat buffer (`TA-70`, `TA-71`, `DP-02`).
pub fn minimal_diff(before: &Buffer, after: &str) -> Option<ChangeSet> {
    if before.eq_str(after) {
        return None;
    }
    let after_buf = Buffer::from_rope(Rope::from_text(after));
    minimal_diff_buffers(before, &after_buf)
}

/// Minimal UTF-16 `(range, insert)` turning `before` into `after` directly on
/// two rope [`Buffer`]s without flattening either (`TA-70`, `CE-02`).
pub fn minimal_diff_buffers_utf16(
    before: &Buffer,
    after: &Buffer,
) -> Option<(Range<usize>, String)> {
    let cs = minimal_diff_buffers(before, after)?;
    let ch = cs.changes().first()?;
    let start = before.byte_to_utf16(ch.range.start);
    let end = before.byte_to_utf16(ch.range.end);
    Some((start..end, ch.insert.clone()))
}

/// Minimal UTF-16 `(range, insert)` turning `before` into `after` (`TA-70`
/// companion pane sync without full-document replacement).
pub fn minimal_diff_utf16(before: &str, after: &Buffer) -> Option<(Range<usize>, String)> {
    if after.eq_str(before) {
        return None;
    }
    let before_buf = Buffer::from_rope(Rope::from_text(before));
    minimal_diff_buffers_utf16(&before_buf, after)
}

/// The effects of `applied` that history keeps with its step.
fn invertible(applied: &Applied) -> Vec<StateEffect> {
    applied
        .effects
        .iter()
        .filter(|e| e.inverted().is_some())
        .cloned()
        .collect()
}

fn replacement(before: &Buffer, after: &Buffer) -> Option<ChangeSet> {
    minimal_diff_buffers(before, after)
}

impl History {
    pub fn record(&mut self, applied: &Applied, after: &EditorState, now: Instant) {
        let at = applied.timestamp().unwrap_or(now);
        if applied.is_annotation(Annotation::UNDO)
            || applied.is_annotation(Annotation::REDO)
            || applied.is_annotation(Annotation::SELECT)
            || applied.is_annotation(Annotation::CONFIG)
        {
            return;
        }
        if applied.is_annotation(Annotation::EXTERNAL) {
            // DP-03: external adoption is recorded as its own sealed undoable step
            // so `⌘Z` recovers overwritten local input while preserving earlier steps.
            self.composing = None;
            self.redo.clear();
            self.push(Step {
                changes: applied.changes.clone(),
                inverse: applied.inverse.clone(),
                selection_before: applied.before_selection,
                selection_after: after.selection,
                effects: invertible(applied),
                group: None,
                at,
                sealed: true,
            });
            return;
        }
        if let Some(comp) = &mut self.composing {
            if comp.recorded_rev + 1 == after.revision {
                comp.changes = comp.changes.compose(&applied.changes);
                comp.recorded_rev = after.revision;
            }
            // Folded into one step by `end_composition`.
            return;
        }
        self.redo.clear();
        let kind = group_kind(applied);
        let joins = kind.is_some()
            && self.undo.last().is_some_and(|step| {
                !step.sealed
                    && step.group == kind
                    && at.saturating_duration_since(step.at) < GROUP_DELAY
                    && step.selection_after == applied.before_selection
            });
        if joins {
            let step = self.undo.last_mut().unwrap();
            step.changes = step.changes.compose(&applied.changes);
            step.inverse = applied.inverse.compose(&step.inverse);
            step.selection_after = after.selection;
            step.effects.extend(invertible(applied));
            step.at = at;
            self.trim();
        } else {
            self.push(Step {
                changes: applied.changes.clone(),
                inverse: applied.inverse.clone(),
                selection_before: applied.before_selection,
                selection_after: after.selection,
                effects: invertible(applied),
                group: kind,
                at,
                sealed: false,
            });
        }
    }

    fn push(&mut self, step: Step) {
        self.undo.push(step);
        self.trim();
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.composing = None;
    }

    /// The view that recorded this history is going away: an open
    /// composition is dropped and later input starts a new step.
    pub fn seal(&mut self) {
        self.composing = None;
        if let Some(step) = self.undo.last_mut() {
            step.sealed = true;
        }
    }

    /// `trimHistory`: the newest steps are kept within both the step and
    /// the byte budget; the oldest undo steps go first, then the furthest
    /// redo steps.
    fn trim(&mut self) {
        let weight = |s: &Step| s.changes.weight();
        let mut bytes: usize = self.undo.iter().chain(&self.redo).map(weight).sum();
        while self.undo.len() + self.redo.len() > MAX_STEPS || bytes > MAX_BYTES {
            let dropped = if !self.undo.is_empty() {
                self.undo.remove(0)
            } else {
                self.redo.remove(0)
            };
            bytes -= weight(&dropped);
        }
    }

    /// An IME composition starts from `state`; its edits wait for
    /// `end_composition`.
    pub fn begin_composition(&mut self, state: &EditorState) {
        if self.composing.is_none() {
            self.composing = Some(Composing {
                doc: state.doc.clone(),
                selection: state.selection,
                recorded_rev: state.revision,
                changes: ChangeSet::default(),
            });
        }
    }

    pub fn composing(&self) -> bool {
        self.composing.is_some()
    }

    /// Pre-composition document snapshot (`O(1)` rope handle) while an IME
    /// composition is open; `None` otherwise (`CE-02`, `TA-16`).
    pub fn composing_doc(&self) -> Option<&Buffer> {
        self.composing.as_ref().map(|c| &c.doc)
    }

    /// Close the open composition at `state`: one sealed `Input` step from
    /// the document before it, none when it was cancelled. Returns whether
    /// the document changed.
    pub fn end_composition(&mut self, state: &EditorState, now: Instant) -> bool {
        let Some(composing) = self.composing.take() else {
            return false;
        };
        let forward = if composing.recorded_rev == state.revision {
            minimal_from_composed(&composing.doc, &composing.changes)
        } else {
            replacement(&composing.doc, &state.doc)
        };
        let Some(forward) = forward else {
            return false;
        };
        self.redo.clear();
        let inverse = forward.invert(&composing.doc);
        self.push(Step {
            changes: forward,
            inverse,
            selection_before: composing.selection,
            selection_after: state.selection,
            effects: Vec::new(),
            group: Some(GroupKind::Input),
            at: now,
            sealed: true,
        });
        true
    }

    /// Drop the open composition without recording a step, returning the
    /// pre-composition `(doc, selection)` snapshot so callers replacing the
    /// document externally revert uncommitted marked text before diffing.
    pub fn take_abandoned_composition(&mut self) -> Option<(Buffer, Selection)> {
        self.composing.take().map(|c| (c.doc, c.selection))
    }

    /// Drop the open composition without a step (the document is being
    /// replaced from storage).
    pub fn abandon_composition(&mut self) {
        self.composing = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn last_undo_weight(&self) -> Option<usize> {
        self.undo.last().map(|s| s.changes.weight())
    }

    /// Pop one undo (`redo == false`) or redo (`redo == true`) step and build
    /// its `Transaction` annotated with `Annotation::UNDO` or `Annotation::REDO`
    /// (`TA-06`). Pair with [`Self::finish_step`].
    pub fn begin_step(&mut self, redo: bool) -> Option<(StepTicket, Transaction)> {
        let step = if redo {
            self.redo.pop()?
        } else {
            self.undo.pop()?
        };
        let (changes, selection, event, effects) = if redo {
            (
                step.changes.clone(),
                step.selection_after,
                UserEvent::Redo,
                step.effects.clone(),
            )
        } else {
            (
                step.inverse.clone(),
                step.selection_before,
                UserEvent::Undo,
                step.effects
                    .iter()
                    .rev()
                    .filter_map(StateEffect::inverted)
                    .collect(),
            )
        };
        let mut tr = Transaction::edit(changes, Some(selection), event);
        tr.effects.extend(effects);
        Some((StepTicket { step, redo }, tr))
    }

    /// Commit (`applied == true`) or roll back (`applied == false`) a popped
    /// history step from [`Self::begin_step`].
    pub fn finish_step(&mut self, ticket: StepTicket, applied: bool) {
        match (ticket.redo, applied) {
            (true, true) | (false, false) => self.undo.push(ticket.step),
            (false, true) | (true, false) => self.redo.push(ticket.step),
        }
    }

    /// Apply one undo (`redo == false`) or redo step to `state` in a single
    /// `Transaction` (`TA-02`, `TA-06`).
    pub fn step(&mut self, state: &mut EditorState, redo: bool) -> bool {
        let Some((ticket, tr)) = self.begin_step(redo) else {
            return false;
        };
        let applied = state.apply(tr).is_some();
        self.finish_step(ticket, applied);
        applied
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/editor/unit/po_file_bench/engines/text/history.rs"]
mod unit_tests;
