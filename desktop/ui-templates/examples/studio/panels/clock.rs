use gpui_kit::{Styled, base::StyledExt, px, rgb};
use po_ui_templates::surface::*;
fn metric(label: &str, value: Panel) -> Panel {
    stack()
        .flex_row()
        .gap_2()
        .child(text(label).text_color(rgb(0xc2d5df)))
        .child(value.text_color(rgb(0x82dcca)))
}
pub fn view() -> Widget {
    panel()
        .items_center()
        .justify_center()
        .bg(rgb(0x101b2d))
        .gap_3()
        .child(text("L O C A L   T I M E").text_color(rgb(0x82dcca)))
        .child(
            local_time()
                .font_bold()
                .text_size(px(48.))
                .text_color(rgb(0xfff2d9)),
        )
        .child(toggle_details())
        .child(
            details()
                .gap_1()
                .child(metric("Running", running_count()))
                .child(metric("Waiting", waiting_count())),
        )
        .child(new_chat_button())
}
