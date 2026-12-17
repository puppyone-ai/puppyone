use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    files_page()
        .child(files_toolbar().px(px(6.)).gap(px(2.)))
        .child(file_viewport())
}
