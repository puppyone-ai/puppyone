//! Line-wise editing commands of CodeMirror's standard keymap
//! (`@codemirror/commands`): move and copy the selected lines, delete them,
//! insert a blank line, select whole lines, indent and outdent by the
//! format's indent unit, and jump to the matching bracket. Pure functions of
//! the editor state; the view binds them (`mod.rs`) and dispatches the
//! transaction they build.
use crate::file_bench::engines::text::{
    change::{Assoc, Change, ChangeSet},
    selection::Selection,
    state::{EditorState, Transaction, UserEvent},
};
use std::ops::Range;

/// A line command (the view's actions map onto these one to one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCommand {
    /// `moveLineUp` / `moveLineDown` (`Alt-↑` / `Alt-↓`).
    Move { up: bool },
    /// `copyLineUp` / `copyLineDown` (`Alt-Shift-↑` / `Alt-Shift-↓`).
    Copy { up: bool },
    /// `deleteLine` (`Mod-Shift-K`).
    Delete,
    /// `insertBlankLine` (`Mod-Enter`): a new line below, indented like this one.
    InsertBlank,
    /// `selectLine`: the selected lines, through their line breaks.
    SelectLine,
    /// `indentMore` / `indentLess` (`Mod-]` / `Mod-[`).
    Indent { more: bool },
    /// `cursorMatchingBracket` (`Mod-Shift-\`).
    MatchingBracket,
}

impl LineCommand {
    /// Whether the command edits the document (and so stands aside while it
    /// is read-only).
    pub fn edits(self) -> bool {
        !matches!(self, Self::SelectLine | Self::MatchingBracket)
    }
}

/// The transaction `command` makes on `state` (`None` when it does nothing).
/// `indent_unit` is the number of spaces one indentation level takes.
pub fn run(command: LineCommand, state: &EditorState, indent_unit: usize) -> Option<Transaction> {
    match command {
        LineCommand::Move { up } => move_lines(state, up),
        LineCommand::Copy { up } => copy_lines(state, up),
        LineCommand::Delete => delete_lines(state),
        LineCommand::InsertBlank => insert_blank_line(state),
        LineCommand::SelectLine => Some(select_line(state)),
        LineCommand::Indent { more } => indent_lines(state, indent_unit.max(1), more),
        LineCommand::MatchingBracket => matching_bracket(state),
    }
}

/// The lines the selection covers (`selectedLineBlocks`): a range ending at
/// the start of a line leaves that line out.
fn selected_lines(state: &EditorState) -> Range<usize> {
    let doc = &state.doc;
    let sel = state.selection;
    let first = doc.line_index(sel.from());
    let mut last = doc.line_index(sel.to());
    if !sel.is_empty() && last > first && sel.to() == doc.line_range(last).start {
        last -= 1;
    }
    first..last + 1
}

/// Byte range of `lines`, without the final line break.
fn block_range(state: &EditorState, lines: &Range<usize>) -> Range<usize> {
    let doc = &state.doc;
    doc.line_range(lines.start).start..doc.line_range(lines.end - 1).end
}

fn shifted(selection: Selection, delta: isize) -> Selection {
    let shift = |offset: usize| (offset as isize + delta).max(0) as usize;
    Selection::range(shift(selection.anchor), shift(selection.head))
}

fn command(changes: ChangeSet, selection: Selection) -> Transaction {
    Transaction::edit(changes, Some(selection), UserEvent::Command)
}

