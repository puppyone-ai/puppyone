//! Narrow insert-boundary port (product `core/syntax/markdownInsertBoundaries.ts`,
//! `R8` `ADDON_CORE_PORTS`): where a dropped image may enter the document
//! without splitting a block. Top-level blocks are indivisible; a list
//! exposes its children (each keeps its item's continuation indent). Front
//! matter, and the tail of an unclosed fence or raw-HTML block, never take
//! an insertion. Pure: no layout, no `gpui`.
use super::{Span, Syntax};
use crate::file_bench::engines::text::buffer::Buffer;
use std::rc::Rc;

/// Lazy provider: boundaries are derived only while a drop is over the
/// document (`O(0)` on normal typing).
pub type InsertBoundaryProvider = Rc<dyn Fn(&Buffer, u64) -> InsertBoundaries>;

/// One block a drop can land after (`ImageInsertBlock`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertBlock {
    /// The block's first line start.
    pub from: usize,
    pub to: usize,
    /// What an image inserted right after this block is indented by: its
    /// list item's continuation, or nothing at the root.
    pub indent_after: String,
    /// The block's tail can take an insertion (not an open fence / HTML).
    pub after_allowed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InsertBoundaries {
    pub revision: u64,
    /// The first byte after front matter.
    pub body_from: usize,
    /// Indivisible top-level blocks (`MarkdownInsertBoundaries.blocks`).
    pub root: Vec<Span>,
    /// Image insertion blocks, list children included, in source order.
    pub blocks: Vec<InsertBlock>,
    pub end_allowed: bool,
}

/// `FRONT_MATTER_MAX_LINES`.
const FRONT_MATTER_MAX_LINES: usize = 256;

/// `getMarkdownFrontMatterEndLine`: the closing `---` line of metadata at
/// the very top, as a line index.
pub fn front_matter_end_line(doc: &Buffer) -> Option<usize> {
    if doc.line_count() < 2 || doc.line_cow(0).trim_end() != "---" {
        return None;
    }
    (1..doc.line_count().min(FRONT_MATTER_MAX_LINES)).find(|&l| doc.line_cow(l).trim_end() == "---")
}

fn line_start(doc: &Buffer, offset: usize) -> usize {
    doc.line_range(doc.line_index(offset)).start
}

/// `hasOpenTail`: blank lines do not close these blocks, so an insertion at
/// their tail would land inside code or raw HTML.
fn open_tail(doc: &Buffer, syntax: &Syntax, block: &Span) -> bool {
    let line = doc.line_index(block.start);
    if syntax
        .fences
        .iter()
        .any(|f| !f.closed && f.lines.start == line)
    {
        return true;
    }
    if !syntax
        .html_blocks
        .iter()
        .any(|h| doc.line_index(h.start) == line)
    {
        return false;
    }
    let source = doc.slice_cow(block.clone());
    let source = source.trim_start();
    if source.starts_with("<!--") {
        return !source.contains("-->");
    }
    if source.starts_with("<?") {
        return !source.contains("?>");
    }
    if source.starts_with("<![CDATA[") {
        return !source.contains("]]>");
    }
    if source.starts_with("<!") && source[2..].starts_with(|c: char| c.is_ascii_uppercase()) {
        return !source.contains('>');
    }
    let lower = source.to_ascii_lowercase();
    ["script", "pre", "style"].iter().any(|tag| {
        lower
            .strip_prefix('<')
            .and_then(|rest| rest.strip_prefix(tag))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t', '\n', '>']))
            && !lower.contains(&format!("</{tag}>"))
    })
}

impl InsertBoundaries {
    /// `getMarkdownImageInsertBoundaries` over one parsed revision.
    pub fn of(doc: &Buffer, syntax: &Syntax, revision: u64) -> Self {
        let body_from = front_matter_end_line(doc)
            .map_or(0, |line| (doc.line_range(line).end + 1).min(doc.len()));
        let mut root = Vec::new();
        let mut blocks = Vec::new();
        for block in syntax
            .top_blocks
            .iter()
            .filter(|b| b.start >= body_from && b.end > b.start)
        {
            let start = line_start(doc, block.start);
            let from = if doc.slice_cow(start..block.start).trim().is_empty() {
                start
            } else {
                block.start
            };
            root.push(from..block.end);
            let line = doc.line_index(block.start);
            let list = syntax.lists.iter().position(|l| {
                l.parent.is_none() && !l.quoted && doc.line_index(l.range.start) == line
            });
            match list {
                Some(list) => {
                    let first = blocks.len();
                    list_children(doc, syntax, list, &mut blocks);
                    if blocks.len() == first {
                        blocks.push(InsertBlock {
                            from: start,
                            to: block.end,
                            indent_after: String::new(),
                            after_allowed: true,
                        });
                    }
                    // After the complete top-level list, keep the root insertion.
                    if let Some(last) = blocks.last_mut() {
                        last.indent_after.clear();
                    }
                }
                None => blocks.push(InsertBlock {
                    from: start,
                    to: block.end,
                    indent_after: String::new(),
                    after_allowed: !open_tail(doc, syntax, block),
                }),
            }
        }
        let root_open = syntax
            .top_blocks
            .last()
            .is_some_and(|last| open_tail(doc, syntax, last));
        let end_allowed = !root_open && blocks.last().is_none_or(|b| b.after_allowed);
        Self {
            revision,
            body_from,
            root,
            blocks,
            end_allowed,
        }
    }

