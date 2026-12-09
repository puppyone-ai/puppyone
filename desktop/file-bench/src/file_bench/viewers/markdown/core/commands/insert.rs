//! Source-safe insertion commands (product
//! `core/commands/markdownInsertCommands.ts`): code, math, table and rule
//! blocks keep blank-line separation from their neighbours; footnotes and
//! reference links append their definition at the document end; clearing
//! formatting removes only the selected formats. Every command is one
//! transaction and refuses to write structural markup into code, raw HTML,
//! a rendered block or front matter, where it would become literal text.
use super::{Cx, change, edit};
use crate::file_bench::{
    engines::text::{
        change::{Assoc, Change, ChangeSet},
        selection::Selection,
        state::{EditorState, Transaction, UserEvent},
    },
    viewers::markdown::core::syntax::{
        Kind, Span,
        insert_boundaries::{InsertBoundaries, front_matter_end_line},
    },
};
use std::ops::Range;

/// The table a shortcut inserts: the product dialog's default shape (three
/// rows including the header, two columns).
pub const DEFAULT_TABLE_ROWS: usize = 3;
pub const DEFAULT_TABLE_COLUMNS: usize = 2;

/// Blocks a structural insertion must not split: code, raw HTML and every
/// rendered block (math, tables, diagrams, …).
fn protected_blocks<'a>(cx: &'a Cx) -> impl Iterator<Item = Range<usize>> + 'a {
    cx.syntax
        .code_blocks
        .iter()
        .chain(cx.syntax.html_blocks.iter())
        .cloned()
        .chain(
            cx.plans
                .iter()
                .filter(|p| p.embed().is_some())
                .map(|p| p.source.clone()),
        )
}

/// `canInsertAtSelection`.
fn can_insert_at_selection(cx: &Cx) -> bool {
    let doc = &cx.state.doc;
    let s = cx.state.selection;
    let (from, to) = (s.from(), s.to());
    if front_matter_end_line(doc).is_some_and(|line| from <= doc.line_range(line).end) {
        return false;
    }
    for position in [from, from.max(to.saturating_sub(1))] {
        for block in protected_blocks(cx) {
            if !(block.start <= position && position < block.end) {
                continue;
            }
            if !s.is_empty() && from <= block.start && to >= block.end {
                continue;
            }
            if s.is_empty() && from == block.start {
                continue;
            }
            return false;
        }
    }
    true
}

/// `paragraphPadding`: what keeps an inserted block a paragraph apart from
/// the text on `edge` (up to two characters next to it).
fn paragraph_padding(edge: &str, before: bool) -> &'static str {
    if edge.is_empty() {
        return "";
    }
    let (boundary, newline) = if before {
        (edge.ends_with("\n\n"), edge.ends_with('\n'))
    } else {
        (edge.starts_with("\n\n"), edge.starts_with('\n'))
    };
    match (boundary, newline) {
        (true, _) => "",
        (false, true) => "\n",
        (false, false) => "\n\n",
    }
}

fn edge_before(state: &EditorState, at: usize) -> String {
    let doc = &state.doc;
    doc.slice_cow(doc.clamp(at.saturating_sub(2))..at)
        .into_owned()
}

fn edge_after(state: &EditorState, at: usize) -> String {
    let doc = &state.doc;
    doc.slice_cow(at..doc.clamp(at + 2)).into_owned()
}

/// `insertBlock`: replace the selection with `source`, padded into its own
/// paragraph, the caret `caret` bytes into it.
fn insert_block(cx: &Cx, source: &str, caret: usize) -> Option<Transaction> {
    if !can_insert_at_selection(cx) {
        return None;
    }
    let s = cx.state.selection;
    let (from, to) = (s.from(), s.to());
    let prefix = paragraph_padding(&edge_before(cx.state, from), true);
    let suffix = paragraph_padding(&edge_after(cx.state, to), false);
    edit(
        vec![change(from..to, format!("{prefix}{source}{suffix}"))],
        Some(Selection::cursor(from + prefix.len() + caret)),
        UserEvent::Command,
    )
}

fn selected_text(state: &EditorState) -> String {
    state.doc.slice_cow(state.selection.as_range()).into_owned()
}

