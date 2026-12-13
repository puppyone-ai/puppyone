use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |day, night| rgb(if dark { night } else { day });
    chat_card()
        .selected_bg(c(0x0a0a0a, 0xffd83a))
        .selected_text_color(c(0xffd83a, 0x0a0a0a))
        .flex_row()
        .items_center()
        .h(px(34.))
        .px(px(8.))
        .gap(px(10.))
        .rounded(px(0.))
        .child(agent_icon().w(px(16.)))
        .child(
            chat_title()
                .font_weight(gpui_kit::FontWeight::BOLD)
                .text_size(px(14.)),
        )
        .child(running_indicator().text_color(c(0xffd83a, 0x0a0a0a)))
        .child(unread_indicator())
}
