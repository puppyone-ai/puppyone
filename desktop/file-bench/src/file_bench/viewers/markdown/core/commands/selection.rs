//! Selection formatting (product
//! `core/interaction/selection-toolbar/selectionToolbarModel.ts`): where the
//! selection toolbar may format, the block type it shows, the inline formats
//! it marks active, and the block-type choice, which rewrites the selected
//! lines' prefixes in one transaction.
use super::{change, edit, plans_blocks};
use crate::file_bench::{
    engines::text::{
        change::{Assoc, Change, ChangeSet},
        selection::Selection,
        state::{EditorState, Transaction, UserEvent},
    },
    viewers::markdown::core::{
        plans::Plan,
        syntax::{Element, Kind, Span, Syntax, insert_boundaries::front_matter_end_line},
    },
};
use std::collections::BTreeSet;

/// A block-type choice, in the toolbar menu's order (`BLOCK_ACTIONS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockType {
    Paragraph,
    /// `1..=6`.
    Heading(u8),
    Quote,
    BulletList,
    OrderedList,
    TaskList,
}

impl BlockType {
    pub const ALL: [BlockType; 11] = [
        BlockType::Paragraph,
        BlockType::Heading(1),
        BlockType::Heading(2),
        BlockType::Heading(3),
        BlockType::Heading(4),
        BlockType::Heading(5),
        BlockType::Heading(6),
        BlockType::Quote,
        BlockType::BulletList,
        BlockType::OrderedList,
        BlockType::TaskList,
    ];

    /// The product's shortcut id, which also names its label.
    pub fn id(self) -> &'static str {
        match self {
            BlockType::Paragraph => "paragraph",
            BlockType::Heading(1) => "heading1",
            BlockType::Heading(2) => "heading2",
            BlockType::Heading(3) => "heading3",
            BlockType::Heading(4) => "heading4",
            BlockType::Heading(5) => "heading5",
            BlockType::Heading(_) => "heading6",
            BlockType::Quote => "quote",
            BlockType::BulletList => "bulletList",
            BlockType::OrderedList => "orderedList",
            BlockType::TaskList => "taskList",
        }
    }
}

/// `canFormatSelection`: one editable, non-empty selection over prose — not
/// in front matter and crossing no code, raw HTML, table or rendered block.
pub fn can_format(state: &EditorState, syntax: &Syntax, plans: &[Plan], read_only: bool) -> bool {
    let s = state.selection;
    if read_only || s.is_empty() {
        return false;
    }
    let (from, to) = (s.from(), s.to());
    let doc = &state.doc;
    if front_matter_end_line(doc).is_some_and(|line| from <= doc.line_range(line).end) {
        return false;
    }
    let crosses = |r: &Span| r.end > from && r.start < to;
    !(syntax.code_blocks.iter().any(crosses)
        || syntax.html_blocks.iter().any(crosses)
        || syntax.tables.iter().any(crosses)
        || plans_blocks(plans).any(|r| crosses(&r)))
}

/// `linePrefixEnd`: after the line's indentation and parser-owned block
/// markers (heading, list, task, quote); a literal `[x]` stays text.
pub fn line_prefix_end(state: &EditorState, syntax: &Syntax, line: usize) -> usize {
    let doc = &state.doc;
    let range = doc.line_range(line);
    let blank = |r: std::ops::Range<usize>| doc.slice_cow(r).trim().is_empty();
    let skip_space = |at: usize| {
        let rest = doc.slice_cow(at..range.end);
        at + (rest.len() - rest.trim_start_matches([' ', '\t']).len())
    };
    let mut markers: Vec<Span> = syntax
        .elements_in(range.clone())
        .filter(|e| e.kind.block_marker())
        .flat_map(|e| e.markers.iter().cloned())
        .filter(|m| m.start >= range.start && m.end <= range.end && m.start < m.end)
        .collect();
    // Items nested in a quote have no list element; their markers are the
    // list structure's.
    let first = syntax
        .items
        .partition_point(|i| i.marker_from < range.start);
    for item in syntax.items[first..]
        .iter()
        .take_while(|i| i.marker_from <= range.end)
    {
        markers.push(item.marker_from..item.marker_to);
        if let Some(task) = item.task.as_ref().filter(|t| t.line.start == range.start) {
            markers.push(task.checkbox.clone());
        }
    }
    markers.sort_by_key(|m| m.start);
    let mut end = skip_space(range.start);
    for m in markers {
        if m.start < end || !blank(end..m.start) {
            continue;
        }
        end = skip_space(m.end);
    }
    end
}

