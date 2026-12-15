use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    session_menu()
        .column_width(px(308.))
        .menu_height(px(340.))
        .gap(px(4.))
        .child(provider_rail().w(px(48.)).p(px(8.)))
        .child(provider_button().size(px(32.)).rounded(px(8.)))
}
