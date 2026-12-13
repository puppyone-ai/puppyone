//! Code block presentation (markdown-code-widgets.css `.cm-md-code-widget`,
//! `.cm-md-code-panel`, and the code lines in source mode).
use crate::file_bench::{
    tokens::Tokens,
    engines::view::style::{Edges, LineHeight, TextStyle},
};
use gpui::Rgba;

pub use crate::file_bench::viewers::code::highlight::SyntaxColors;

#[derive(Clone, Debug, PartialEq)]
pub struct CodeBlockStyle {
    /// `--po-md-code-block-background` / `-color`.
    pub background: Rgba,
    pub color: Rgba,
    /// `--po-md-code-block-font-size` / `-font-weight` / `-line-height`.
    pub size: f32,
    pub weight: f32,
    pub line_height: f32,
    /// `--po-md-code-block-padding` / `-radius`, at the code size.
    pub padding: Edges,
    pub radius: f32,
    /// `--po-md-code-block-gap-before` / `-after`: the widget's rhythm.
    pub gap_before: f32,
    pub gap_after: f32,
    /// `--po-md-code-caret-color` / `--po-md-code-focus-background`.
    pub caret: Rgba,
    pub focus_background: Rgba,
    pub syntax: SyntaxColors,
}

impl CodeBlockStyle {
    pub fn resolve(t: &Tokens, size: f32, dark: bool) -> Self {
        let code = t.md.code_block_font_size.at(size);
        Self {
            background: t.md.code_block_background,
            color: t.md.code_block_color,
            size: code,
            weight: t.md.code_block_font_weight,
            line_height: t.md.code_block_line_height.at(code),
            padding: crate::file_bench::tokens::edges(t.md.code_block_padding, code),
            radius: t.md.code_block_radius.at(code),
            gap_before: t.md.code_block_gap_before.at(size),
            gap_after: t.md.code_block_gap_after.at(size),
            caret: t.md.code_caret_color,
            focus_background: t.md.code_focus_background,
            syntax: SyntaxColors::from_tokens(t, dark),
        }
    }

    /// The code text (`white-space: pre`, code line height).
    pub fn text(&self) -> TextStyle {
        TextStyle {
            size: self.size,
            weight: self.weight,
            italic: false,
            mono: true,
            color: self.color,
            tabular: false,
            line_height: LineHeight::Px(self.line_height),
            face: Default::default(),
        }
    }
}
