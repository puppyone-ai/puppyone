//! Semantic block boundaries (product `core/presentation/markdownBlockRhythm.ts`).
//! Supports both full-document `block_rhythm` and bounded `block_rhythm_in_lines`
//! so incremental edits and 1-line Reveal Layer patches compute rhythm in
//! `O(|window|)` without allocating `doc.line_count()` entries or flattening
//! `doc.flat` (`TA-01`, `TA-11`, `TA-13`).
use super::super::syntax::{BlockKind, Syntax};
use super::classes::Class;
use crate::file_bench::engines::text::buffer::Buffer;
use std::ops::Range;

/// The list facts a list line projects (`MarkdownLineRhythm.list`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListRhythm {
    pub depth: usize,
    /// Visible marker (`•` or the source number); empty on continuation lines.
    pub marker: String,
    /// Widest ordered marker of this item's list (0 for bullets).
    pub columns: usize,
    /// The same for each ancestor item's list, outermost first.
    pub parent_columns: Vec<usize>,
    /// End of the hidden source prefix.
    pub prefix_to: usize,
    /// End of the indentation before the literal marker.
    pub source_indent_to: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineRhythm {
    pub classes: Class,
    pub list: Option<ListRhythm>,
}

/// Compute `LineRhythm` only for `line_window` (`out.len() == line_window.len()`,
/// indexed by `line - line_window.start`), scanning only paragraphs/lists/items
/// intersecting `line_window` via binary search!
pub fn block_rhythm_in_lines(
    doc: &Buffer,
    syntax: &Syntax,
    line_window: Range<usize>,
    source_line: Option<usize>,
) -> Vec<LineRhythm> {
    let total = doc.line_count();
    let w_start = line_window.start.min(total);
    let w_end = line_window.end.min(total).max(w_start);
    let mut lines = vec![LineRhythm::default(); w_end - w_start];
    if lines.is_empty() {
        return lines;
    }

    let byte_start = doc.line_range(w_start).start;
    let byte_end = doc.line_range(w_end - 1).end;
    let line_of = |offset: usize| doc.line_index(offset);
    let set_class = |lines: &mut [LineRhythm], line: usize, cls: Class| {
        if line >= w_start && line < w_end {
            lines[line - w_start].classes |= cls;
        }
    };

    // 1. Paragraph boundaries intersecting `[byte_start..=byte_end]`.
    let p_first = syntax
        .paragraphs
        .partition_point(|p| p.range.end < byte_start);
    let p_last = syntax
        .paragraphs
        .partition_point(|p| p.range.start <= byte_end)
        .max(p_first);
    for p in &syntax.paragraphs[p_first..p_last] {
        if p.task {
            continue;
        }
        let Some(item) = p.item else {
            set_class(&mut lines, line_of(p.range.start), Class::PARAGRAPH_START);
            set_class(&mut lines, line_of(p.range.end), Class::PARAGRAPH_END);
            continue;
        };
        if p.item_quoted {
            continue;
        }
        let direct: Vec<usize> = syntax.items[item]
            .blocks
            .iter()
            .filter(|b| b.0 == BlockKind::Paragraph)
            .map(|b| b.1.start)
            .collect();
        if direct.first() != Some(&p.range.start) {
            set_class(&mut lines, line_of(p.range.start), Class::PARAGRAPH_START);
        }
        if direct.last() != Some(&p.range.start) {
            set_class(&mut lines, line_of(p.range.end), Class::PARAGRAPH_END);
        }
    }

    // 2. Top-level lists intersecting `[byte_start..=byte_end]` in O(log N + |window|).
    // Top-level non-quoted lists are strictly disjoint, so the only one that can
    // start before `byte_start` and still reach `byte_start` is the root ancestor
    // list of the last item starting before `byte_start`.
    let i_at = syntax.items.partition_point(|i| i.range.start < byte_start);
    let i_last = syntax
        .items
        .partition_point(|i| i.range.start <= byte_end)
        .max(i_at);
    let l_at = syntax.lists.partition_point(|l| l.range.start < byte_start);
    let l_last = syntax
        .lists
        .partition_point(|l| l.range.start <= byte_end)
        .max(l_at);
    if i_at > 0 {
        let cand = i_at - 1;
        let root = syntax.items[cand].parents.first().copied().unwrap_or(cand);
        let root_list = syntax.items[root].list;
        if root_list < l_at {
            let list = &syntax.lists[root_list];
            if list.parent.is_none() && !list.quoted && list.range.end >= byte_start {
                set_class(&mut lines, line_of(list.range.start), Class::LIST_START);
                set_class(&mut lines, line_of(list.range.end), Class::LIST_END);
            }
        }
    }
    for list in &syntax.lists[l_at..l_last] {
        if list.parent.is_none() && !list.quoted {
            set_class(&mut lines, line_of(list.range.start), Class::LIST_START);
            set_class(&mut lines, line_of(list.range.end), Class::LIST_END);
        }
    }

    // 3. Items in tree (pre-)order intersecting `[byte_start..=byte_end]` in
    // O(log N + depth + |window|). Because list items form a proper nesting
    // tree, the only items starting before `byte_start` whose range can reach
    // `byte_start` are `items[i_at - 1]` and its `parents` (already in
    // outermost-first pre-order).
    let mut active_indices: Vec<usize> = Vec::with_capacity(8);
    if i_at > 0 {
        let cand = i_at - 1;
        for &p in &syntax.items[cand].parents {
            if syntax.items[p].range.end >= byte_start {
                active_indices.push(p);
            }
        }
        if syntax.items[cand].range.end >= byte_start {
            active_indices.push(cand);
        }
    }
    let active_items = active_indices
        .into_iter()
        .map(|idx| &syntax.items[idx])
        .chain(syntax.items[i_at..i_last].iter());
    for item in active_items.filter(|i| !i.quoted) {
        let item_start_line = line_of(item.range.start);
        let item_end_line = line_of(item.range.end);
        set_class(&mut lines, item_start_line, Class::LIST_ITEM_START);
        set_class(&mut lines, item_end_line, Class::LIST_ITEM_END);
        if item_end_line < w_start || item_start_line >= w_end {
            continue;
        }
        let list = &syntax.lists[item.list];
        let columns = if list.ordered { list.columns } else { 0 };
        let parent_columns: Vec<usize> = item
            .parents
            .iter()
            .map(|&p| {
                let l = &syntax.lists[syntax.items[p].list];
                if l.ordered { l.columns } else { 0 }
            })
            .collect();
        let depth = parent_columns.len();
        let marker_line = item_start_line;
        let mut spans = vec![(marker_line, marker_line)];
        spans.extend(
            item.blocks
                .iter()
                .map(|b| (line_of(b.1.start), line_of(b.1.end))),
        );
        for (first, last) in spans {
            let clamped_first = first.max(w_start);
            let clamped_last = last.min(total.saturating_sub(1)).min(w_end - 1);
            if clamped_first > clamped_last {
                continue;
            }
            for line in clamped_first..=clamped_last {
                let rhythm = &mut lines[line - w_start];
                if Some(line) == source_line && rhythm.list.is_some() {
                    continue;
                }
                let start = line == marker_line;
                let mut classes = Class::LIST_LINE;
                if list.ordered {
                    classes |= Class::ORDERED_LIST_LINE;
                }
                if depth > 0 {
                    classes |= Class::NESTED_LIST_LINE;
                }
                if !start {
                    classes |= Class::LIST_CONTINUATION;
                }
                if let Some(task) = &item.task {
                    classes |= Class::TASK_LINE;
                    if task.checked {
                        classes |= Class::TASK_CHECKED;
                    }
                }
                let range = doc.line_range(line);
                let line_text = doc.line_cow(line);
                let indent = line_text
                    .bytes()
                    .take_while(|b| *b == b' ' || *b == b'\t')
                    .count();
                let source_indent_to = if start {
                    item.marker_from
                } else {
                    range.start + indent
                };
                let marker = if item.marker.starts_with(|c: char| c.is_ascii_digit()) {
                    item.marker.clone()
                } else {
                    "•".to_owned()
                };
                rhythm.classes |= classes;
                rhythm.list = Some(ListRhythm {
                    depth,
                    marker: if start { marker } else { String::new() },
                    columns,
                    parent_columns: parent_columns.clone(),
                    prefix_to: if start {
                        item.content_from
                    } else {
                        source_indent_to
                    },
                    source_indent_to,
                });
            }
        }
    }
    lines
}

/// Rhythm of every source line. `source_line` is the line kept as source
/// while its block prefix is typed (`composingBlockLine`).
pub fn block_rhythm(doc: &Buffer, syntax: &Syntax, source_line: Option<usize>) -> Vec<LineRhythm> {
    block_rhythm_in_lines(doc, syntax, 0..doc.line_count(), source_line)
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/core/presentation/rhythm.rs"]
mod unit_tests;