/// `insertMarkdownCodeBlock`: the fence outlasts any backtick run inside.
pub fn code_block(cx: &Cx) -> Option<Transaction> {
    let content = selected_text(cx.state);
    let mut longest = 0;
    let mut run = 0;
    for c in content.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat((longest + 1).max(3));
    insert_block(cx, &format!("{fence}\n{content}\n{fence}"), fence.len() + 1)
}

/// `insertMarkdownMathBlock`: a selection holding its own `$$` line would
/// close the block early, so it is refused.
pub fn math_block(cx: &Cx) -> Option<Transaction> {
    let content = selected_text(cx.state);
    if content.lines().any(|line| line.trim() == "$$") {
        return None;
    }
    insert_block(cx, &format!("$$\n{content}\n$$"), 3)
}

/// `insertMarkdownTable`: the selection (escaped) becomes the first header
/// cell; the caret lands in it.
pub fn table(cx: &Cx, rows: usize, columns: usize) -> Option<Transaction> {
    if !(1..=50).contains(&rows) || !(1..=20).contains(&columns) || rows * columns > 500 {
        return None;
    }
    let selected = selected_text(cx.state)
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('\n', "<br>");
    let row = |cells: Vec<&str>| format!("| {} |", cells.join(" | "));
    let mut header = vec![""; columns];
    header[0] = &selected;
    let mut lines = vec![row(header), row(vec!["---"; columns])];
    lines.extend((1..rows).map(|_| row(vec![""; columns])));
    insert_block(cx, &lines.join("\n"), 2)
}

/// `insertMarkdownRule`.
pub fn rule(cx: &Cx) -> Option<Transaction> {
    insert_block(cx, "---", 3)
}

/// `insertReference`: `marker` replaces the selection and `definition`
/// goes to the document end, the caret `caret` bytes into it.
fn insert_reference(cx: &Cx, marker: &str, definition: &str, caret: usize) -> Option<Transaction> {
    if !can_insert_at_selection(cx) {
        return None;
    }
    let doc = &cx.state.doc;
    if !InsertBoundaries::of(doc, cx.syntax, 0).end_allowed {
        return None;
    }
    let s = cx.state.selection;
    let (from, to, end) = (s.from(), s.to(), doc.len());
    let separator = if to == end {
        "\n\n"
    } else {
        paragraph_padding(&edge_before(cx.state, end), true)
    };
    let tail = format!("{separator}{definition}");
    let changes = if to == end {
        vec![change(from..to, format!("{marker}{tail}"))]
    } else {
        vec![change(from..to, marker), change(end..end, tail.clone())]
    };
    let new_len = end - (to - from) + marker.len() + tail.len();
    edit(
        changes,
        Some(Selection::cursor(new_len - definition.len() + caret)),
        UserEvent::Command,
    )
}

fn first_free_id(text: &str, label: impl Fn(usize) -> String) -> usize {
    (1..).find(|&id| !text.contains(&label(id))).unwrap_or(1)
}

/// `insertMarkdownFootnote`: the next unused `[^n]`; the selection moves
/// into its note.
pub fn footnote(cx: &Cx) -> Option<Transaction> {
    let id = first_free_id(cx.state.doc.as_str(), |id| format!("[^{id}]"));
    let content = selected_text(cx.state).replace('\n', "\n    ");
    let prefix = format!("[^{id}]: ");
    insert_reference(
        cx,
        &format!("[^{id}]"),
        &format!("{prefix}{content}"),
        prefix.len(),
    )
}

/// `insertMarkdownReferenceLink`: `[selection][link-n]` with its definition
/// waiting for the URL.
pub fn reference_link(cx: &Cx) -> Option<Transaction> {
    let text = cx.state.doc.as_str().to_lowercase();
    let id = first_free_id(&text, |id| format!("[link-{id}]"));
    let mut label = String::new();
    for c in selected_text(cx.state).chars() {
        match c {
            '\\' | '[' | ']' => {
                label.push('\\');
                label.push(c);
            }
            '\n' => label.push(' '),
            c => label.push(c),
        }
    }
    let definition = format!("[link-{id}]: ");
    insert_reference(
        cx,
        &format!("[{label}][link-{id}]"),
        &definition,
        definition.len(),
    )
}

/// The HTML tag a partially cleared Markdown format is rewritten to.
fn html_tag(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Strong => Some("strong"),
        Kind::Emphasis => Some("em"),
        Kind::Strike => Some("del"),
        Kind::Highlight => Some("mark"),
        Kind::InlineCode => Some("code"),
        _ => None,
    }
}

