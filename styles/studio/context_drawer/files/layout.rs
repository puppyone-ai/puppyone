use gpui_kit::{Styled, px, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    files_page()
        .child(
            files_toolbar()
                .px(px(8.))
                .gap(px(3.))
                .border_b(px(1.))
                .border_color(rgba(if dark { 0xffffff20 } else { 0x1b1c1e25 })),
        )
        .child(file_viewport())
}
