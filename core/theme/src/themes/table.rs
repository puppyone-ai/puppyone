//! The `table` section: how the table viewer (CSV) reads a sheet. Unset
//! keys follow the theme's colours the way Neutral's do.
use super::section::{
    Ref::{Own, Style as S},
    Rule::{self, Mix, Same},
    section,
};
use crate::file::Appearance;

section! {
    /// Everything the table viewer reads, for one theme and appearance.
    Table, TableOverrides {
        surface_background: Color = "surface.background",
        surface_color: Color = "surface.color",
        selection_bg: Color = "selection.bg",
        selection_inactive_bg: Color = "selection.inactive.bg",
        background: Color = "background",
        border: Color = "border",
        cell_border: Color = "cell.border",
        header_background: Color = "header.background",
        sticky_header_background: Color = "sticky.header.background",
        record_index_background: Color = "record.index.background",
        cell_focus_ring: Color = "cell.focus.ring",
        radius: Length = "radius",
    }
    scaled {}
}

const RULES: &[(&str, Rule)] = &[
    ("surface.background", Same(S("surface.editor"))),
    ("surface.color", Same(S("text"))),
    ("selection.bg", Same(S("text.selection.bg"))),
    (
        "selection.inactive.bg",
        Same(S("text.selection.inactive.bg")),
    ),
    ("border", Same(S("divider"))),
    ("cell.border", Same(Own("border"))),
    (
        "header.background",
        Mix(&[(S("text"), 0.03), (S("surface.editor"), 0.97)]),
    ),
    ("sticky.header.background", Same(Own("header.background"))),
    (
        "record.index.background",
        Mix(&[(S("control"), 0.18), (S("surface.editor"), 0.82)]),
    ),
];

/// The rule for `key`, if it follows other values (the same in both
/// appearances).
pub fn rule(key: &str, _appearance: Appearance) -> Option<Rule> {
    RULES.iter().find(|(k, _)| *k == key).map(|(_, r)| *r)
}
