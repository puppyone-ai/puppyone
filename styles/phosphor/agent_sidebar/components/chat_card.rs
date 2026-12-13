use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |day, night| rgb(if dark { night } else { day });
    chat_card()
        .selected_bg(c(0x13401e, 0x8cf5a8))
        .selected_text_color(c(0xeef3eb, 0x060907))
        .flex_row()
        .items_center()
        .h(px(34.))
        .px(px(8.))
        .gap(px(10.))
        .rounded(px(0.))
        .child(agent_icon().w(px(16.)))
        .child(chat_title().font_family("Menlo").text_size(px(13.)))
        .child(running_indicator().text_color(c(0xeef3eb, 0x060907)))
        .child(unread_indicator())
}