fn move_lines(state: &EditorState, up: bool) -> Option<Transaction> {
    let doc = &state.doc;
    let lines = selected_lines(state);
    let block = block_range(state, &lines);
    let text = doc.slice_cow(block.clone()).into_owned();
    if up {
        let above = lines.start.checked_sub(1)?;
        let neighbour = doc.line_range(above);
        let moved = doc.slice_cow(neighbour.clone()).into_owned();
        let changes = ChangeSet::replace(neighbour.start..block.end, format!("{text}\n{moved}"));
        let delta = -((moved.len() + 1) as isize);
        Some(command(changes, shifted(state.selection, delta)))
    } else {
        if lines.end >= doc.line_count() {
            return None;
        }
        let neighbour = doc.line_range(lines.end);
        let moved = doc.slice_cow(neighbour.clone()).into_owned();
        let changes = ChangeSet::replace(block.start..neighbour.end, format!("{moved}\n{text}"));
        let delta = (moved.len() + 1) as isize;
        Some(command(changes, shifted(state.selection, delta)))
    }
}

fn copy_lines(state: &EditorState, up: bool) -> Option<Transaction> {
    let lines = selected_lines(state);
    let block = block_range(state, &lines);
    let text = state.doc.slice_cow(block.clone()).into_owned();
    // The copy goes below the block; copying down moves the selection onto
    // it, copying up leaves the selection on the original (now upper) lines.
    let changes = ChangeSet::replace(block.end..block.end, format!("\n{text}"));
    let selection = if up {
        state.selection
    } else {
        shifted(state.selection, (text.len() + 1) as isize)
    };
    Some(command(changes, selection))
}

fn delete_lines(state: &EditorState) -> Option<Transaction> {
    let doc = &state.doc;
    if doc.is_empty() {
        return None;
    }
    let lines = selected_lines(state);
    let block = block_range(state, &lines);
    let column = state.selection.head - doc.line_range(doc.line_index(state.selection.head)).start;
    // Take a neighbouring line break with the lines: the following one, or the
    // preceding one at the end of the document.
    let (range, next_line) = if lines.end < doc.line_count() {
        (block.start..doc.line_range(lines.end).start, lines.end)
    } else if block.start > 0 {
        (block.start - 1..block.end, lines.start - 1)
    } else {
        (block.clone(), lines.start)
    };
    let changes = ChangeSet::replace(range, "");
    // The caret keeps its column on the line that takes the deleted lines' place.
    let target = doc.line_range(next_line);
    let caret = changes.map((target.start + column).min(target.end), Assoc::Before);
    Some(command(changes, Selection::cursor(caret)))
}

fn insert_blank_line(state: &EditorState) -> Option<Transaction> {
    let doc = &state.doc;
    let line = doc.line_range(doc.line_index(state.selection.head));
    let indent: String = doc
        .slice_cow(line.clone())
        .chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .collect();
    let insert = format!("\n{indent}");
    let caret = line.end + insert.len();
    Some(command(
        ChangeSet::replace(line.end..line.end, insert),
        Selection::cursor(caret),
    ))
}

fn select_line(state: &EditorState) -> Transaction {
    let doc = &state.doc;
    let sel = state.selection;
    let from = doc.line_range(doc.line_index(sel.from())).start;
    let to = (doc.line_range(doc.line_index(sel.to())).end + 1).min(doc.len());
    Transaction::select(Selection::range(from, to))
}

fn indent_lines(state: &EditorState, unit: usize, more: bool) -> Option<Transaction> {
    let doc = &state.doc;
    let mut changes = Vec::new();
    for line in selected_lines(state) {
        let range = doc.line_range(line);
        if more {
            if !range.is_empty() {
                changes.push(Change {
                    range: range.start..range.start,
                    insert: " ".repeat(unit),
                });
            }
            continue;
        }
        let text = doc.slice_cow(range.clone());
        let remove = match text.as_bytes().first() {
            Some(b'\t') => 1,
            _ => text.bytes().take(unit).take_while(|b| *b == b' ').count(),
        };
        if remove > 0 {
            changes.push(Change {
                range: range.start..range.start + remove,
                insert: String::new(),
            });
        }
    }
    if changes.is_empty() {
        return None;
    }
    let changes = ChangeSet::new(changes);
    let sel = state.selection;
    let selection = Selection::range(
        changes.map(sel.anchor, Assoc::After),
        changes.map(sel.head, Assoc::After),
    );
    Some(command(changes, selection))
}

