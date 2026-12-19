//! The CSV viewer's presentation contract, typed (`csv-table-editor.css` and
//! the shared `editable-table.css`), over the theme's `table` section.
use crate::{
    file_bench::{
        engines::table::style::EditableTableStyle,
        tokens::{Tokens, over},
        engines::view::style::{Edges, LineHeight, TextStyle},
    },
    typography::Scale,
};
use gpui::Rgba;

/// `.csv-table-editor` content inset on every side (csv-table-editor.css).
const CONTENT_INSET: f32 = 32.;

#[derive(Clone, Debug, PartialEq)]
pub struct CsvTheme {
    pub dark: bool,
    pub scale: Scale,
    pub surface: Rgba,
    /// Body cells (`.csv-table-editor__body-cell input`).
    pub body: TextStyle,
    /// Header cells (`th input`: header colour and weight).
    pub header: TextStyle,
    /// Record numbers (`.csv-table-editor__record-index-label`).
    pub index: TextStyle,
    pub index_opacity: f32,
    pub index_background: Rgba,
    pub index_width: f32,
    pub header_background: Rgba,
    /// The shared editable-table contract (grid, rails, grips, selection).
    pub table: EditableTableStyle,
    pub inset: Edges,
    pub selection: Rgba,
    pub selection_inactive: Rgba,
    pub caret: Rgba,
    pub link: Rgba,
    pub control: Rgba,
    pub text_muted: Rgba,
}

impl CsvTheme {
    pub fn resolve(dark: bool, scale: Scale) -> Self {
        let t = Tokens::csv(dark, scale);
        let size = t.editable.font_size.at(16.);
        let line_height = LineHeight::Factor(t.editable.line_height);
        let body = TextStyle {
            size,
            weight: 400.,
            italic: false,
            mono: false,
            color: t.editable.body_color,
            tabular: false,
            line_height,
            face: Default::default(),
        };
        // Sticky cells layer their tint over the editor background so content
        // scrolling beneath never shows through.
        let editor = t.style.surface_editor;
        Self {
            dark,
            scale,
            surface: t.table.surface_background,
            header: TextStyle {
                weight: t.editable.header_font_weight,
                color: t.editable.header_color,
                ..body.clone()
            },
            // `.csv-table-editor__record-index` / `-label`: disabled text,
            // tabular numbers, the table size at `line-height: 1`.
            index: TextStyle {
                color: t.style.text_disabled,
                tabular: true,
                line_height: LineHeight::Factor(1.),
                ..body.clone()
            },
            index_opacity: 0.78,
            index_background: over(t.table.record_index_background, editor),
            index_width: t.editable.row_min_height,
            header_background: over(
                t.editable.sticky_header_background,
                editor,
            ),
            table: EditableTableStyle::resolve(t, size),
            inset: Edges::new(CONTENT_INSET, CONTENT_INSET, CONTENT_INSET, CONTENT_INSET),
            selection: t.table.selection_bg,
            selection_inactive: t.table.selection_inactive_bg,
            caret: t.style.text,
            link: t.style.accent,
            control: t.style.control,
            text_muted: t.style.text_muted,
            body,
        }
    }

    /// Apply right-drawer table proportions from `ReadingStyle.drawer`.
    pub fn apply_reading_style(&mut self, style: crate::file_bench::registry::ReadingStyle) {
        let Some(reading) = style.drawer else {
            return;
        };
        let d = reading.at(self.scale.index());
        self.body.size = d.table;
        self.header.size = d.table;
        self.header.weight = d.table_header_weight;
        self.index.size = d.meta;
        self.table.row_min_height = d.table_row;
        self.index_width = d.table_row;
        self.table.cell_padding = Edges::new(
            d.table_cell_y,
            d.table_cell_x,
            d.table_cell_y,
            d.table_cell_x,
        );
        self.inset = Edges::new(d.csv_inset, d.csv_inset, d.bottom, d.csv_inset);
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/editor/unit/po_file_bench/viewers/csv/theme.rs"]
mod unit_tests;
