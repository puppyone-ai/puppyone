use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |day, night| rgb(if dark { night } else { day });
    chat_card()
        .selected_bg(c(0xfbf8f1, 0x252019))
        .selected_text_color(c(0xb0412c, 0xe5806a))
        .flex_row()
        .items_center()
        .h(px(34.))
        .px(px(8.))
        .gap(px(10.))
        .rounded(px(0.))
        .child(agent_icon().w(px(16.)))
        .child(chat_title().font_family("Georgia").text_size(px(15.)))
        .child(running_indicator().text_color(c(0xb0412c, 0xe5806a)))
        .child(unread_indicator())
}
