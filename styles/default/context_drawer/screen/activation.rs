use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    screen_activation()
        .items_center()
        .justify_center()
        .p(px(24.))
        .gap(px(12.))
        .child(notice_icon())
        .child(notice_title())
        .child(notice_detail())
        .child(notice_action())
        .child(notice_error())
}
