use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    launcher()
        .gap_2()
        .child(
            text("N I G H T    S H I F T")
                .text_size(px(16.))
                .text_color(rgb(0xff986c)),
        )
        .child(launcher_body())
}