fn heading_at(syntax: &Syntax, at: usize) -> Option<&Element> {
    syntax
        .elements_in(at..at)
        .find(|e| e.kind == Kind::Heading && e.range.start <= at && at <= e.range.end)
}

/// `selectionBlockType`: the block the selection starts in.
pub fn block_type(state: &EditorState, syntax: &Syntax) -> BlockType {
    let from = state.selection.from();
    if let Some(heading) = heading_at(syntax, from) {
        return BlockType::Heading(heading.level.clamp(1, 6));
    }
    let doc = &state.doc;
    let text = doc.line_cow(doc.line_index(from));
    let rest = text.trim_start();
    let bullet = rest
        .strip_prefix(['-', '+', '*'])
        .filter(|r| r.starts_with([' ', '\t']));
    if let Some(item) = bullet {
        let item = item.trim_start();
        let task = item.len() > 3
            && item.starts_with('[')
            && matches!(item.as_bytes()[1], b' ' | b'x' | b'X')
            && item.as_bytes()[2] == b']'
            && item[3..].starts_with([' ', '\t']);
        return if task {
            BlockType::TaskList
        } else {
            BlockType::BulletList
        };
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0
        && rest[digits..].starts_with(['.', ')'])
        && rest[digits + 1..].starts_with([' ', '\t'])
    {
        return BlockType::OrderedList;
    }
    if rest.starts_with('>') {
        return BlockType::Quote;
    }
    BlockType::Paragraph
}

/// `canFormatInlineSelection`: inline delimiters cannot span blocks, so the
/// selection lies within one paragraph's or heading's text.
pub fn can_format_inline(state: &EditorState, syntax: &Syntax) -> bool {
    let s = state.selection;
    let (from, to) = (s.from(), s.to());
    let doc = &state.doc;
    let end = if let Some(heading) = heading_at(syntax, from) {
        heading
            .content
            .as_ref()
            .map_or(heading.range.end, |c| c.end)
    } else {
        let i = syntax.paragraphs.partition_point(|p| p.range.start <= from);
        match i.checked_sub(1).map(|i| &syntax.paragraphs[i]) {
            Some(p) if from <= p.range.end => p.range.end,
            _ => return false,
        }
    };
    let content_end = doc.clamp(end);
    let trimmed = doc.slice_cow(from.min(content_end)..content_end);
    let content_end = content_end - (trimmed.len() - trimmed.trim_end_matches('\n').len());
    from >= line_prefix_end(state, syntax, doc.line_index(from)) && to <= content_end
}

/// Whether `kind`'s format covers the whole selection
/// (`getInlineFormatCoverage(...).formats`).
pub fn format_active(state: &EditorState, syntax: &Syntax, kind: InlineFormat) -> bool {
    let s = state.selection;
    let (from, to) = (s.from(), s.to());
    syntax.elements_in(from..to).any(|e| {
        kind.matches(e)
            && e.content.as_ref().is_some_and(|c| c.start < c.end)
            && from >= e.range.start
            && to <= e.range.end
            && from < e.range.end
    })
}

/// The inline formats the toolbar marks active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineFormat {
    Strong,
    Emphasis,
    Underline,
    Strike,
    Code,
    Highlight,
}

