//! The shared editable-table contract (editable-table.css `--po-editable-table-*`):
//! grid strokes, cell geometry, the structure rails, drag grips, structural
//! selection and resize rail. Both CSV and Markdown resolve it from their own
//! token sets (the tokens are bound on each format's table wrapper).
use crate::file_bench::{
    tokens::{Tokens, over},
    engines::view::style::Edges,
};
use gpui::Rgba;

#[derive(Clone, Debug, PartialEq)]
pub struct EditableTableStyle {
    /// `--po-editable-table-border` / `-cell-border`.
    pub border: Rgba,
    pub cell_border: Rgba,
    /// `--po-editable-table-radius` / `-row-min-height` / `-cell-padding`.
    pub radius: f32,
    pub row_min_height: f32,
    pub cell_padding: Edges,
    /// `--po-editable-table-handle-gutter` / `-action-gutter`.
    pub handle_gutter: f32,
    pub action_gutter: f32,
    /// The add rails (`--po-editable-table-structure-*`).
    pub structure_background: Rgba,
    pub structure_hover_background: Rgba,
    pub structure_hover_border: Rgba,
    pub structure_hover_color: Rgba,
    /// `--po-editable-table-cell-focus-ring` and its stroke.
    pub focus_ring: Rgba,
    pub focus_stroke: f32,
    /// Grips: the face (`--po-editable-table-handle-background`, the border
    /// tint over the editor base, rim included), its dots and their hover.
    pub handle_background: Rgba,
    pub handle_color: Rgba,
    pub handle_hover_color: Rgba,
    /// `--po-editable-table-selection-border` / `-stroke`: structural
    /// selection, pressed grips, drop indicator.
    pub selection_border: Rgba,
    pub selection_stroke: f32,
    /// `--po-accent`: the column resize rail.
    pub accent: Rgba,
}

impl EditableTableStyle {
    /// At the table's font size (`em` lengths).
    pub fn resolve(t: &Tokens, size: f32) -> Self {
        let editor = t.style.surface_editor;
        Self {
            border: t.editable.border,
            cell_border: t.editable.cell_border,
            radius: t.editable.radius.at(size),
            row_min_height: t.editable.row_min_height,
            cell_padding: crate::file_bench::tokens::edges(t.editable.cell_padding, size),
            handle_gutter: t.editable.handle_gutter,
            action_gutter: t.editable.action_gutter,
            structure_background: t.editable.structure_background,
            structure_hover_background: t.editable.structure_hover_background,
            structure_hover_border: t.editable.structure_hover_border,
            structure_hover_color: t.editable.structure_hover_color,
            focus_ring: t.editable.focus_ring,
            focus_stroke: t.editable.selection_stroke,
            handle_background: over(t.editable.handle_border, editor),
            handle_color: t.editable.handle_color,
            handle_hover_color: t.style.text,
            selection_border: t.editable.selection_border,
            selection_stroke: t.editable.selection_stroke,
            accent: t.style.accent,
        }
    }
}
