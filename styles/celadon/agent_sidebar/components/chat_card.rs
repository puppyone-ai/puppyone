use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |day, night| rgb(if dark { night } else { day });
    chat_card()
        .selected_bg(c(0xf8faf9, 0x1d2723))
        .selected_text_color(c(0x1d2a25, 0xdce8e2))
        .flex_row()
        .items_center()
        .h(px(34.))
        .px(px(8.))
        .gap(px(10.))
        .rounded(px(10.))
        .child(agent_icon().w(px(16.)))
        .child(chat_title().text_size(px(14.)))
        .child(running_indicator().text_color(c(0x1d2a25, 0xdce8e2)))
        .child(unread_indicator())
}
