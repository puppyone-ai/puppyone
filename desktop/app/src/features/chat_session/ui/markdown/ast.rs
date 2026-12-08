//! Pure Markdown AST types and plain-text serialization (no GPUI dependency).
use gpui::SharedString;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Inline {
    Text(String),
    Code(String),
    Strong(Vec<Inline>),
    Emphasis(Vec<Inline>),
    Strike(Vec<Inline>),
    Link(String, Vec<Inline>),
    Image {
        src: String,
        alt: String,
    },
    /// A footnote reference: its label while parsing, then its number.
    FootnoteRef(String),
    SoftBreak,
    HardBreak,
}

/// A table column's `:---`, `:---:` or `---:`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Align {
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Block {
    /// `tight`: a list item's bare text (no `<p>`, no margins, normal white-space).
    Paragraph {
        inlines: Vec<Inline>,
        tight: bool,
    },
    /// Level 1–6 and its text.
    Heading(usize, Vec<Inline>),
    List {
        start: Option<u64>,
        items: Vec<Item>,
        depth: usize,
    },
    Quote(Vec<Block>),
    Code {
        language: String,
        text: String,
    },
    Table {
        head: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
        align: Vec<Align>,
    },
    Rule,
    /// A footnote's definition, while parsing.
    FootnoteDefinition(String, Vec<Block>),
    /// `section[data-footnotes]`: the referenced footnotes in the order
    /// they are first referenced.
    Footnotes(Vec<Vec<Block>>),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Item {
    pub(super) task: Option<bool>,
    pub(super) blocks: Vec<Block>,
}

/// Single-line plain text of an inline sequence (soft/hard breaks become spaces).
pub(super) fn plain(inlines: &[Inline]) -> String {
    inlines
        .iter()
        .map(|i| match i {
            Inline::Text(t) | Inline::Code(t) | Inline::FootnoteRef(t) => t.clone(),
            Inline::Image { alt, .. } => alt.clone(),
            Inline::Strong(c) | Inline::Emphasis(c) | Inline::Strike(c) | Inline::Link(_, c) => {
                plain(c)
            }
            Inline::SoftBreak | Inline::HardBreak => " ".into(),
        })
        .collect()
}

/// Renders parsed Markdown blocks to plain text for offscreen copy / `SelectAll`.
pub(super) fn plain_blocks(blocks: &[Block]) -> String {
    let mut parts = Vec::new();
    for block in blocks {
        match block {
            Block::Paragraph { inlines, .. } | Block::Heading(_, inlines) => {
                let text = plain_preserve(inlines);
                if !text.is_empty() {
                    parts.push(text);
                }
            }
            Block::List { start, items, .. } => {
                let mut lines = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    let body = plain_blocks(&item.blocks);
                    if body.is_empty() {
                        continue;
                    }
                    match start {
                        Some(first) => lines.push(format!("{}. {body}", first + index as u64)),
                        None => lines.push(body),
                    }
                }
                if !lines.is_empty() {
                    parts.push(lines.join("\n"));
                }
            }
            Block::Quote(children) => {
                let text = plain_blocks(children);
                if !text.is_empty() {
                    parts.push(text);
                }
            }
            Block::Code { text, .. } => {
                if !text.is_empty() {
                    parts.push(text.replace('\t', "  "));
                }
            }
            Block::Table { head, rows, .. } => {
                let mut lines = Vec::new();
                if !head.is_empty() {
                    lines.push(
                        head.iter()
                            .map(|cell| plain(cell))
                            .collect::<Vec<_>>()
                            .join("\t"),
                    );
                }
                for row in rows {
                    lines.push(
                        row.iter()
                            .map(|cell| plain(cell))
                            .collect::<Vec<_>>()
                            .join("\t"),
                    );
                }
                if !lines.is_empty() {
                    parts.push(lines.join("\n"));
                }
            }
            Block::Footnotes(notes) => {
                let mut lines = Vec::new();
                for (index, blocks) in notes.iter().enumerate() {
                    let body = plain_blocks(blocks);
                    if !body.is_empty() {
                        lines.push(format!("{}. {body}", index + 1));
                    }
                }
                if !lines.is_empty() {
                    parts.push(lines.join("\n"));
                }
            }
            Block::Rule | Block::FootnoteDefinition(..) => {}
        }
    }
    parts.join("\n")
}

fn plain_preserve(inlines: &[Inline]) -> String {
    inlines
        .iter()
        .map(|i| match i {
            Inline::Text(t) | Inline::Code(t) | Inline::FootnoteRef(t) => t.clone(),
            Inline::Image { alt, .. } => alt.clone(),
            Inline::Strong(c) | Inline::Emphasis(c) | Inline::Strike(c) | Inline::Link(_, c) => {
                plain_preserve(c)
            }
            Inline::SoftBreak | Inline::HardBreak => "\n".into(),
        })
        .collect()
}

/// Product link policy (`classifyAgentMarkdownHref`): only web and mail
/// links open, web links with a host and no credentials, each as its
/// normalized address (`url.href`).
pub(super) fn safe_href(url: &str) -> Option<SharedString> {
    let url = url::Url::parse(url.trim()).ok()?;
    let allowed = match url.scheme() {
        "http" | "https" => {
            url.host_str().is_some_and(|h| !h.is_empty())
                && url.username().is_empty()
                && url.password().is_none()
        }
        "mailto" => !url.path().is_empty(),
        _ => false,
    };
    allowed.then(|| url.to_string().into())
}
