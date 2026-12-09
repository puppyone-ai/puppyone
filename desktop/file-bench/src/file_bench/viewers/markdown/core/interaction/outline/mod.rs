//! Document heading outline (product
//! `core/interaction/markdownHeadingOutline.ts`
//! `collectMarkdownHeadingOutlineEntries`): the headings a reader navigates
//! by, derived from the parsed [`Syntax`] rather than a second line scan, so
//! `#` lines in code fences are never headings and Setext headings resolve
//! exactly as the editor renders them. Front matter at the top of the
//! document is metadata, not a heading.
//!
//! Pure and `gpui`-free (`R10`); the rail and its popover are the optional
//! `addons::heading_outline` add-on, whose geometry lives in [`rail`].
pub mod rail;

use crate::file_bench::{
    engines::text::buffer::Buffer,
    viewers::markdown::core::syntax::{Element, Kind, Span, Syntax},
};
use std::{cell::Cell, rc::Rc};

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(true) };
}

/// Settings → Experimental → Markdown heading outline
/// (`enableMarkdownHeadingOutline`, on by default). The preference is
/// applied and the rail drawn on the UI thread, so the switch is that
/// thread's.
pub fn set_enabled(enabled: bool) {
    ENABLED.with(|cell| cell.set(enabled));
}

pub fn enabled() -> bool {
    ENABLED.with(Cell::get)
}

/// One heading in the outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineHeading {
    /// Where the heading's text starts (the line start of a Setext heading).
    pub from: usize,
    pub level: u8,
    /// What a reader sees: inline Markdown reduced to its visible text,
    /// whitespace collapsed. Empty for an empty heading (`#`); the view
    /// shows its localized "Untitled".
    pub title: String,
}

/// The outline of one document revision.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outline {
    pub revision: u64,
    pub headings: Vec<OutlineHeading>,
}

/// The pipeline's outline of the document at a revision, read from its
/// cached parse (`None` until the revision is parsed). Called per frame:
/// it must not parse.
pub type OutlineProvider = Rc<dyn Fn(&Buffer, u64) -> Option<Rc<Outline>>>;

impl Outline {
    /// The outline of a fully parsed document.
    pub fn of(doc: &Buffer, syntax: &Syntax, revision: u64) -> Self {
        let mut headings = Vec::new();
        collect(doc, syntax, 0, &mut headings);
        Self { revision, headings }
    }
}

/// `getMarkdownBodyStart`: the end of a `---` front matter block at the very
/// top (`0` without one).
pub fn body_start(doc: &Buffer) -> usize {
    if doc.line_count() < 2 || doc.line_cow(0).trim_end() != "---" {
        return 0;
    }
    (1..doc.line_count().min(256))
        .find(|&l| doc.line_cow(l).trim_end() == "---")
        .map_or(0, |l| doc.line_range(l).end)
}

fn shifted(span: &Span, shift: isize) -> Span {
    let at = |v: usize| (v as isize + shift).max(0) as usize;
    at(span.start)..at(span.end)
}

/// Append the headings of `syntax` to `out`. `shift` moves every span of a
/// detached deferred tail (`DeferredTail::byte_delta`) onto the current
/// document without materializing it.
pub fn collect(doc: &Buffer, syntax: &Syntax, shift: isize, out: &mut Vec<OutlineHeading>) {
    let body = body_start(doc);
    for element in &syntax.elements {
        if element.kind != Kind::Heading {
            continue;
        }
        let range = shifted(&element.range, shift);
        if range.start < body {
            continue;
        }
        let Some(content) = element.content.as_ref().map(|c| shifted(c, shift)) else {
            continue;
        };
        let content = doc.clamp_range(content);
        let content = without_closing_sequence(doc, content);
        let title = visible_text(doc, syntax, shift, &content);
        let setext = element.line.is_none();
        out.push(OutlineHeading {
            from: if setext {
                doc.clamp(range.start)
            } else {
                content.start
            },
            level: element.level.clamp(1, 6),
            title,
        });
    }
}

/// An ATX heading's optional closing `#` sequence is not its text.
fn without_closing_sequence(doc: &Buffer, content: Span) -> Span {
    let raw = doc.slice_cow(content.clone());
    let trimmed = raw.trim_end_matches([' ', '\t']);
    let hashes = trimmed.trim_end_matches('#');
    if hashes.len() == trimmed.len() {
        return content;
    }
    let before = hashes.trim_end_matches([' ', '\t']);
    if before.len() == hashes.len() && !hashes.is_empty() {
        // `# C#`: the `#` is part of the text.
        return content;
    }
    content.start..content.start + before.len()
}

/// Whether an inline element's own markers hide around its visible content.
fn shows_content(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Emphasis
            | Kind::Strong
            | Kind::Strike
            | Kind::InlineCode
            | Kind::Link
            | Kind::Image
            | Kind::WikiLink
            | Kind::Highlight
            | Kind::Escape
            | Kind::InlineHtml
    )
}

