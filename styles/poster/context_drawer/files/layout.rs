use gpui_kit::{Styled, px, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    files_page()
        .child(
            files_toolbar()
                .px(px(9.))
                .gap(px(4.))
                .border_b(px(1.))
                .border_color(rgba(if dark { 0xf4f1e8ff } else { 0x0a0a0aff })),
        )
        .child(file_viewport())
}
