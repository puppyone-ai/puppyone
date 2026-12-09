//! Editor write path (`EditorView::dispatch`, external adoption, companion sync,
//! undo/redo, command execution, and multi-cursor editing).
use super::{EditorEvent, EditorView, MULTICURSOR_ANNOTATION, SYNC_COMPANION_ANNOTATION};
use crate::file_bench::engines::{
    text::{
        buffer::Buffer,
        change::ChangeSet,
        history::{minimal_diff, minimal_diff_buffers},
        selection::Selection,
        state::{Annotation, EditorState, Transaction, UserEvent},
    },
    view::extension::{SetAppearance, SetChromeInset, SetReadOnly, command::Command},
};
use gpui::{Context, Window};
use std::time::Instant;

impl EditorView {
    /// Adopt external document text via a minimal-diff `Annotation::EXTERNAL`
    /// transaction (`TA-71`, `DP-03`): abandons any open IME composition, maps
    /// the current selection across the minimal diff, and records a sealed
    /// undoable step so `⌘Z` recovers overwritten input.
    pub fn apply_external(&mut self, text: &str, cx: &mut Context<Self>) {
        self.abandon_composition(cx);
        let Some(changes) = minimal_diff(&self.state.doc, text) else {
            cx.notify();
            return;
        };
        let tr = Transaction::edit(changes, None, UserEvent::External).with_scroll_into_view(false);
        self.dispatch(tr, cx);
    }

