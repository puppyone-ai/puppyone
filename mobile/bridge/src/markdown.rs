//! UniFFI projection of core's Markdown AST and reference classifier
//! (`po_client::features::chat_session::domain::markdown`).
//!
//! Swift and Kotlin render these blocks directly without doing any Markdown
//! parsing of their own: headings, paragraphs, nested & task lists, fenced code
//! blocks, GFM tables with alignments, blockquotes, horizontal rules,
//! footnotes, and inline bold / italic / strike / inline code / validated links
//! / workspace file references.

use po_client::features::chat_session::domain::markdown::{
    ast::{Align, Block, Inline, plain},
    parse,
    reference::{FileChipKind, Target, classify_inline_code_path, classify_link},
};

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MdAlign {
    None,
    Left,
    Center,
    Right,
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MdFileKind {
    Image,
    Code,
    Document,
    Html,
    Pdf,
    Sheet,
    Folder,
    Generic,
}

#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum MdSpanKind {
    Text,
    Code,
    /// Web (`http`/`https`) or `mailto:` link normalized by core.
    Link {
        url: String,
    },
    /// Local or workspace file reference classified by core.
    FileRef {
        path: String,
        line: Option<String>,
        kind: MdFileKind,
    },
    /// Footnote marker (`[^1]`).
    FootnoteRef,
    SoftBreak,
    HardBreak,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct MdSpanInfo {
    pub text: String,
    pub kind: MdSpanKind,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    /// Only for core math nodes: false for inline, true for display. Keep the
    /// original delimited text for plain renderers and unsupported expressions.
    #[uniffi(default = None)]
    pub math_display: Option<bool>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct MdCellInfo {
    pub spans: Vec<MdSpanInfo>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct MdTableRowInfo {
    pub cells: Vec<MdCellInfo>,
}

/// One visual Markdown block ready for native SwiftUI / Compose rendering.
/// Nested lists and blockquotes carry explicit `depth` / `indent_depth` and
/// `quote_depth` so UniFFI stays flat and fast across Swift and Kotlin.
#[derive(uniffi::Enum, Clone, Debug, PartialEq, Eq)]
pub enum MdBlockInfo {
    Heading {
        level: u8,
        spans: Vec<MdSpanInfo>,
        quote_depth: u32,
    },
    Paragraph {
        spans: Vec<MdSpanInfo>,
        indent_depth: u32,
        quote_depth: u32,
    },
    ListItem {
        /// `Some(n)` for ordered list items (`1.`, `2.`, …), `None` for bullets.
        ordered_index: Option<u64>,
        /// Zero-based nesting depth (`0` = top level, `1` = nested, …).
        depth: u32,
        /// `Some(true)` = `[x]`, `Some(false)` = `[ ]`, `None` = ordinary item.
        task: Option<bool>,
        spans: Vec<MdSpanInfo>,
        quote_depth: u32,
    },
    Code {
        language: String,
        text: String,
        indent_depth: u32,
        quote_depth: u32,
    },
    Table {
        align: Vec<MdAlign>,
        head: Vec<MdCellInfo>,
        rows: Vec<MdTableRowInfo>,
        indent_depth: u32,
        quote_depth: u32,
    },
    Rule {
        indent_depth: u32,
        quote_depth: u32,
    },
    Footnote {
        number: u32,
        spans: Vec<MdSpanInfo>,
    },
}

/// Parses GFM Markdown with core's pulldown-cmark parser, autolinker, and
/// reference classifier into native-ready [`MdBlockInfo`] blocks.
#[uniffi::export]
pub fn parse_markdown(text: String) -> Vec<MdBlockInfo> {
    parse_str(&text)
}

pub(crate) fn parse_str(text: &str) -> Vec<MdBlockInfo> {
    let ast = parse(text);
    let mut out = Vec::new();
    emit_blocks(&ast, 0, 0, &mut out);
    out
}

#[derive(Clone, Copy, Default)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
}

fn map_file_kind(kind: FileChipKind) -> MdFileKind {
    match kind {
        FileChipKind::Image => MdFileKind::Image,
        FileChipKind::Code => MdFileKind::Code,
        FileChipKind::Document => MdFileKind::Document,
        FileChipKind::Html => MdFileKind::Html,
        FileChipKind::Pdf => MdFileKind::Pdf,
        FileChipKind::Sheet => MdFileKind::Sheet,
        FileChipKind::Folder => MdFileKind::Folder,
        FileChipKind::Generic => MdFileKind::Generic,
    }
}

fn map_align(align: Align) -> MdAlign {
    match align {
        Align::None => MdAlign::None,
        Align::Left => MdAlign::Left,
        Align::Center => MdAlign::Center,
        Align::Right => MdAlign::Right,
    }
}

fn flatten_inlines(inlines: &[Inline]) -> Vec<MdSpanInfo> {
    let mut out = Vec::new();
    flatten_inlines_inner(inlines, Style::default(), &mut out);
    out
}

fn flatten_inlines_inner(inlines: &[Inline], style: Style, out: &mut Vec<MdSpanInfo>) {
    for inline in inlines {
        match inline {
            Inline::Text(text) | Inline::Math { raw: text, .. } => {
                if !text.is_empty() {
                    out.push(MdSpanInfo {
                        text: text.clone(),
                        kind: MdSpanKind::Text,
                        bold: style.bold,
                        italic: style.italic,
                        strike: style.strike,
                        math_display: match inline {
                            Inline::Math { display, .. } => Some(*display),
                            _ => None,
                        },
                    });
                }
            }
            Inline::Code(code) => {
                if let Some(chip) = classify_inline_code_path(code)
                    && let Target::File { path, line, kind } = chip.target
                {
                    out.push(MdSpanInfo {
                        text: chip.label,
                        kind: MdSpanKind::FileRef {
                            path,
                            line,
                            kind: map_file_kind(kind),
                        },
                        bold: style.bold,
                        italic: style.italic,
                        strike: style.strike,
                        math_display: None,
                    });
                } else {
                    out.push(MdSpanInfo {
                        text: code.clone(),
                        kind: MdSpanKind::Code,
                        bold: style.bold,
                        italic: style.italic,
                        strike: style.strike,
                        math_display: None,
                    });
                }
            }
            Inline::Strong(children) => {
                flatten_inlines_inner(
                    children,
                    Style {
                        bold: true,
                        ..style
                    },
                    out,
                );
            }
            Inline::Emphasis(children) => {
                flatten_inlines_inner(
                    children,
                    Style {
                        italic: true,
                        ..style
                    },
                    out,
                );
            }
            Inline::Strike(children) => {
                flatten_inlines_inner(
                    children,
                    Style {
                        strike: true,
                        ..style
                    },
                    out,
                );
            }
            Inline::Link(href, children) => {
                let raw_label = plain(children);
                if let Some(chip) = classify_link(href, &raw_label) {
                    let kind = match chip.target {
                        Target::Web { url } | Target::Mailto(url) => MdSpanKind::Link { url },
                        Target::File { path, line, kind } => MdSpanKind::FileRef {
                            path,
                            line,
                            kind: map_file_kind(kind),
                        },
                    };
                    out.push(MdSpanInfo {
                        text: chip.label,
                        kind,
                        bold: style.bold,
                        italic: style.italic,
                        strike: style.strike,
                        math_display: None,
                    });
                } else {
                    // Unsafe schemes (e.g. javascript:) stay plain text.
                    flatten_inlines_inner(children, style, out);
                }
            }
            Inline::Image { alt, src } => {
                let label = if alt.trim().is_empty() {
                    src.rsplit('/').next().unwrap_or(src).to_owned()
                } else {
                    alt.clone()
                };
                if !label.is_empty() {
                    out.push(MdSpanInfo {
                        text: label,
                        kind: MdSpanKind::Text,
                        bold: style.bold,
                        italic: true,
                        strike: style.strike,
                        math_display: None,
                    });
                }
            }
            Inline::FootnoteRef(num) => {
                out.push(MdSpanInfo {
                    text: num.clone(),
                    kind: MdSpanKind::FootnoteRef,
                    bold: style.bold,
                    italic: style.italic,
                    strike: style.strike,
                    math_display: None,
                });
            }
            Inline::SoftBreak => out.push(MdSpanInfo {
                text: " ".into(),
                kind: MdSpanKind::SoftBreak,
                bold: style.bold,
                italic: style.italic,
                strike: style.strike,
                math_display: None,
            }),
            Inline::HardBreak => out.push(MdSpanInfo {
                text: "\n".into(),
                kind: MdSpanKind::HardBreak,
                bold: style.bold,
                italic: style.italic,
                strike: style.strike,
                math_display: None,
            }),
        }
    }
}

fn emit_blocks(blocks: &[Block], indent_depth: u32, quote_depth: u32, out: &mut Vec<MdBlockInfo>) {
    for block in blocks {
        match block {
            Block::Paragraph { inlines, .. } => {
                let spans = flatten_inlines(inlines);
                if !spans.is_empty() {
                    out.push(MdBlockInfo::Paragraph {
                        spans,
                        indent_depth,
                        quote_depth,
                    });
                }
            }
            Block::Heading(level, inlines) => {
                let spans = flatten_inlines(inlines);
                if !spans.is_empty() {
                    out.push(MdBlockInfo::Heading {
                        level: (*level).clamp(1, 6) as u8,
                        spans,
                        quote_depth,
                    });
                }
            }
            Block::List {
                start,
                items,
                depth,
            } => {
                let list_depth = depth.saturating_sub(1) as u32;
                let effective_depth = indent_depth.max(list_depth);
                for (idx, item) in items.iter().enumerate() {
                    let ordered_index = start.map(|s| s + idx as u64);
                    // First paragraph inside a list item becomes the list item's
                    // own line; any trailing blocks (nested lists, code blocks,
                    // tables, extra paragraphs) emit beneath it indented.
                    let mut rest_start = 0;
                    if let Some(Block::Paragraph { inlines, .. }) = item.blocks.first() {
                        out.push(MdBlockInfo::ListItem {
                            ordered_index,
                            depth: effective_depth,
                            task: item.task,
                            spans: flatten_inlines(inlines),
                            quote_depth,
                        });
                        rest_start = 1;
                    } else if item.task.is_some() {
                        out.push(MdBlockInfo::ListItem {
                            ordered_index,
                            depth: effective_depth,
                            task: item.task,
                            spans: Vec::new(),
                            quote_depth,
                        });
                    }
                    if rest_start < item.blocks.len() {
                        emit_blocks(
                            &item.blocks[rest_start..],
                            effective_depth + 1,
                            quote_depth,
                            out,
                        );
                    }
                }
            }
            Block::Quote(children) => {
                emit_blocks(children, indent_depth, quote_depth + 1, out);
            }
            Block::Code { language, text } => {
                out.push(MdBlockInfo::Code {
                    language: language.clone(),
                    text: text.clone(),
                    indent_depth,
                    quote_depth,
                });
            }
            Block::Table { head, rows, align } => {
                out.push(MdBlockInfo::Table {
                    align: align.iter().copied().map(map_align).collect(),
                    head: head
                        .iter()
                        .map(|cell| MdCellInfo {
                            spans: flatten_inlines(cell),
                        })
                        .collect(),
                    rows: rows
                        .iter()
                        .map(|row| MdTableRowInfo {
                            cells: row
                                .iter()
                                .map(|cell| MdCellInfo {
                                    spans: flatten_inlines(cell),
                                })
                                .collect(),
                        })
                        .collect(),
                    indent_depth,
                    quote_depth,
                });
            }
            Block::Rule => {
                out.push(MdBlockInfo::Rule {
                    indent_depth,
                    quote_depth,
                });
            }
            Block::Footnotes(notes) => {
                for (index, blocks) in notes.iter().enumerate() {
                    let mut spans = Vec::new();
                    for b in blocks {
                        if let Block::Paragraph { inlines, .. } = b {
                            if !spans.is_empty() {
                                spans.push(MdSpanInfo {
                                    text: " ".into(),
                                    kind: MdSpanKind::SoftBreak,
                                    bold: false,
                                    italic: false,
                                    strike: false,
                                    math_display: None,
                                });
                            }
                            spans.extend(flatten_inlines(inlines));
                        }
                    }
                    if !spans.is_empty() {
                        out.push(MdBlockInfo::Footnote {
                            number: (index + 1) as u32,
                            spans,
                        });
                    }
                }
            }
            Block::FootnoteDefinition(..) => {}
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/regression/editor/unit/po_mobile/markdown.rs"]
mod unit_tests;
