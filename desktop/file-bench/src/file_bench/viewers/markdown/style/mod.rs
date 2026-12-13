//! The Markdown presentation contract, one typed style per element type.
//! Every value is a product token (`--po-md-*`, editor/tokens.rs) resolved
//! for one appearance and text scale; lengths the product gives in `em` are
//! resolved against the font size of the element that consumes them.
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
            self.surface.selection = over(tokens.color("--po-md-selection-bg"), background);
            self.surface.selection_inactive =
                over(tokens.color("--po-md-selection-inactive-bg"), background);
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
        let size = t.len("--po-md-content-size", 16.);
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
mod unit_tests {
    use super::*;
    use crate::file_bench::engines::view::style::{Align, Edges};

    #[test]
    fn reading_styles_keep_accessibility_scale_and_native_block_geometry() {
        use crate::file_bench::registry::ReadingStyle;
        let light = MarkdownTheme::resolve(false, Scale::Medium);
        let accent = light.body.text.color;
        let fill = light.surface.background;
        let style = ReadingStyle {
            size: Some(18),
            line_height: Some(30),
            heading: Some(accent),
            quote: Some(accent),
            code_text: Some(accent),
            code_background: Some(fill),
            table_text: Some(accent),
            table_background: Some(fill),
            ..Default::default()
        };
        for scale in [Scale::Small, Scale::Medium, Scale::Large] {
            let mut theme = MarkdownTheme::resolve(true, scale);
            let native = theme.clone();
            let ratio = scale.metrics().editor.content / Scale::Medium.metrics().editor.content;
            theme.apply_reading_style(style);
            assert_eq!(theme.body.text.size, 18. * ratio);
            assert_eq!(theme.body.text.line_height_px(), 30. * ratio);
            assert_eq!(theme.surface.background, native.surface.background);
            for level in 1..=6 {
                assert_eq!(theme.heading.level(level).color, accent);
                assert_eq!(
                    theme.heading.level(level).size,
                    native.heading.level(level).size
                );
            }
            assert_eq!(theme.quote.color, accent);
            assert_eq!(theme.quote.border_color, accent);
            assert_eq!(theme.code_block.background, fill);
            assert_eq!(theme.code_block.text().color, accent);
            assert_eq!(theme.table.background, fill);
            assert_eq!(theme.table.header_background, fill);
            assert_eq!(theme.table.cell_text(true, 400.).color, accent);
            assert_eq!(theme.table.cell_text(false, 400.).color, accent);
        }
    }

    #[test]
    fn latest_web_typography_and_selection_hold_in_every_variant() {
        use crate::file_bench::tokens::{Tokens, over};
        for dark in [false, true] {
            for scale in [Scale::Small, Scale::Medium, Scale::Large] {
                let theme = MarkdownTheme::resolve(dark, scale);
                let tokens = Tokens::get(dark, scale);
                for (index, size) in scale.metrics().editor.headings.iter().enumerate() {
                    let h = theme.heading.level(index + 1);
                    assert_eq!(h.size, *size);
                    assert_eq!(h.weight, 600.);
                    assert_eq!((h.gap_before, h.gap_after), (8., 2.));
                }
                assert_eq!(theme.inline.code_color, None, "currentColor must inherit");
                let canvas = tokens.color("--po-canvas");
                assert_eq!(
                    theme.surface.selection,
                    over(tokens.color("--po-md-selection-bg"), canvas)
                );
                assert_eq!(
                    theme.surface.selection_inactive,
                    over(tokens.color("--po-md-selection-inactive-bg"), canvas)
                );
                assert_eq!(theme.surface.selection.a, 1.);
                assert_eq!(
                    over(theme.surface.selection, theme.surface.selection),
                    theme.surface.selection,
                    "overlapping selected lines must not darken"
                );
            }
        }
    }

    #[test]
    fn resolves_the_measured_reference_geometry() {
        let t = MarkdownTheme::resolve(true, Scale::Medium);
        assert_eq!(t.body.text.size, 15.);
        assert!((t.body.text.line_height_px() - 26.25).abs() < 1e-4);
        assert!((t.body.source_line_gap - 3.75).abs() < 1e-4);
        let h1 = t.heading.level(1);
        assert_eq!(
            (h1.size, h1.weight, h1.gap_before, h1.gap_after),
            (22., 600., 8., 2.)
        );
        assert_eq!(t.heading.level(2).weight, 600.);
        assert_eq!(t.heading.line_height, 1.4);
        assert_eq!(t.inline.code_color, None);
        // List rail at 15px: inset .25em + slot 1.25em + gap .375em.
        assert!((t.list.inset + t.list.marker_width + t.list.marker_gap - 28.125).abs() < 1e-4);
        assert!((t.list.indent_step - 22.5).abs() < 1e-4);
        assert_eq!(t.code_block.padding, Edges::new(12., 14., 12., 14.));
        assert_eq!(t.code_block.line_height, 20.);
        assert_eq!(t.inline.code_size, None);
        assert_eq!(t.list.ordered_align, Align::End);
        assert_eq!(t.block.selected_ring.a, 0.3);
        assert_eq!(
            MarkdownTheme::resolve(false, Scale::Large).body.text.size,
            16.
        );
    }
}
