//! A workspace file dropped into the text (Obsidian's file drop): where the
//! link goes and what it says. The `addons::image_drop` add-on previews the
//! drop caret and makes the edit; this port only answers.
//!
//! - [`position`]: the text offset under the pointer, moved out of anything
//!   a link cannot sit inside (an existing link, inline code, math, a
//!   comment); `None` in code and HTML blocks and front matter.
//! - [`snippet`]: `[[target]]` naming the file the way a click on it finds
//!   it again ([`target::wiki_target`]), or a Markdown link relative to the
//!   document when the file's name cannot stand in a wiki link.
use super::link_completion::target;
use crate::file_bench::{
    engines::text::buffer::Buffer,
    navigation::{Document, ReferenceContext},
    viewers::markdown::core::syntax::{Kind, Syntax, insert_boundaries::front_matter_end_line},
};
use std::rc::Rc;

/// Lazy provider over the pipeline's parse: the offset a link dropped at
/// `offset` of `doc` (at `revision`) goes in at.
pub type LinkPositionProvider = Rc<dyn Fn(&Buffer, u64, usize) -> Option<usize>>;

/// What a link to the workspace file `path` from the document `document`
/// says (both workspace-relative), from the references the document has.
pub type LinkSnippetProvider = Rc<dyn Fn(&str, &str) -> String>;

/// The add-on's two ports.
#[derive(Clone)]
pub struct LinkDropPorts {
    pub position: LinkPositionProvider,
    pub snippet: LinkSnippetProvider,
}

/// Inline runs a link is never put inside: it lands at their nearer edge.
fn atomic(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Link
            | Kind::WikiLink
            | Kind::Image
            | Kind::ImageEmbed
            | Kind::VideoEmbed
            | Kind::InlineCode
            | Kind::Comment
            | Kind::HtmlRun
            | Kind::InlineHtml
            | Kind::Escape
            | Kind::Emoji
            | Kind::Entity
            | Kind::FootnoteReference
            | Kind::FootnoteDefinition
            | Kind::LinkDefinition
            | Kind::FeatureInline(_)
    )
}

/// Where a link dropped at `offset` goes: `offset` itself, or the nearer
/// edge of the inline run it falls inside. `None` where nothing is a link
/// (code and HTML blocks, front matter).
pub fn position(doc: &Buffer, syntax: &Syntax, offset: usize) -> Option<usize> {
    let mut at = doc.clamp(offset);
    let inside = |r: &std::ops::Range<usize>| r.start <= at && at < r.end;
    if syntax.code_blocks.iter().any(inside) || syntax.html_blocks.iter().any(inside) {
        return None;
    }
    if front_matter_end_line(doc).is_some_and(|line| at <= doc.line_range(line).end) {
        return None;
    }
    // Runs nest (a link around inline code): leave the outermost one.
    let outer = syntax
        .elements_in(at..at)
        .filter(|e| atomic(&e.kind) && e.range.start < at && at < e.range.end)
        .max_by_key(|e| e.range.len())
        .map(|e| e.range.clone());
    if let Some(run) = outer {
        at = if at - run.start <= run.end - at {
            run.start
        } else {
            run.end
        };
    }
    Some(at)
}

/// What makes a name unusable as a wiki target: it would end, split or
/// escape the link, or be read as its fragment or alias.
const NOT_IN_WIKI: &[char] = &['[', ']', '|', '#', '^', '%', '\\', '\n', '\r'];

