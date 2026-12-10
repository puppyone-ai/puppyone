//! A document's outgoing links and its heading outline, read from the same
//! `Syntax` the editor shows: links inside code fences, inline code, math
//! or HTML comments are not elements, so they are not links here either.
//! The workspace backlink index (`navigation::backlinks`) and `[[`
//! completion read documents through this port.
use super::interaction::link_target;
use crate::file_bench::{
    engines::text::buffer::Buffer,
    viewers::markdown::core::syntax::{Kind, Syntax},
};
use std::ops::Range;

/// One link as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingLink {
    /// The authored target (`link_target`): a wiki target, an href.
    pub target: String,
    pub wiki: bool,
    /// The whole link's source range.
    pub range: Range<usize>,
    /// Its visible text's source range.
    pub label: Range<usize>,
    /// The 0-based source line the link starts on.
    pub line: usize,
}

/// One heading of the outline, in document order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineHeading {
    pub level: u8,
    /// The heading's text as written (trailing `#`s and spaces removed).
    pub text: String,
    /// Where the heading's text starts.
    pub offset: usize,
}

/// Every link of `doc` navigation could follow: wiki links, inline and
/// reference links, autolinks and inline HTML anchors.
pub fn outgoing_links(doc: &Buffer, syntax: &Syntax) -> Vec<OutgoingLink> {
    syntax
        .elements
        .iter()
        .filter(|e| {
            matches!(e.kind, Kind::Link | Kind::WikiLink)
                || e.kind == Kind::InlineHtml && e.href.is_some()
        })
        .filter_map(|element| {
            let (target, wiki) = link_target(doc, element)?;
            let target = target.trim();
            (!target.is_empty()).then(|| OutgoingLink {
                target: target.to_owned(),
                wiki,
                range: element.range.clone(),
                label: element.content.clone().unwrap_or(element.range.clone()),
                line: doc.line_index(element.range.start),
            })
        })
        .collect()
}

/// The document's headings (ATX and Setext; none inside code fences).
pub fn outline_headings(doc: &Buffer, syntax: &Syntax) -> Vec<OutlineHeading> {
    syntax
        .elements
        .iter()
        .filter(|e| e.kind == Kind::Heading)
        .filter_map(|e| {
            let content = doc.clamp_range(e.content.clone()?);
            let raw = doc.slice_cow(content.clone());
            let stripped = raw.trim_end().trim_end_matches('#');
            // `## Title ##`: the closing run needs a space before it.
            let stripped = if stripped.len() < raw.trim_end().len()
                && !stripped.ends_with([' ', '\t'])
                && !stripped.is_empty()
            {
                raw.trim_end()
            } else {
                stripped
            };
            let leading = stripped.len() - stripped.trim_start().len();
            let text = stripped.trim();
            (!text.is_empty()).then(|| OutlineHeading {
                level: e.level,
                text: text.to_owned(),
                offset: content.start + leading,
            })
        })
        .collect()
}
