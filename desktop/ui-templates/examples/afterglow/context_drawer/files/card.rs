use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    file_card()
        .hover_bg(rgba(0x4b377edd))
        .selected_bg(rgba(0x64418fda))
        .w(px(100.))
        .h(px(70.))
        .flex_col()
        .gap(px(1.))
        .px_2()
        .justify_center()
        .bg(rgba(0x30254aba))
        .rounded_lg()
        .child(file_icon().w(px(25.)))
        .child(file_name().text_size(px(12.)).text_color(rgb(0xfff1d6)))
        .child(file_info().text_size(px(10.)).text_color(rgb(0x89dfee)))
}