    /// `isMarkdownInsertBoundary`: between (never inside) top-level blocks,
    /// after front matter, before an open tail.
    pub fn is_root_boundary(&self, doc_len: usize, position: usize) -> bool {
        if position < self.body_from || position > doc_len {
            return false;
        }
        let last = self.root.last().map_or(doc_len, |b| b.end);
        if !self.end_allowed && position >= last {
            return false;
        }
        let low = self.root.partition_point(|b| b.end <= position);
        low == self.root.len() || position <= self.root[low].start
    }

    /// `markdownImageInsertIndent`: the indent an image inserted at
    /// `position` takes, `None` where no image may go.
    pub fn indent_at(&self, doc_len: usize, position: usize) -> Option<&str> {
        let last = self.blocks.last().map_or(doc_len, |b| b.to);
        if !self.end_allowed && position >= last {
            return None;
        }
        if self.is_root_boundary(doc_len, position) {
            return Some("");
        }
        self.blocks
            .iter()
            .find(|b| b.to == position)
            .filter(|b| b.after_allowed)
            .map(|b| b.indent_after.as_str())
    }

    /// `insertMarkdownImageAt`: the text inserted at `position` for
    /// `snippet` — the item's indent and blank-line padding that keeps the
    /// neighbouring paragraphs apart — and the caret after the snippet.
    pub fn image_insert(
        &self,
        doc: &Buffer,
        position: usize,
        snippet: &str,
    ) -> Option<(String, usize)> {
        let indent = self.indent_at(doc.len(), position)?;
        let before = doc.slice_cow(position.saturating_sub(2)..position);
        let after = doc.slice_cow(position..(position + 2).min(doc.len()));
        let pad = |edge: bool, double: bool, single: bool| match (edge, double, single) {
            (true, _, _) | (false, true, _) => "",
            (false, false, true) => "\n",
            (false, false, false) => "\n\n",
        };
        let prefix = pad(
            before.is_empty(),
            before.ends_with("\n\n"),
            before.ends_with('\n'),
        );
        let suffix = pad(
            after.is_empty(),
            after.starts_with("\n\n"),
            after.starts_with('\n'),
        );
        let caret = position + prefix.len() + indent.len() + snippet.len();
        Some((format!("{prefix}{indent}{snippet}{suffix}"), caret))
    }
}

/// The innermost list item around `offset`.
fn innermost_item(syntax: &Syntax, offset: usize) -> Option<usize> {
    syntax
        .items
        .iter()
        .enumerate()
        .rev()
        .find(|(_, i)| i.range.start <= offset && offset <= i.range.end)
        .map(|(index, _)| index)
}

/// A list's child blocks, each item's children carrying its continuation
/// indent (`" ".repeat(contentColumn)`); an empty item is one block.
fn list_children(doc: &Buffer, syntax: &Syntax, list: usize, out: &mut Vec<InsertBlock>) {
    for &index in &syntax.lists[list].items {
        let item = &syntax.items[index];
        let indent = " ".repeat(item.content_column);
        let mut children: Vec<(Span, bool)> = item
            .blocks
            .iter()
            .map(|(_, span)| (span.clone(), true))
            .collect();
        for span in syntax
            .code_blocks
            .iter()
            .chain(&syntax.html_blocks)
            .chain(&syntax.tables)
        {
            if innermost_item(syntax, span.start) == Some(index)
                && !children
                    .iter()
                    .any(|(c, _)| c.start <= span.start && span.start < c.end)
            {
                children.push((span.clone(), !open_tail(doc, syntax, span)));
            }
        }
        let nested: Vec<usize> = (0..syntax.lists.len())
            .filter(|&l| syntax.lists[l].parent == Some(index))
            .collect();
        children.sort_by_key(|(span, _)| span.start);
        let first = out.len();
        let mut pending = children.into_iter().peekable();
        for list in nested {
            let at = syntax.lists[list].range.start;
            while let Some((span, allowed)) = pending.next_if(|(s, _)| s.start < at) {
                push_child(doc, out, span, &indent, allowed);
            }
            list_children(doc, syntax, list, out);
        }
        for (span, allowed) in pending {
            push_child(doc, out, span, &indent, allowed);
        }
        if out.len() == first {
            out.push(InsertBlock {
                from: line_start(doc, item.range.start),
                to: item.range.end,
                indent_after: indent,
                after_allowed: true,
            });
        }
    }
}

