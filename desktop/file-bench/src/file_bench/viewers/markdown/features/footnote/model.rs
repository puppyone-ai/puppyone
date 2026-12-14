//! Footnote definition/reference pairing and first-reference numbering
//! (product `features/footnote/footnoteModel.ts`).
use super::syntax::{footnote_marker, is_escaped};
use crate::file_bench::{
    viewers::markdown::core::syntax::{Element, Kind, Span, Syntax},
    engines::text::buffer::Buffer,
};
use std::{collections::HashMap, ops::Range};

/// Collect footnote definition (`[^id]:`) and reference (`[^id]`) elements
/// inside `window`, numbered by order of first reference.
pub fn collect_footnotes_in_range(
    doc: &Buffer,
    syntax: &Syntax,
    window: Range<usize>,
    out: &mut Vec<Element>,
) {
    let mut starts: Vec<usize> = syntax
        .paragraphs
        .iter()
        .map(|p| p.range.start)
        .chain(syntax.note_definitions.iter().copied())
        .filter(|&at| window.start <= at && at < window.end)
        .collect();
    starts.sort_unstable();
    starts.dedup();
    let mut definitions: Vec<(String, Span)> = Vec::new();
    for at in starts {
        let probe = doc.slice_cow(at..doc.len().min(at + 256));
        if let Some(len) = footnote_marker(&probe, 0)
            && probe.get(len + 3..).is_some_and(|r| r.starts_with(':'))
        {
            let id = probe[2..2 + len].to_owned();
            if !definitions.iter().any(|(d, _)| *d == id) {
                definitions.push((id, at..at + len + 4));
            }
        }
    }
    if definitions.is_empty() {
        return;
    }

    let code: Vec<Span> = syntax
        .elements
        .iter()
        .filter(|e| e.kind == Kind::InlineCode)
        .map(|e| e.range.clone())
        .collect();
    let ranges = syntax.inline_ranges_in(doc, window);
    let mut references: Vec<(String, Span)> = Vec::new();
    for region in ranges {
        let base = region.start;
        let source_cow = doc.slice_cow(region);
        let source = source_cow.as_ref();
        let bytes = source.as_bytes();
        if !source.contains("[^") {
            continue;
        }
        let mut i = 0;
        while let Some(found) = source[i..].find("[^") {
            let at = i + found;
            i = at + 2;
            let Some(len) = footnote_marker(source, at) else {
                continue;
            };
            let range = base + at..base + at + len + 3;
            let linked = matches!(bytes.get(at + len + 3), Some(b'(' | b'['));
            if is_escaped(bytes, at)
                || linked
                || code
                    .iter()
                    .any(|c| c.start < range.end && range.start < c.end)
            {
                continue;
            }
            references.push((source[at + 2..at + 2 + len].to_owned(), range));
            i = at + len + 3;
        }
    }

    let defined = |id: &str| definitions.iter().find(|(d, _)| d == id).map(|(_, r)| r);
    let mut numbers: HashMap<String, usize> = HashMap::new();
    for (id, range) in &references {
        if defined(id).is_none_or(|d| d.start == range.start) || numbers.contains_key(id) {
            continue;
        }
        numbers.insert(id.clone(), numbers.len() + 1);
    }
    for (id, range) in &definitions {
        let mut e = Element::new(Kind::FootnoteDefinition, range.clone(), vec![], None);
        e.text = Some(numbers.get(id).map_or_else(|| id.clone(), usize::to_string));
        e.href = Some(id.clone());
        out.push(e);
    }
    for (id, range) in references {
        let Some(&n) = numbers.get(&id) else {
            continue;
        };
        if defined(&id).is_some_and(|d| d.start == range.start) {
            continue;
        }
        let mut e = Element::new(Kind::FootnoteReference, range, vec![], None);
        e.text = Some(n.to_string());
        e.href = Some(id);
        out.push(e);
    }
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/features/footnote/model.rs"]
mod unit_tests;
