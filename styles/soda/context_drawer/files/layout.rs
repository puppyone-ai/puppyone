use gpui_kit::{Styled, px, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    files_page()
        .child(
            files_toolbar()
                .px(px(10.))
                .gap(px(6.))
                .border_b(px(1.))
                .border_color(rgba(if dark { 0xc8b4ff34 } else { 0x694cd337 })),
        )
        .child(file_viewport())
}
