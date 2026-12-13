//! Lists (`.cm-md-list-line`, markers, nesting rail; lengths at the content
//! size).
use crate::file_bench::{tokens::Tokens, engines::view::style::Align};
use gpui::Rgba;

#[derive(Clone, Debug, PartialEq)]
pub struct ListStyle {
    /// `--po-md-list-color`.
    pub color: Rgba,
    /// `--po-md-list-marker-color` / `-weight`; tabular numerals when
    /// `--po-md-list-marker-numeric-variant` asks for them.
    pub marker_color: Rgba,
    pub marker_weight: f32,
    pub marker_tabular: bool,
    /// `--po-md-list-marker-width` / `-gap`.
    pub marker_width: f32,
    pub marker_gap: f32,
    /// `--po-md-list-inset` / `--po-md-list-indent-step`.
    pub inset: f32,
    pub indent_step: f32,
    /// `--po-md-ordered-marker-suffix-width` / `-align`.
    pub ordered_suffix_width: f32,
    pub ordered_align: Align,
    /// `--po-md-list-item-gap`.
    pub item_gap: f32,
}

impl ListStyle {
    pub fn resolve(t: &Tokens, size: f32) -> Self {
        Self {
            color: t.md.list_color,
            marker_color: t.md.list_marker_color,
            marker_weight: t.md.list_marker_weight,
            marker_tabular: t.md.list_marker_numeric_variant.contains("tabular-nums"),
            marker_width: t.md.list_marker_width.at(size),
            marker_gap: t.md.list_marker_gap.at(size),
            inset: t.md.list_inset.at(size),
            indent_step: t.md.list_indent_step.at(size),
            ordered_suffix_width: t.md.ordered_marker_suffix_width.at(size),
            ordered_align: match t.md.ordered_marker_align.as_str() {
                "start" | "flex-start" | "left" => Align::Start,
                "center" => Align::Center,
                _ => Align::End,
            },
            item_gap: t.md.list_item_gap.at(size),
        }
    }
}
