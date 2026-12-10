//! Selection highlight colours (product
//! `core/interaction/selection-toolbar/selectionHighlight.ts`): a colour is
//! stored as portable inline HTML, `<mark style="background-color: …;
//! color: …">`, which the sanitized inline renderer already draws. Changing
//! or removing the colour of part of a highlight keeps the rest, and a mark
//! never crosses another format's boundary (it is split there), so the HTML
//! stays balanced.
use super::{
    edit,
    selection::{InlineFormat, can_format, can_format_inline},
};
use crate::file_bench::{
    engines::text::{
        change::{Assoc, Change, ChangeSet},
        selection::Selection,
        state::{EditorState, Transaction, UserEvent},
    },
    tokens::{HIGHLIGHT_COLORS, HIGHLIGHT_TEXT},
    viewers::markdown::core::{
        plans::Plan,
        syntax::{Element, Kind, Span, Syntax},
    },
};
use std::collections::BTreeMap;

/// One of the toolbar's highlight colours (`HIGHLIGHT_COLORS`), by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HighlightColor(pub usize);

impl HighlightColor {
    pub fn all() -> impl Iterator<Item = HighlightColor> {
        (0..HIGHLIGHT_COLORS.len()).map(HighlightColor)
    }
    /// `yellow`, `green`, … (also its label's id).
    pub fn id(self) -> &'static str {
        HIGHLIGHT_COLORS[self.0].0
    }
    pub fn hex(self) -> &'static str {
        HIGHLIGHT_COLORS[self.0].1
    }
    fn open_tag(self) -> String {
        format!(
            "<mark style=\"background-color: {}; color: {HIGHLIGHT_TEXT}\">",
            self.hex()
        )
    }
}

/// The highlight under the selection (`selectionHighlightColor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighlightState {
    /// One palette colour covers the whole selection.
    Color(HighlightColor),
    /// `==text==`, a plain `<mark>` or another colour covers it.
    Default,
    /// Several colours, or highlight over part of it only.
    Mixed,
}

fn is_highlight(e: &Element) -> bool {
    InlineFormat::Highlight.matches(e) && e.content.is_some()
}

/// Highlights overlapping the selection (`getInlineFormatCoverage`'s
/// `neighbors`).
fn neighbors<'a>(state: &EditorState, syntax: &'a Syntax) -> Vec<&'a Element> {
    let s = state.selection;
    let (from, to) = (s.from(), s.to());
    syntax
        .elements_in(from..to)
        .filter(|e| is_highlight(e) && from < e.range.end && to > e.range.start)
        .collect()
}

fn color_of(state: &EditorState, e: &Element) -> Option<HighlightColor> {
    if e.kind == Kind::Highlight {
        return None;
    }
    let content = e.content.as_ref().map_or(e.range.end, |c| c.start);
    let open = state.doc.slice_cow(e.range.start..content).to_lowercase();
    HighlightColor::all().find(|c| open.contains(c.hex()))
}

/// `selectionHighlightColor`: `None` without any highlight.
pub fn state(state: &EditorState, syntax: &Syntax) -> Option<HighlightState> {
    let formats = neighbors(state, syntax);
    let first = formats.first()?;
    let color = color_of(state, first);
    if formats.iter().any(|f| color_of(state, f) != color) {
        return Some(HighlightState::Mixed);
    }
    // Marks separated only by hidden format markers are one visible colour.
    let s = state.selection;
    let (from, to) = (s.from(), s.to());
    let mut ranges: Vec<Span> = formats.iter().filter_map(|f| f.content.clone()).collect();
    ranges.extend(
        syntax
            .elements_in(from..to)
            .flat_map(|e| e.markers.iter().cloned()),
    );
    ranges.sort_by_key(|r| r.start);
    let mut cursor = from;
    for range in ranges {
        if range.end <= cursor {
            continue;
        }
        if range.start > cursor {
            return Some(HighlightState::Mixed);
        }
        cursor = range.end;
        if cursor >= to {
            return Some(color.map_or(HighlightState::Default, HighlightState::Color));
        }
    }
    Some(HighlightState::Mixed)
}

/// `canHighlightSelection`: formattable prose, not part of inline code and
/// not cutting through a marker.
pub fn can_highlight(
    state: &EditorState,
    syntax: &Syntax,
    plans: &[Plan],
    read_only: bool,
) -> bool {
    if !can_format(state, syntax, plans, read_only) || !can_format_inline(state, syntax) {
        return false;
    }
    let s = state.selection;
    let (from, to) = (s.from(), s.to());
    !syntax.elements_in(from..to).any(|e| {
        if e.kind == Kind::InlineCode
            && e.range.end > from
            && e.range.start < to
            && (from > e.range.start || to < e.range.end)
        {
            return true;
        }
        e.markers
            .iter()
            .any(|m| (from > m.start && from < m.end) || (to > m.start && to < m.end))
    })
}

