use gpui_kit::{Styled, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    history_record()
        .flex_row()
        .items_center()
        .gap_1()
        .px_1()
        .rounded_lg()
        .bg(rgba(0x422c675f))
        .child(record_status().text_color(rgb(0x62f6dd)))
        .child(record_title().text_color(rgb(0xfff1ce)))
        .child(record_meta())
}
