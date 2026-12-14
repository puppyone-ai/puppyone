use gpui_kit::{Styled, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    screen_activation()
        .items_center()
        .justify_center()
        .gap_3()
        .p_3()
        .child(wallpaper("wallpaper.jpg").size_full())
        .bg(rgba(0x0d0c24d9))
        .child(text("UPLINK  /  连接").text_color(rgb(0xffca87)))
        .child(notice_icon())
        .child(notice_title())
        .child(notice_detail())
        .child(notice_error())
        .child(notice_action().rounded_lg())
}
