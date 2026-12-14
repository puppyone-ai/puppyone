//! Studio: one dense line per chat, its time on the right.
use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |light: u32, dark_: u32| rgb(if dark { dark_ } else { light });
    chat_card()
        .selected_bg(c(0xe8e8e6, 0x1c1e22))
        .selected_text_color(c(0x111111, 0xf0f1f3))
        .flex_row()
        .items_center()
        .h(px(28.))
        .gap(px(8.))
        .px(px(8.))
        .rounded(px(4.))
        .child(agent_icon().w(px(16.)))
        .child(
            chat_title()
                .text_size(px(13.))
                .text_color(c(0x1b1c1e, 0xd6d8dc)),
        )
        .child(running_indicator().text_color(c(0xf26b12, 0xfa7a22)))
        .child(unread_indicator().text_color(c(0x1b1c1e, 0xd6d8dc)))
        .child(
            timestamp()
                .text_size(px(11.))
                .text_color(c(0xa4a7ac, 0x545860)),
        )
}
