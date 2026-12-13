use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    chat_card()
        .flex_row()
        .items_center()
        .h(px(58.))
        .gap(px(6.))
        .px(px(7.))
        .bg(rgba(0x110b2390))
        .rounded_lg()
        .child(agent_icon().w(px(20.)))
        .child(
            stack()
                .flex_col()
                .gap(px(2.))
                .child(chat_title().text_color(rgb(0xffefdc)).text_size(px(13.)))
                .child(
                    stack()
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .child(running_indicator().text_color(rgb(0x52efe5)))
                        .child(unread_indicator().text_color(rgb(0xff5686)))
                        .child(timestamp().text_size(px(10.)).text_color(rgb(0x6ce7ec)))
                        .child(chat_subtitle().text_size(px(10.)).text_color(rgb(0xc9accf))),
                ),
        )
        .child(more_button())
}