/// Brackets farther apart than this are not matched (CodeMirror's
/// `maxScanDistance`).
const MAX_BRACKET_SCAN: usize = 10_000;

fn partner(bracket: char) -> Option<(char, bool)> {
    Some(match bracket {
        '(' => (')', true),
        '[' => (']', true),
        '{' => ('}', true),
        ')' => ('(', false),
        ']' => ('[', false),
        '}' => ('{', false),
        _ => return None,
    })
}

/// `matchBrackets(state, pos, dir)`: the bracket before (`dir < 0`) or after
/// `pos` and its partner, as byte ranges.
fn match_bracket(
    state: &EditorState,
    pos: usize,
    before: bool,
) -> Option<(Range<usize>, Range<usize>)> {
    let doc = &state.doc;
    let window = doc.clamp(pos.saturating_sub(4))..doc.clamp((pos + 4).min(doc.len()));
    let (start, bracket) = if before {
        let text = doc.slice_cow(window.start..pos);
        let c = text.chars().next_back()?;
        (pos - c.len_utf8()..pos, c)
    } else {
        let text = doc.slice_cow(pos..window.end);
        let c = text.chars().next()?;
        (pos..pos + c.len_utf8(), c)
    };
    let (other, opening) = partner(bracket)?;
    let mut depth = 0usize;
    if opening {
        let end = doc.clamp((start.end + MAX_BRACKET_SCAN).min(doc.len()));
        let text = doc.slice_cow(start.end..end);
        for (i, c) in text.char_indices() {
            if c == bracket {
                depth += 1;
            } else if c == other {
                if depth == 0 {
                    let at = start.end + i;
                    return Some((start, at..at + c.len_utf8()));
                }
                depth -= 1;
            }
        }
    } else {
        let begin = doc.clamp(start.start.saturating_sub(MAX_BRACKET_SCAN));
        let text = doc.slice_cow(begin..start.start);
        for (i, c) in text.char_indices().rev() {
            if c == bracket {
                depth += 1;
            } else if c == other {
                if depth == 0 {
                    let at = begin + i;
                    return Some((start, at..at + c.len_utf8()));
                }
                depth -= 1;
            }
        }
    }
    None
}