    /// Adopt external document text (`TA-71`, `DP-03`).
    pub fn replace_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.apply_external(text, cx);
    }

    /// Reset the document with clean undo/redo history (for fresh document load
    /// when history must start empty).
    pub fn reset_document(&mut self, text: &str, cx: &mut Context<Self>) {
        self.abandon_composition(cx);
        self.state = EditorState::new(text);
        self.secondary.clear();
        self.held_anchor = None;
        self.committed_rev = self.committed_rev.wrapping_add(1);
        self.history.clear();
        self.caches.doc_deco_key = None;
        self.caches.reveal_deco_key = None;
        cx.notify();
    }

    /// Apply a companion source-panel edit via minimal-diff `ChangeSet`
    /// annotated with `"sync.companion"` (`TA-70`): never mutates
    /// `self.read_only`, maps selection properly, and records history weight
    /// proportional only to the edit delta.
    pub fn sync_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.abandon_composition(cx);
        let Some(changes) = minimal_diff(&self.state.doc, text) else {
            return;
        };
        let tr = Transaction::edit(changes, None, UserEvent::Input)
            .with_annotation(SYNC_COMPANION_ANNOTATION)
            .with_scroll_into_view(false);
        self.dispatch(tr, cx);
    }

    pub fn sync_buffer(&mut self, after: &Buffer, cx: &mut Context<Self>) {
        self.abandon_composition(cx);
        let Some(changes) = minimal_diff_buffers(&self.state.doc, after) else {
            return;
        };
        let tr = Transaction::edit(changes, None, UserEvent::Input)
            .with_annotation(SYNC_COMPANION_ANNOTATION)
            .with_scroll_into_view(false);
        self.dispatch(tr, cx);
    }

    pub fn dispatch(&mut self, tr: Transaction, cx: &mut Context<Self>) {
        self.dispatch_inner(tr, cx);
    }

    fn dispatch_inner(&mut self, mut tr: Transaction, cx: &mut Context<Self>) -> bool {
        // Any edit or selection transaction outside the input method ends an
        // open composition first (`TA-16`); pure configuration `StateEffect`s
        // (such as `SetAppearance`) leave an in-flight preedit untouched.
        if !self.ime.updating && (!tr.changes.is_empty() || tr.selection.is_some()) {
            self.commit_composition(cx);
        }

        // Apply view-level configuration effects (`TA-21`) before read-only
        // filtering so `SetReadOnly(false)` takes effect immediately.
        for eff in tr.effects::<SetReadOnly>() {
            let next = eff.0;
            if next != self.read_only {
                if next {
                    self.pointer.link_press = None;
                    self.commit_composition(cx);
                }
                self.read_only = next;
                self.caches.doc_deco_key = None;
                self.caches.reveal_deco_key = None;
            }
        }
        for eff in tr.effects::<SetAppearance>() {
            if self.dark != eff.dark {
                self.dark = eff.dark;
            }
        }
        for eff in tr.effects::<SetChromeInset>() {
            if self.chrome_inset != eff.0 {
                self.chrome_inset = eff.0;
            }
        }

        // TA-07: read-only is a transaction filter that strips document edits
        // while preserving selection updates and view/configuration effects!
        if self.read_only
            && !tr.is_annotation(Annotation::EXTERNAL)
            && !tr.is_annotation(SYNC_COMPANION_ANNOTATION)
        {
            tr.changes = ChangeSet::default();
        }
        self.extensions
            .filter_transaction(&mut tr, &self.state, self.read_only);

        let scroll = tr.scroll_into_view && (!tr.changes.is_empty() || tr.selection.is_some());
        let event = tr.event;
        let is_external = tr.is_annotation(Annotation::EXTERNAL);
        let is_compose = tr.is_annotation(Annotation::INPUT_COMPOSE);
        let is_multicursor = tr.is_annotation(MULTICURSOR_ANNOTATION);
        let effects = tr.effects.clone();
        let pre_anchor = self.scroll_anchor();
        let applied = self.state.apply(tr);
        if let Some(ref applied) = applied {
            if !applied.changes.is_empty() {
                self.held_anchor = pre_anchor.and_then(|mut a| {
                    a.map(&applied.changes, self.state.revision).then(|| {
                        a.anchor.offset = a.anchor.resolve(&self.state.doc);
                        (a, self.scroll_y, self.state.revision)
                    })
                });
            }
            self.extensions.prepare_applied(applied, &self.state);
            if !is_multicursor && !self.secondary.is_empty() {
                for sec in &mut self.secondary {
                    *sec = sec.map(&applied.changes);
                }
                let primary_range = self.state.selection.as_range();
                let mut seen = Vec::new();
                self.secondary.retain(|s| {
                    let r = s.as_range();
                    r != primary_range && !seen.contains(&r) && {
                        seen.push(r);
                        true
                    }
                });
            }
        }

        // The caret stays where the input method put it while it composes.
        if !self.history.composing()
            && let Some(selection) = self.extensions.normalize_selection(&self.state)
        {
            self.state.selection = selection;
        }

        let ext_changed = self.extensions.apply_effects_and_fields(
            applied.as_ref(),
            &effects,
            &self.state,
            self.read_only,
        );
        if ext_changed {
            self.caches.doc_deco_key = None;
            self.caches.reveal_deco_key = None;
        }

        let doc_modified = applied.is_some();
        match applied {
            Some(applied) => {
                // Committed edits never defer preview projection behind an in-flight pointer gesture.
                self.pointer.drag = None;
                if !is_compose && !self.history.composing() {
                    self.committed_rev = self.state.revision;
                }
                self.history.record(&applied, &self.state, Instant::now());
                let focused = self.focused_before;
                self.extensions.applied(&applied, &self.state, focused);
                if !is_compose
                    && let Some(find_res) = self
                        .plugin::<super::super::extension::plugins::FindPlugin>()
                        .filter(|p| !p.marks.query.is_empty())
                        .map(|p| p.marks.result())
                {
                    cx.emit(EditorEvent::FindResult {
                        current: find_res.0,
                        total: find_res.1,
                    });
                }
                if !is_external && !is_compose {
                    cx.emit(EditorEvent::Changed(event));
                }
            }
            None => {
                let (focused, selecting) = (self.focused_before, self.pointer.drag.is_some());
                self.extensions
                    .selection_changed(&self.state, focused, selecting);
            }
        }
        self.pointer.reveal_caret |= scroll;
        // A newer caret reveal or an edit supersedes a pending top reveal.
        if scroll || doc_modified {
            self.pointer.reveal_top = None;
        }
        self.blink.epoch = Instant::now();
        cx.notify();
        doc_modified
    }

    pub fn undo(&mut self, redo: bool, cx: &mut Context<Self>) {
        // Undo during a composition belongs to nobody: the input method owns
        // the marked text until it commits (`TA-16`).
        if self.read_only || self.composing() {
            return;
        }
        if self.extensions.owns_history() {
            self.extensions.history(redo);
            cx.notify();
            return;
        }
        if let Some((ticket, tr)) = self.history.begin_step(redo) {
            let applied = self.dispatch_inner(tr, cx);
            self.history.finish_step(ticket, applied);
        }
    }

    /// A companion view shares this document history while the page can be in
    /// reading mode (`TA-70`): dispatches with `"sync.companion"` without ever
    /// mutating `self.read_only`.
    pub(crate) fn replay_history(&mut self, redo: bool, cx: &mut Context<Self>) {
        if self.composing() {
            return;
        }
        if let Some((ticket, tr)) = self.history.begin_step(redo) {
            let tr = tr.with_annotation(SYNC_COMPANION_ANNOTATION);
            let applied = self.dispatch_inner(tr, cx);
            self.history.finish_step(ticket, applied);
        }
    }

    /// See `chrome_inset` (`TA-21`).
    /// A widget control, format action, or hotspot ran a command. Commits any
    /// open IME composition BEFORE invoking the extension command (`TA-16`,
    /// `TODO-92`).
    pub fn run_command(&mut self, command: &Command, window: &mut Window, cx: &mut Context<Self>) {
        if command.focuses_editor() {
            self.focus.focus(window, cx);
        }
        self.commit_composition(cx);
        if let Some(tr) = self.extensions.command(command, &self.state) {
            self.dispatch(tr, cx);
        }
    }

    pub fn set_selection(&mut self, selection: Selection, cx: &mut Context<Self>) {
        self.dispatch(Transaction::select(selection), cx);
    }

    /// Insert text at the selection (paste, programmatic input, or multi-cursor
    /// typing). An open composition is committed first.
    pub fn insert(&mut self, text: &str, event: UserEvent, cx: &mut Context<Self>) {
        self.commit_composition(cx);
        if !self.secondary.is_empty() {
            self.apply_multicursor_replace(text, event, None, cx);
            return;
        }
        let range = self.state.selection.as_range();
        let caret = range.start + text.len();
        self.dispatch(
            Transaction::edit(
                ChangeSet::replace(range, text),
                Some(Selection::cursor(caret)),
                event,
            ),
            cx,
        );
    }

    /// Apply `text` across `[primary, ..secondary]` in a single `ChangeSet`
    /// transaction so `⌘Z` reverts all cursors together (`CE-01`).
    pub(in crate::file_bench::engines::view) fn apply_multicursor_replace(
        &mut self,
        text: &str,
        event: UserEvent,
        extra_tag: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let mut items: Vec<(usize, std::ops::Range<usize>)> =
            Vec::with_capacity(1 + self.secondary.len());
        items.push((0, self.state.selection.as_range()));
        for (i, sec) in self.secondary.iter().enumerate() {
            items.push((i + 1, sec.as_range()));
        }
        items.sort_by_key(|(_, r)| (r.start, r.end));
        // Coalesce overlapping cursor selections.
        let mut merged: Vec<(Vec<usize>, std::ops::Range<usize>)> = Vec::with_capacity(items.len());
        for (idx, r) in items {
            if let Some((owners, prev)) = merged.last_mut()
                && r.start < prev.end
            {
                prev.end = prev.end.max(r.end);
                owners.push(idx);
            } else if let Some((owners, prev)) = merged.last_mut()
                && r.start == prev.end
                && r.is_empty()
                && prev.start == prev.end
            {
                owners.push(idx);
            } else {
                merged.push((vec![idx], r));
            }
        }
        let mut changes = Vec::with_capacity(merged.len());
        let mut new_carets = vec![0usize; 1 + self.secondary.len()];
        let mut delta: isize = 0;
        for (owners, range) in merged {
            let new_pos = (range.start as isize + delta + text.len() as isize) as usize;
            for owner in owners {
                new_carets[owner] = new_pos;
            }
            delta += text.len() as isize - range.len() as isize;
            changes.push(crate::file_bench::engines::text::change::Change {
                range,
                insert: text.to_owned(),
            });
        }
        let primary = Selection::cursor(new_carets[0]);
        let mut next_secondary = Vec::with_capacity(self.secondary.len());
        for &pos in &new_carets[1..] {
            let sel = Selection::cursor(pos);
            if pos != primary.head && !next_secondary.iter().any(|s: &Selection| s.head == pos) {
                next_secondary.push(sel);
            }
        }
        self.secondary = next_secondary;
        let mut tr = Transaction::edit(ChangeSet::new(changes), Some(primary), event)
            .with_annotation(MULTICURSOR_ANNOTATION);
        if let Some(tag) = extra_tag {
            tr = tr.with_annotation(tag);
        }
        self.dispatch(tr, cx);
    }
}
