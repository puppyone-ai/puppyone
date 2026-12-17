use gpui_kit::{Styled, px, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    files_page()
        .child(
            files_toolbar()
                .px(px(6.))
                .gap(px(2.))
                .border_b(px(1.))
                .border_color(rgba(if dark { 0x8cf5a848 } else { 0x1e7a3340 })),
        )
        .child(file_viewport())
}
