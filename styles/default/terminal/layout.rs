use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    terminal_page().child(terminal_grid().pt(px(14.)).pb(px(16.)).pl(px(16.)))
}
