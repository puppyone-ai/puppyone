//! Markdown editing commands (product core/commands): every command produces
//! a source transaction; the view applies it. `intercept` is the
//! `markdownEditingKeymap` entry point for the view's edit intents.
mod block;
pub mod block_move;
pub mod highlight;
mod inline;
pub mod insert;
mod keymap;
pub mod selection;
#[cfg(test)]
#[path = "tests.rs"]
mod unit_tests;

pub use keymap::{Cx, FormatCommand, intercept, run_format};

/// The feature id of Markdown formatting commands.
pub const FORMAT_FEATURE_ID: &str = "markdown.format";

use crate::file_bench::engines::text::{
    change::{Change, ChangeSet},
    selection::Selection,
    state::{EditorState, Transaction, UserEvent},
};
use std::ops::Range;

/// Source line indices touched by the selection (`getSelectedLineNumbers`).
pub(super) fn selected_lines(state: &EditorState) -> Range<usize> {
    let s = state.selection;
    state.doc.line_index(s.from())..state.doc.line_index(s.to()) + 1
}

/// A transaction from non-overlapping changes in original coordinates.
pub(super) fn edit(
    changes: Vec<Change>,
    selection: Option<Selection>,
    event: UserEvent,
) -> Option<Transaction> {
    let changes = ChangeSet::new(changes);
    if changes.is_empty() && selection.is_none() {
        return None;
    }
    Some(Transaction::edit(changes, selection, event))
}

pub(super) fn change(range: Range<usize>, insert: impl Into<String>) -> Change {
    Change {
        range,
        insert: insert.into(),
    }
}

/// The sources of the blocks a feature renders as a widget.
pub(super) fn plans_blocks(
    plans: &[crate::file_bench::viewers::markdown::core::plans::Plan],
) -> impl Iterator<Item = Range<usize>> + '_ {
    plans
        .iter()
        .filter(|p| p.embed().is_some())
        .map(|p| p.source.clone())
}

/// A handled key that changes nothing (the format owns it).
pub(super) fn handled(state: &EditorState) -> Option<Transaction> {
    let mut tr = Transaction::select(state.selection);
    tr.scroll_into_view = false;
    Some(tr)
}
