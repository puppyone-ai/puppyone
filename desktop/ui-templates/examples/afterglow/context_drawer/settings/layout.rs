use gpui_kit::{Styled, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    settings_page()
        .p_2()
        .gap_2()
        .bg(rgb(0x140f26))
        .child(text("DEVICE  /  设备").text_color(rgb(0x78f7db)))
        .child(appearance_settings())
        .child(file_preferences())
        .child(computer_details())
        .child(computer_actions())
        .child(delete_computer())
}