/// `applySelectionHighlight`: give the selection `color`, or remove its
/// highlight (`None`), as one transaction.
pub fn apply(
    state: &EditorState,
    syntax: &Syntax,
    plans: &[Plan],
    color: Option<HighlightColor>,
) -> Option<Transaction> {
    if !can_highlight(state, syntax, plans, false) {
        return None;
    }
    let doc = &state.doc;
    let s = state.selection;
    let (from, to) = (s.from(), s.to());
    let formats = neighbors(state, syntax);
    let mut markers: Vec<Span> = formats
        .iter()
        .flat_map(|f| f.markers.iter().cloned())
        .collect();
    markers.sort_by_key(|m| (m.start, m.end));
    markers.dedup();
    let removed = ChangeSet::new(
        markers
            .iter()
            .map(|m| super::change(m.clone(), ""))
            .collect(),
    );
    let after = |p: usize| removed.map(p, Assoc::After);
    let before = |p: usize| removed.map(p, Assoc::Before);
    let (start, end) = (after(from), before(to));
    if start >= end {
        return None;
    }
    let line_start = doc.line_range(doc.line_index(from)).start;
    let line_end = doc.line_range(doc.line_index(to)).end;
    let others: Vec<&Element> = syntax
        .elements_in(line_start..line_end)
        .filter(|e| e.range.start < line_end && e.range.end > line_start && !is_highlight(e))
        .collect();
    // Insertions in the coordinates after the markers' removal.
    let mut inserts: BTreeMap<usize, String> = BTreeMap::new();
    // Wrap `a..b`, split at every crossed format's markers; the length of
    // the opening tag placed at `a`.
    let wrap_range =
        |inserts: &mut BTreeMap<usize, String>, a: usize, b: usize, open: &str, close: &str| {
            let mut barriers: Vec<Span> = others
                .iter()
                .filter(|e| {
                    let (left, right) = (after(e.range.start), before(e.range.end));
                    (left < a && right < b)
                        || (left > a && right > b)
                        || (left == a && right > b)
                        || (left < a && right == b)
                })
                .flat_map(|e| e.markers.iter())
                .map(|m| a.max(after(m.start))..b.min(before(m.end)))
                .filter(|r| r.start < r.end)
                .collect();
            barriers.sort_by_key(|r| r.start);
            let mut first = 0;
            let mut wrap = |inserts: &mut BTreeMap<usize, String>, left: usize, right: usize| {
                if left >= right {
                    return;
                }
                inserts.entry(left).or_default().push_str(open);
                inserts.entry(right).or_default().push_str(close);
                if left == a {
                    first = open.len();
                }
            };
            let mut cursor = a;
            for barrier in barriers {
                wrap(inserts, cursor, barrier.start);
                cursor = cursor.max(barrier.end);
            }
            wrap(inserts, cursor, b);
            first
        };
    // The unselected sides of an existing highlight keep it, as HTML.
    for format in &formats {
        let Some(content) = format.content.clone() else {
            continue;
        };
        let (open, close) = if format.kind == Kind::Highlight {
            ("<mark>".to_owned(), "</mark>".to_owned())
        } else {
            (
                doc.slice_cow(format.range.start..content.start)
                    .into_owned(),
                doc.slice_cow(content.end..format.range.end).into_owned(),
            )
        };
        let (a, b) = (after(content.start), before(content.end));
        if a < start {
            wrap_range(&mut inserts, a, start, &open, &close);
        }
        if b > end {
            wrap_range(&mut inserts, end, b, &open, &close);
        }
    }
    let before_start = inserts.get(&start).map_or(0, String::len);
    let at_end = inserts.remove(&end).unwrap_or_default();
    let first_open = match color {
        Some(color) => wrap_range(&mut inserts, start, end, &color.open_tag(), "</mark>"),
        None => 0,
    };
    inserts.entry(end).or_default().push_str(&at_end);
    // Back to the original coordinates: an insertion lands after the
    // removed markers at its position.
    let original = |p: usize| {
        let mut o = p;
        for m in &markers {
            if m.start <= o {
                o += m.len();
            } else {
                break;
            }
        }
        o
    };
    let inserted_before =
        |p: usize| -> usize { inserts.range(..p).map(|(_, text)| text.len()).sum() };
    let selection_start = start + inserted_before(start) + before_start + first_open;
    let selection_end = end + inserted_before(end);
    let mut changes: Vec<Change> = markers
        .iter()
        .map(|m| super::change(m.clone(), ""))
        .collect();
    changes.extend(
        inserts
            .iter()
            .filter(|(_, text)| !text.is_empty())
            .map(|(&at, text)| super::change(original(at)..original(at), text.clone())),
    );
    let selection = if s.anchor > s.head {
        Selection::range(selection_end, selection_start)
    } else {
        Selection::range(selection_start, selection_end)
    };
    edit(changes, Some(selection), UserEvent::Command)
}
