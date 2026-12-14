use gpui_kit::{Styled, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    host_tools_page()
        .gap_1()
        .p_1()
        .bg(rgb(0x150b2d))
        .child(computer_name().text_color(rgb(0xffcd92)))
        .child(tool_launcher())
        .child(tool_viewport().flex_1())
        .child(tool_tabs())
}