fn push_child(doc: &Buffer, out: &mut Vec<InsertBlock>, span: Span, indent: &str, allowed: bool) {
    if span.end > span.start {
        out.push(InsertBlock {
            from: line_start(doc, span.start),
            to: span.end,
            indent_after: indent.to_owned(),
            after_allowed: allowed,
        });
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn boundaries(text: &str) -> (Buffer, InsertBoundaries) {
        let doc = Buffer::new(text);
        let syntax = Syntax::parse(&doc);
        let b = InsertBoundaries::of(&doc, &syntax, 0);
        (doc, b)
    }

    fn insert(text: &str, position: usize) -> Option<String> {
        let (doc, b) = boundaries(text);
        let (insert, caret) = b.image_insert(&doc, position, "![a](a.png)")?;
        let mut out = text.to_owned();
        out.insert_str(position, &insert);
        assert_eq!(&out[caret - "![a](a.png)".len()..caret], "![a](a.png)");
        Some(out)
    }

    #[test]
    fn paragraphs_take_an_image_between_them_with_blank_line_padding() {
        let text = "one\n\ntwo\n";
        let (_, b) = boundaries(text);
        assert_eq!(
            b.blocks.iter().map(|b| (b.from, b.to)).collect::<Vec<_>>(),
            [(0, 3), (5, 8)]
        );
        assert!(b.end_allowed);
        assert_eq!(
            insert(text, 3).as_deref(),
            Some("one\n\n![a](a.png)\n\ntwo\n")
        );
        // A trailing newline gains a second one: the image stays a paragraph.
        assert_eq!(
            insert(text, 8).as_deref(),
            Some("one\n\ntwo\n\n![a](a.png)\n\n")
        );
        assert_eq!(
            insert(text, 0).as_deref(),
            Some("![a](a.png)\n\none\n\ntwo\n")
        );
        assert_eq!(insert(text, 1), None, "never inside a paragraph");
        assert_eq!(insert("", 0).as_deref(), Some("![a](a.png)"));
    }

    #[test]
    fn front_matter_and_open_tails_refuse_an_image() {
        let text = "---\ntitle: x\n---\n\nbody\n";
        let (_, b) = boundaries(text);
        assert_eq!(b.body_from, 17);
        assert_eq!(insert(text, 4), None, "inside front matter");
        assert!(insert(text, 22).is_some());

        let fenced = "intro\n\n```js\nlet a;\n\nstill code\n";
        let (_, b) = boundaries(fenced);
        assert!(!b.end_allowed);
        assert_eq!(insert(fenced, fenced.len() - 1), None);
        assert!(insert(fenced, 5).is_some(), "before the open fence is fine");
        let closed = "```\ncode\n```\n";
        assert!(boundaries(closed).1.end_allowed);

        for html in [
            "<!-- open\n\nmore\n",
            "<script>\nlet a;\n\nb\n",
            "<pre>\nx\n\ny\n",
        ] {
            let (_, b) = boundaries(html);
            assert!(!b.end_allowed, "{html:?}");
        }
        assert!(boundaries("<!-- done -->\n").1.end_allowed);
        assert!(boundaries("<div>\nx\n</div>\n").1.end_allowed);
    }

    #[test]
    fn list_children_take_their_items_continuation_indent() {
        let text = "- one\n\n  more\n- two\n\nafter\n";
        let (_, b) = boundaries(text);
        let blocks: Vec<_> = b
            .blocks
            .iter()
            .map(|b| (&text[b.from..b.to], b.indent_after.as_str()))
            .collect();
        assert_eq!(
            blocks,
            [
                ("- one", "  "),
                ("  more", "  "),
                ("- two", ""),
                ("after", "")
            ]
        );
        // Between the first item's paragraphs, indented into the item.
        assert_eq!(
            insert(text, 5).as_deref(),
            Some("- one\n\n  ![a](a.png)\n\n  more\n- two\n\nafter\n")
        );
        // After the whole list: a root insertion.
        assert_eq!(
            insert(text, 19).as_deref(),
            Some("- one\n\n  more\n- two\n\n![a](a.png)\n\nafter\n")
        );
    }
}
