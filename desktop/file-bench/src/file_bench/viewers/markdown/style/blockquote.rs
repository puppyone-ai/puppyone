//! Blockquotes (`.cm-md-blockquote`).
use crate::file_bench::tokens::Tokens;
use gpui::Rgba;

#[derive(Clone, Debug, PartialEq)]
pub struct QuoteStyle {
    /// `--po-md-blockquote-color` (also the inline foreground).
    pub color: Rgba,
    /// `--po-md-blockquote-border-color` / `-width`: the left rule.
    pub border_color: Rgba,
    pub border_width: f32,
    /// `--po-md-blockquote-padding-inline`.
    pub padding: f32,
}

impl QuoteStyle {
    pub fn resolve(t: &Tokens, size: f32) -> Self {
        Self {
            color: t.md.blockquote_color,
            border_color: t.md.blockquote_border_color,
            border_width: t.md.blockquote_border_width.at(size),
            padding: t.md.blockquote_padding_inline.at(size),
        }
    }
}
