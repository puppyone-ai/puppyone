//! Default's full light and dark values live in palette.rs. For a sparse
//! style you can omit that module and set only the fields you want.
use po_ui_templates::theme::*;

#[path = "palette.rs"]
mod palette;

pub fn theme(t: &mut Theme) {
    palette::apply(t, is_dark(), rgba);
    // Set base colours and any explicit roles before deriving missing ones.
    // Example override: t.style.sidebar_divider = Some(rgba(0xff775599));
    palette::derived(&mut t.style, is_dark(), mix, rgba(0));
}