/// The heading's text as the reader sees it: each inline element inside
/// `content` contributes its visible content (a link its label, code its
/// code) or what it shows instead of its source (an emoji, an entity, a
/// formula's stand-in).
fn visible_text(doc: &Buffer, syntax: &Syntax, shift: isize, content: &Span) -> String {
    let source = doc.slice_cow(content.clone());
    // (range, replacement) edits in source order; nested ones skipped when an
    // enclosing element already replaced its whole range.
    let mut edits: Vec<(Span, Option<&str>)> = Vec::new();
    let first = syntax
        .elements
        .partition_point(|e| shifted(&e.range, shift).start < content.start);
    let mut replaced_until = content.start;
    for element in &syntax.elements[first..] {
        let range = shifted(&element.range, shift);
        if range.start >= content.end {
            break;
        }
        if range.end > content.end || range.start < replaced_until {
            continue;
        }
        if let Some(text) = replacement(element) {
            edits.push((range.clone(), Some(text)));
            replaced_until = range.end;
        } else if shows_content(element.kind)
            && let Some(inner) = element.content.as_ref().map(|c| shifted(c, shift))
            && range.start <= inner.start
            && inner.end <= range.end
        {
            edits.push((range.start..inner.start, None));
            edits.push((inner.end..range.end, None));
        }
    }
    edits.sort_by_key(|(r, _)| r.start);
    let mut text = String::with_capacity(source.len());
    let mut at = content.start;
    for (range, insert) in edits {
        if range.start < at {
            continue;
        }
        text.push_str(&source[at - content.start..range.start - content.start]);
        if let Some(insert) = insert {
            text.push_str(insert);
        }
        at = range.end;
    }
    text.push_str(&source[at - content.start..]);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What an atomic inline element shows instead of its source.
fn replacement(element: &Element) -> Option<&str> {
    match element.kind {
        Kind::Emoji | Kind::Entity | Kind::FeatureInline(_) | Kind::FootnoteReference => {
            element.text.as_deref()
        }
        _ => None,
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::file_bench::viewers::markdown::composition::FEATURES;
    use core::prelude::v1::test;

    fn outline(src: &str) -> Vec<(usize, u8, String)> {
        let doc = Buffer::new(src);
        let syntax = Syntax::parse_with(&doc, FEATURES);
        Outline::of(&doc, &syntax, 0)
            .headings
            .into_iter()
            .map(|h| (h.from, h.level, h.title))
            .collect()
    }

    fn titles(src: &str) -> Vec<String> {
        outline(src).into_iter().map(|(_, _, t)| t).collect()
    }

    #[test]
    fn atx_and_setext_headings_strip_inline_markdown_to_visible_text() {
        let src = "# A **bold** [link](u.md) `code` _em_ ~~s~~ \\* :smile: &amp; $x^2$ ##\n\n\
                   Setext *t*\nline two\n===\n\n## [[Wiki|Alias]] ==hi== <b>x</b> ![alt](i.png)\n";
        assert_eq!(
            titles(src),
            [
                "A bold link code em s * 😄 & x²",
                "Setext t line two",
                "Alias hi x alt",
            ]
        );
        let all = outline(src);
        assert_eq!(all[0].0, 2, "an ATX heading starts at its text");
        assert_eq!(all[1].0, src.find("Setext").unwrap());
        assert_eq!(all.iter().map(|h| h.1).collect::<Vec<_>>(), [1, 1, 2]);
    }

    #[test]
    fn code_fences_front_matter_and_indented_code_are_not_headings() {
        let src = "---\ntitle: x\n---\n\n# Real\n\n```md\n# not a heading\n```\n\n~~~\n## nor this\n~~~\n\n    # indented code\n\nPara\n---\n";
        assert_eq!(titles(src), ["Real", "Para"]);
    }

    #[test]
    fn closing_sequences_nested_markers_and_empty_headings() {
        let src = "# C#\n\n## Closed ##   \n\n### **[nested *em*](x)**\n\n#\n\n> #### Quoted\n\n- ##### In list\n";
        assert_eq!(
            outline(src)
                .into_iter()
                .map(|(_, l, t)| (l, t))
                .collect::<Vec<_>>(),
            [
                (1, "C#".to_owned()),
                (2, "Closed".to_owned()),
                (3, "nested em".to_owned()),
                (1, String::new()),
                (4, "Quoted".to_owned()),
                (5, "In list".to_owned()),
            ]
        );
    }

    #[test]
    fn a_shifted_tail_reads_onto_the_current_document() {
        // A deferred tail parsed when its text sat 4 bytes later.
        let tail_doc = Buffer::new("xxxx\n# Tail *one*\n");
        let tail = Syntax::parse_with(&tail_doc, FEATURES);
        let doc = Buffer::new("\n# Tail *one*\n");
        let mut out = Vec::new();
        collect(&doc, &tail, -4, &mut out);
        assert_eq!(
            out,
            [OutlineHeading {
                from: 3,
                level: 1,
                title: "Tail one".into()
            }]
        );
    }
}