/// Backslash-escape ASCII punctuation so text leaving inline code stays
/// literal.
fn escape_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `clearMarkdownFormatting`: remove the formats the selection (or the
/// caret's format) covers. A format the selection covers only in part keeps
/// its unselected sides, rewritten as HTML so they close and reopen around
/// the cleared text; code that loses its backticks is escaped.
pub fn clear_formatting(cx: &Cx) -> Option<Transaction> {
    let state = cx.state;
    let doc = &state.doc;
    let s = state.selection;
    let (sel_from, sel_to) = (s.from(), s.to());
    let mut removals: Vec<Span> = Vec::new();
    let mut changes: Vec<Change> = Vec::new();
    let mut boundaries: Vec<(usize, String, isize)> = Vec::new();
    let window = sel_from.saturating_sub(1)..(sel_to + 1).min(doc.len());
    for element in cx.syntax.elements_in(window) {
        let format = html_tag(element.kind).is_some()
            || (element.kind == Kind::InlineHtml
                && element.html.as_ref().is_some_and(|tag| {
                    ["u", "strong", "em", "s", "del", "mark", "code"].contains(&tag.name.as_str())
                }));
        let Some(content) = element.content.clone() else {
            continue;
        };
        if !format || element.markers.len() < 2 {
            continue;
        }
        let (from, to) = if s.is_empty() {
            (content.start, content.end)
        } else {
            (sel_from.max(content.start), sel_to.min(content.end))
        };
        if from >= to || (s.is_empty() && (sel_from < content.start || sel_from > content.end)) {
            continue;
        }
        let opening = element.markers[0].clone();
        let closing = element.markers[element.markers.len() - 1].clone();
        let partial = from > content.start || to < content.end;
        let tag = html_tag(element.kind).filter(|_| partial);
        let open_text = tag.map_or_else(
            || doc.slice_cow(opening.clone()).into_owned(),
            |t| format!("<{t}>"),
        );
        let close_text = tag.map_or_else(
            || doc.slice_cow(closing.clone()).into_owned(),
            |t| format!("</{t}>"),
        );
        let order = element.range.start as isize;
        if from == content.start {
            removals.push(opening);
        } else {
            changes.push(change(opening, open_text.clone()));
            boundaries.push((from, close_text.clone(), -order));
        }
        if to == content.end {
            removals.push(closing);
        } else {
            changes.push(change(closing, close_text));
            boundaries.push((to, open_text, order));
        }
        if element.kind == Kind::InlineCode {
            let segments = if partial {
                vec![content.start..from, from..to, to..content.end]
            } else {
                vec![from..to]
            };
            for segment in segments.into_iter().filter(|r| !r.is_empty()) {
                let escaped = escape_literal(&doc.slice_cow(segment.clone()));
                changes.push(change(segment, escaped));
            }
        }
    }
    if removals.is_empty() && changes.is_empty() && boundaries.is_empty() {
        return None;
    }
    removals.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Span> = Vec::new();
    for marker in removals {
        match merged.last_mut() {
            Some(previous) if marker.start <= previous.end => {
                previous.end = previous.end.max(marker.end)
            }
            _ => merged.push(marker),
        }
    }
    changes.extend(merged.into_iter().map(|r| change(r, "")));
    boundaries.sort_by_key(|(_, _, order)| *order);
    let mut insertions: Vec<(usize, String)> = Vec::new();
    for (at, text, _) in boundaries {
        match insertions.iter_mut().find(|(p, _)| *p == at) {
            Some((_, existing)) => existing.push_str(&text),
            None => insertions.push((at, text)),
        }
    }
    changes.extend(
        insertions
            .into_iter()
            .map(|(at, text)| change(at..at, text)),
    );
    let changes = ChangeSet::new(changes);
    let (a, b) = (
        changes.map(sel_from, Assoc::After),
        changes.map(sel_to, Assoc::Before),
    );
    let selection = if s.is_empty() || a >= b {
        Selection::cursor(changes.map(s.head, Assoc::After))
    } else {
        Selection::range(a, b)
    };
    Some(Transaction::edit(
        changes,
        Some(selection),
        UserEvent::Command,
    ))
}