fn matching_bracket(state: &EditorState) -> Option<Transaction> {
    let head = state.selection.head;
    let len = state.doc.len();
    let (start, end) = match_bracket(state, head, true)
        .or_else(|| match_bracket(state, head, false))
        .or_else(|| {
            (head > 0)
                .then(|| match_bracket(state, head - 1, false))
                .flatten()
        })
        .or_else(|| {
            (head < len)
                .then(|| match_bracket(state, head + 1, true))
                .flatten()
        })?;
    let target = if start.start == head {
        end.end
    } else {
        end.start
    };
    Some(Transaction::select(Selection::cursor(target)))
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn state(text: &str, anchor: usize, head: usize) -> EditorState {
        let mut state = EditorState::new(text);
        state.selection = Selection::range(anchor, head);
        state
    }

    fn after(state: &EditorState, command: LineCommand) -> (String, usize, usize) {
        let mut next = state.clone();
        if let Some(tr) = run(command, state, 2) {
            next.apply(tr);
        }
        (
            next.doc.as_str().to_owned(),
            next.selection.anchor,
            next.selection.head,
        )
    }

    #[test]
    fn moves_and_copies_the_selected_lines() {
        let s = state("one\ntwo\nthree", 5, 5);
        assert_eq!(
            after(&s, LineCommand::Move { up: true }),
            ("two\none\nthree".into(), 1, 1)
        );
        assert_eq!(
            after(&s, LineCommand::Move { up: false }),
            ("one\nthree\ntwo".into(), 11, 11)
        );
        // The first line cannot move up, nor the last one down.
        assert!(run(LineCommand::Move { up: true }, &state("a\nb", 0, 0), 2).is_none());
        assert!(run(LineCommand::Move { up: false }, &state("a\nb", 2, 2), 2).is_none());
        // A selection ending at a line start leaves that line in place.
        let block = state("a\nb\nc\nd", 0, 4);
        assert_eq!(
            after(&block, LineCommand::Move { up: false }),
            ("c\na\nb\nd".into(), 2, 6)
        );

        assert_eq!(
            after(&s, LineCommand::Copy { up: false }),
            ("one\ntwo\ntwo\nthree".into(), 9, 9)
        );
        assert_eq!(
            after(&s, LineCommand::Copy { up: true }),
            ("one\ntwo\ntwo\nthree".into(), 5, 5)
        );
    }

    #[test]
    fn deletes_lines_and_keeps_the_column() {
        assert_eq!(
            after(&state("one\ntwo\nthree", 5, 5), LineCommand::Delete),
            ("one\nthree".into(), 5, 5)
        );
        assert_eq!(
            after(&state("one\ntwo", 6, 6), LineCommand::Delete),
            ("one".into(), 2, 2)
        );
        assert_eq!(
            after(&state("only", 2, 2), LineCommand::Delete),
            ("".into(), 0, 0)
        );
        assert_eq!(
            after(&state("a\nb\nc", 0, 3), LineCommand::Delete),
            ("c".into(), 1, 1)
        );
    }

    #[test]
    fn inserts_an_indented_blank_line_and_selects_lines() {
        assert_eq!(
            after(&state("  let x\nnext", 3, 3), LineCommand::InsertBlank),
            ("  let x\n  \nnext".into(), 10, 10)
        );
        assert_eq!(
            after(&state("one\ntwo\nthree", 5, 5), LineCommand::SelectLine),
            ("one\ntwo\nthree".into(), 4, 8)
        );
        assert_eq!(
            after(&state("one\ntwo", 1, 5), LineCommand::SelectLine),
            ("one\ntwo".into(), 0, 7)
        );
    }

    #[test]
    fn indents_and_outdents_whole_lines() {
        let s = state("a\n  b\n\nc", 0, 8);
        assert_eq!(
            after(&s, LineCommand::Indent { more: true }),
            ("  a\n    b\n\n  c".into(), 2, 14)
        );
        assert_eq!(
            after(&s, LineCommand::Indent { more: false }),
            ("a\nb\n\nc".into(), 0, 6)
        );
        // A selection ending at a line start leaves that line alone.
        let partial = state("a\nb", 0, 2);
        assert_eq!(
            after(&partial, LineCommand::Indent { more: true }).0,
            "  a\nb"
        );
        assert_eq!(
            after(&state("\tx", 2, 2), LineCommand::Indent { more: false }),
            ("x".into(), 1, 1)
        );
        assert!(run(LineCommand::Indent { more: false }, &state("x", 0, 0), 2).is_none());
    }

    #[test]
    fn jumps_to_the_matching_bracket() {
        let text = "f(a[1], {b})";
        // After `(`: to before `)`; after `)`: back to before `(`.
        assert_eq!(
            after(&state(text, 2, 2), LineCommand::MatchingBracket).2,
            11
        );
        assert_eq!(
            after(&state(text, 12, 12), LineCommand::MatchingBracket).2,
            1
        );
        // The bracket before the caret wins (`}` before `)`).
        assert_eq!(
            after(&state(text, 11, 11), LineCommand::MatchingBracket).2,
            8
        );
        // Before `(`: past `)`.
        assert_eq!(
            after(&state(text, 1, 1), LineCommand::MatchingBracket).2,
            12
        );
        assert!(run(LineCommand::MatchingBracket, &state("plain", 2, 2), 2).is_none());
        assert!(run(LineCommand::MatchingBracket, &state("(open", 1, 1), 2).is_none());
    }
}
