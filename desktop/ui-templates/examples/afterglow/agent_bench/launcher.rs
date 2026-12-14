use gpui_kit::{Styled, base::StyledExt, px, rgb, rgba};
use po_ui_templates::surface::*;
pub fn view() -> Widget {
    launcher()
        .gap_3()
        .child(
            text("A F T E R G L O W   /   88.4")
                .font_bold()
                .text_size(px(22.))
                .text_color(rgb(0xffedb6))
                .bg(rgba(0x130c30e0))
                .rounded_lg()
                .p_3(),
        )
        .child(launcher_body())
}