/// The link a dropped workspace file `path` becomes in `document`:
/// `[[target]]` by the shortest target that still opens it, or
/// `[name](relative)` when its name cannot stand in a wiki link.
pub fn snippet(references: Option<&ReferenceContext>, document: &str, path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    if !path.contains(NOT_IN_WIKI) {
        let wiki = match references {
            Some(references) => {
                let documents = references.index.documents();
                let titles = target::titles(documents);
                let fallback;
                let file = match documents.iter().find(|d| d.path == path) {
                    Some(file) => file,
                    None => {
                        fallback = Document {
                            path: path.into(),
                            name: name.into(),
                        };
                        &fallback
                    }
                };
                target::wiki_target(references, &titles, file)
            }
            // No link graph to check a bare name against: the full path.
            None => strip_markdown(path).to_owned(),
        };
        return format!("[[{wiki}]]");
    }
    let label = strip_markdown(name);
    let mut escaped = String::with_capacity(label.len());
    for c in label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
    {
        if matches!(c, '\\' | '[' | ']') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    format!("[{escaped}]({})", target::relative_href(document, path))
}

/// A Markdown file's path or name without its `.md`, as wiki links name it.
fn strip_markdown(path: &str) -> &str {
    let lower = path.to_lowercase();
    for extension in [".md", ".markdown"] {
        if lower.ends_with(extension) && path.len() > extension.len() {
            return &path[..path.len() - extension.len()];
        }
    }
    path
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::file_bench::{navigation::ReferenceIndex, viewers::markdown::composition::FEATURES};
    use core::prelude::v1::test;
    use std::sync::Arc;

    fn references(source: &str, paths: &[&str]) -> ReferenceContext {
        let documents = paths
            .iter()
            .map(|p| Document {
                path: (*p).into(),
                name: p.rsplit('/').next().unwrap().into(),
            })
            .collect();
        ReferenceContext {
            source: source.into(),
            index: Arc::new(ReferenceIndex::complete(documents)),
        }
    }

    /// Where a drop at `‸` lands, marked with `|`.
    fn landing(text: &str) -> Option<String> {
        let offset = text.find('‸').expect("a drop point");
        let text = text.replacen('‸', "", 1);
        let doc = Buffer::new(&text);
        let syntax = Syntax::parse_with(&doc, FEATURES);
        let at = position(&doc, &syntax, offset)?;
        let mut out = text;
        out.insert(at, '|');
        Some(out)
    }

    #[test]
    fn a_link_drops_where_the_pointer_is_but_never_inside_another_run() {
        assert_eq!(landing("one tw‸o\n").as_deref(), Some("one tw|o\n"));
        assert_eq!(landing("‸\n").as_deref(), Some("|\n"));
        assert_eq!(
            landing("see [[Not‸e]] here\n").as_deref(),
            Some("see [[Note]]| here\n"),
            "out of a wiki link, at its nearer edge"
        );
        assert_eq!(
            landing("see [l‸abel](x.md) here\n").as_deref(),
            Some("see |[label](x.md) here\n")
        );
        assert_eq!(landing("a `co‸de` b\n").as_deref(), Some("a |`code` b\n"));
        assert_eq!(landing("```\nco‸de\n```\n"), None, "never in a code block");
        assert_eq!(
            landing("---\nti‸tle: x\n---\n\nbody\n"),
            None,
            "never in front matter"
        );
        assert_eq!(
            landing("---\ntitle: x\n---\n\nbo‸dy\n").as_deref(),
            Some("---\ntitle: x\n---\n\nbo|dy\n")
        );
    }

    #[test]
    fn a_dropped_file_is_named_by_the_shortest_wiki_target_that_opens_it() {
        let refs = references(
            "notes/a.md",
            &[
                "notes/a.md",
                "notes/b.md",
                "x/dup.md",
                "y/dup.md",
                "docs/r.pdf",
            ],
        );
        assert_eq!(snippet(Some(&refs), "notes/a.md", "notes/b.md"), "[[b]]");
        assert_eq!(
            snippet(Some(&refs), "notes/a.md", "docs/r.pdf"),
            "[[r.pdf]]",
            "other files keep their extension"
        );
        assert_eq!(
            snippet(Some(&refs), "notes/a.md", "x/dup.md"),
            "[[x/dup]]",
            "a shared name takes the path"
        );
        assert_eq!(
            snippet(Some(&refs), "notes/a.md", "notes/a.md"),
            "[[a]]",
            "the document itself"
        );
        assert_eq!(snippet(None, "a.md", "notes/b.md"), "[[notes/b]]");
        assert_eq!(snippet(None, "a.md", "r.PDF"), "[[r.PDF]]");
    }

    #[test]
    fn a_name_a_wiki_link_cannot_hold_becomes_a_relative_markdown_link() {
        assert_eq!(
            snippet(None, "notes/a.md", "notes/C# [draft].md"),
            "[C# \\[draft\\]](C%23%20[draft].md)"
        );
        assert_eq!(
            snippet(None, "notes/a.md", "img/a|b.pdf"),
            "[a|b.pdf](../img/a|b.pdf)"
        );
    }
}
