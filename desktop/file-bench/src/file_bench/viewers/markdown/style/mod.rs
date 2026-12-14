//! The Markdown presentation contract, one typed style per element type.
//! Every value comes from the active theme's `markdown` section (po-theme)
//! at one appearance and text scale; a length given in `em` is resolved
//! against the font size of the element that consumes it.
//!
//! Core element styles live here (surface, body, heading, inline, quote,
//! list, block chrome); each feature owns its own style next to its widget
//! (`features/*/style.rs`). `cascade` applies the product's line CSS in
//! cascade order; `marks` maps inline classes onto Kit marks. To restyle one
//! element type, change its style module and the rules that read it.
mod block;
mod blockquote;
mod body;
pub mod cascade;
mod heading;
mod inline;
mod list;
pub mod marks;
mod surface;

pub use block::BlockStyle;
pub use blockquote::QuoteStyle;
pub use body::BodyStyle;
pub use heading::HeadingStyle;
pub use inline::InlineStyle;
pub use list::ListStyle;
pub use surface::SurfaceStyle;

use crate::{
    file_bench::{
        viewers::markdown::features::{
            code_block::style::CodeBlockStyle, rule::style::RuleStyle, table::style::TableStyle,
            task::style::TaskStyle,
        },
        tokens::Tokens,
    },
    typography::Scale,
};

#[derive(Clone, Debug, PartialEq)]
pub struct MarkdownTheme {
    pub dark: bool,
    pub scale: Scale,
    pub surface: SurfaceStyle,
    pub body: BodyStyle,
    pub heading: HeadingStyle,
    pub inline: InlineStyle,
    pub quote: QuoteStyle,
    pub list: ListStyle,
    pub block: BlockStyle,
    pub task: TaskStyle,
    pub code_block: CodeBlockStyle,
    pub table: TableStyle,
    pub rule: RuleStyle,
}

impl MarkdownTheme {
    /// Resolve the app's theme and accessibility scale first. Only the live
    /// document uses the optional overrides, never its source companion.
    pub(super) fn apply_reading_style(&mut self, style: crate::file_bench::registry::ReadingStyle) {
        use crate::file_bench::engines::view::style::LineHeight;
        let scale = self.scale.metrics().editor.content / Scale::Medium.metrics().editor.content;
        if let Some(paper) = style.paper {
            use crate::file_bench::tokens::over;
            let tokens = Tokens::get(self.dark, self.scale);
            let background = over(paper, self.surface.background);
            self.surface.background = background;
            self.surface.selection = over(tokens.md.selection_bg, background);
            self.surface.selection_inactive =
                over(tokens.md.selection_inactive_bg, background);
        }
        if let Some(width) = style.width {
            self.surface.text_width = f32::from(width);
        }
        if let Some(gutter) = style.gutter {
            self.surface.gutter = f32::from(gutter);
        }
        if let Some(color) = style.text {
            self.body.text.color = color;
            self.surface.caret = color;
        }
        if let Some(size) = style.size {
            self.body.text.size = f32::from(size) * scale;
        }
        if let Some(line) = style.line_height {
            let line = (f32::from(line) * scale).max(self.body.text.size + 2.);
            self.body.text.line_height = LineHeight::Px(line);
        }
        if let Some(color) = style.heading {
            for level in &mut self.heading.levels {
                level.color = color;
            }
        }
        if let Some(color) = style.quote {
            self.quote.color = color;
            self.quote.border_color = color;
        }
        if let Some(text) = style.code_text {
            self.code_block.color = text;
            self.code_block.caret = text;
        }
        if let Some(background) = style.code_background {
            self.code_block.background = background;
        }
        if let Some(text) = style.table_text {
            self.table.body_color = text;
            self.table.header_color = text;
        }
        if let Some(background) = style.table_background {
            self.table.background = background;
            self.table.header_background = background;
        }
    }

    pub fn resolve(dark: bool, scale: Scale) -> Self {
        let t = Tokens::get(dark, scale);
        let size = t.md.content_size.at(16.);
        Self {
            dark,
            scale,
            surface: SurfaceStyle::resolve(t, size),
            body: BodyStyle::resolve(t, size),
            heading: HeadingStyle::resolve(t, size),
            inline: InlineStyle::resolve(t, size),
            quote: QuoteStyle::resolve(t, size),
            list: ListStyle::resolve(t, size),
            block: BlockStyle::resolve(t, size),
            task: TaskStyle::resolve(t, size),
            code_block: CodeBlockStyle::resolve(t, size, dark),
            table: TableStyle::resolve(t, size),
            rule: RuleStyle::resolve(t, size),
        }
    }
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/style/mod.rs"]
mod unit_tests;
