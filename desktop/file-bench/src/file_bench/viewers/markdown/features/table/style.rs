//! Table presentation (markdown-table-widget.css with the editable-table
//! contract resolved on `.cm-md-table-widget-wrap`).
use crate::file_bench::{
    engines::table::style::EditableTableStyle,
    tokens::Tokens,
    engines::view::style::{Edges, Face, LineHeight, TextStyle},
};
use gpui::Rgba;

#[derive(Clone, Debug, PartialEq)]
pub struct TableStyle {
    /// `--po-md-table-color`: table lines in source mode.
    pub color: Rgba,
    /// `--po-md-table-header-color` / `-body-color` / `-header-weight`.
    pub header_color: Rgba,
    pub body_color: Rgba,
    pub header_weight: f32,
    /// `--po-md-table-font-size` / `-line-height`.
    pub size: f32,
    pub line_height: f32,
    /// `--po-md-table-font`.
    pub face: Face,
    /// `--po-md-table-background` / `-header-background`.
    pub background: Rgba,
    pub header_background: Rgba,
    /// `--po-md-table-border` / `-cell-border` / `-cell-padding`.
    pub border: Rgba,
    pub cell_border: Rgba,
    pub cell_padding: Edges,
    /// `--po-editable-table-handle-gutter` / `-action-gutter`.
    pub handle_gutter: f32,
    pub action_gutter: f32,
    /// `.cm-md-table-widget-wrap { padding-block: 0 18px }`.
    pub wrap_bottom: f32,
    /// `--po-editable-table-radius` / `-row-min-height`.
    pub radius: f32,
    pub row_min_height: f32,
    /// `--po-editable-table-structure-background`.
    pub structure_background: Rgba,
    /// `--cm-md-table-document-selection`: the block-selected frame.
    pub document_selection: Rgba,
    pub document_selection_inactive: Rgba,
    /// The shared editable-table contract (rails, grips, selection).
    pub editable: EditableTableStyle,
}

impl TableStyle {
    pub fn resolve(t: &Tokens, size: f32) -> Self {
        let table = t.md.table_font_size.at(size);
        Self {
            color: t.md.table_color,
            header_color: t.md.table_header_color,
            body_color: t.md.table_body_color,
            header_weight: t.md.table_header_weight,
            size: table,
            line_height: t.md.table_line_height,
            face: Face::of(&t.md.table_font),
            background: t.md.table_background,
            header_background: t.md.table_header_background,
            border: t.md.table_border,
            cell_border: t.md.table_cell_border,
            cell_padding: crate::file_bench::tokens::edges(t.md.table_cell_padding, table),
            handle_gutter: t.editable.handle_gutter,
            action_gutter: t.editable.action_gutter,
            wrap_bottom: 18.,
            radius: t.editable.radius.at(table),
            row_min_height: t.editable.row_min_height,
            structure_background: t.editable.structure_background,
            document_selection: t.md.selection_bg,
            document_selection_inactive: t.md.selection_inactive_bg,
            editable: EditableTableStyle::resolve(t, table),
        }
    }

    /// Cell text (`th` takes the header colour and weight).
    pub fn cell_text(&self, header: bool, weight: f32) -> TextStyle {
        let text = TextStyle {
            size: self.size,
            weight,
            italic: false,
            mono: false,
            color: self.body_color,
            tabular: false,
            line_height: LineHeight::Factor(self.line_height),
            face: self.face,
        };
        if header {
            TextStyle {
                weight: self.header_weight,
                color: self.header_color,
                ..text
            }
        } else {
            text
        }
    }
}
