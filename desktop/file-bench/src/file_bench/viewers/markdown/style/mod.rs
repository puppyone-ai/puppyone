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
    /// Apply right-drawer reading proportions (live or source) before any
    /// optional `Region::FileMarkdown` template slot overrides.
    pub(super) fn apply_drawer_reading(
        &mut self,
        reading: po_theme::visuals::DrawerReading,
        live: bool,
    ) {
        use crate::file_bench::engines::view::style::{Edges, LineHeight, READING_WEIGHT};
        let d = reading.at(self.scale.index());
        self.surface.gutter = d.edge;
        self.surface.scrollbar_gutter = 0.;
        self.surface.bottom_inset = Some(d.bottom);
        if live {
            self.surface.top_inset = Some(d.top);
            self.body.text.size = d.body;
            self.body.text.line_height = LineHeight::Px(d.body_line_height);
            for (level, size) in self.heading.levels.iter_mut().zip(d.headings) {
                level.size = size;
                level.gap_before = d.heading_gap_before;
                level.gap_after = d.heading_gap_after;
            }
            self.quote.padding = d.quote_padding;
            self.code_block.size = d.code;
            self.code_block.weight = READING_WEIGHT;
            self.code_block.line_height = d.code_line_height;
            self.code_block.padding = Edges::new(
                d.code_padding_y,
                d.code_padding_x,
                d.code_padding_y,
                d.code_padding_x,
            );
            self.code_block.gap_before = d.code_gap_before;
            self.code_block.gap_after = d.code_gap_after;
            self.table.size = d.table;
            self.table.header_weight = d.table_header_weight;
            self.table.row_min_height = d.table_row;
            self.table.editable.row_min_height = d.table_row;
            self.table.cell_padding = Edges::new(
                d.table_cell_y,
                d.table_cell_x,
                d.table_cell_y,
                d.table_cell_x,
            );
            self.table.editable.cell_padding = self.table.cell_padding;
            self.table.wrap_bottom = d.table_wrap_bottom;
        } else {
            self.surface.top_inset = Some(d.code_top);
            self.body.text.mono = true;
            self.body.text.size = d.code;
            self.body.text.line_height = LineHeight::Px(d.code_line_height);
            self.code_block.size = d.code;
            self.code_block.weight = READING_WEIGHT;
            self.code_block.line_height = d.code_line_height;
        }
    }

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
            self.surface.top_inset = None;
            self.surface.bottom_inset = None;
        }
        if let Some(color) = style.text {
            self.body.text.color = color;
            self.surface.caret = color;
        }
        if let Some(size) = style.size {
            let next = f32::from(size) * scale;
            if let Some(drawer) = style.drawer {
                let base = drawer.at(self.scale.index()).body;
                if base > 0. && (next - base).abs() > f32::EPSILON {
                    let ratio = next / base;
                    for level in &mut self.heading.levels {
                        level.size = (level.size * ratio).max(next);
                    }
                }
            }
            self.body.text.size = next;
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