impl InlineFormat {
    pub fn matches(self, e: &Element) -> bool {
        let html = |names: &[&str]| {
            e.kind == Kind::InlineHtml
                && e.markers.len() >= 2
                && e.html
                    .as_ref()
                    .is_some_and(|t| names.contains(&t.name.as_str()))
        };
        match self {
            InlineFormat::Strong => e.kind == Kind::Strong,
            InlineFormat::Emphasis => e.kind == Kind::Emphasis,
            InlineFormat::Underline => html(&["u"]),
            InlineFormat::Strike => e.kind == Kind::Strike,
            InlineFormat::Code => e.kind == Kind::InlineCode,
            InlineFormat::Highlight => e.kind == Kind::Highlight || html(&["mark"]),
        }
    }
}

/// `headingSuffixes`: a Setext heading loses its underline (its first line
/// takes the prefix instead) and an ATX heading its closing `#`s.
fn heading_suffixes(
    state: &EditorState,
    syntax: &Syntax,
    lines: &mut BTreeSet<usize>,
) -> Vec<Change> {
    let doc = &state.doc;
    let s = state.selection;
    let mut out = Vec::new();
    for heading in syntax.elements_in(s.from()..s.to()) {
        if heading.kind != Kind::Heading
            || heading.range.end <= s.from()
            || heading.range.start >= s.to()
        {
            continue;
        }
        let first = doc.line_index(heading.range.start);
        let last = doc.line_index(heading.range.end.saturating_sub(1).max(heading.range.start));
        if heading.line.is_none() && last > first {
            lines.remove(&last);
            lines.insert(first);
            let underline = doc.line_range(last);
            out.push(change(underline.start - 1..underline.end, ""));
        } else if heading.line.is_some() {
            // `heading_marks`: a closing `#` run after whitespace.
            let range = doc.line_range(first);
            let text = doc.line_cow(first);
            let body = text.trim_end();
            let closing = body.len() - body.trim_end_matches('#').len();
            let open = text.trim_start_matches(' ');
            let lead = text.len() - open.len() + open.bytes().take_while(|&b| b == b'#').count();
            let kept = body[..body.len() - closing].trim_end_matches([' ', '\t']);
            if closing > 0 && body.len() - closing > lead && kept.len() < body.len() - closing {
                let from = (range.start + kept.len()).max(line_prefix_end(state, syntax, first));
                out.push(change(from..range.end, ""));
            }
        }
    }
    out
}

/// `setBlockType`: every selected non-blank line takes `kind`'s prefix in
/// place of its block markers, as one transaction.
pub fn set_block_type(
    state: &EditorState,
    syntax: &Syntax,
    kind: BlockType,
) -> Option<Transaction> {
    let doc = &state.doc;
    let s = state.selection;
    let first = doc.line_index(s.from());
    let last = doc.line_index(s.to());
    let mut lines: BTreeSet<usize> = (first..=last)
        .filter(|&l| doc.line_range(l).start < s.to())
        .filter(|&l| !doc.line_cow(l).trim().is_empty())
        .collect();
    let suffixes = heading_suffixes(state, syntax, &mut lines);
    let mut changes: Vec<Change> = lines
        .iter()
        .enumerate()
        .map(|(index, &line)| {
            let range = doc.line_range(line);
            let text = doc.line_cow(line);
            let indent = &text[..text.len() - text.trim_start_matches(' ').len()];
            let marker = match kind {
                BlockType::Heading(level) => format!("{} ", "#".repeat(level as usize)),
                BlockType::BulletList => format!("{indent}- "),
                BlockType::OrderedList => format!("{indent}{}. ", index + 1),
                BlockType::TaskList => format!("{indent}- [ ] "),
                BlockType::Quote => format!("{indent}> "),
                BlockType::Paragraph => indent.to_owned(),
            };
            change(range.start..line_prefix_end(state, syntax, line), marker)
        })
        .collect();
    changes.extend(suffixes);
    let set = ChangeSet::new(changes.clone());
    let selection = Selection::range(
        set.map(s.anchor, Assoc::After),
        set.map(s.head, Assoc::After),
    );
    edit(changes, Some(selection), UserEvent::Command)
}
