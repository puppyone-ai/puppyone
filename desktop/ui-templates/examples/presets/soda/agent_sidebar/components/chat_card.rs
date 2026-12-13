//! Taller, rounder rows; each Agent mark sits on a pastel tile.
use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |day, night| rgb(if dark { night } else { day });
    chat_card()
        .selected_bg(rgba(if dark { 0xffffff1a } else { 0xffffffeb }))
        .selected_text_color(c(0x2a2340, 0xffffff))
        .flex_row()
        .bg(rgba(0))
        .items_center()
        .h(px(38.))
        .gap(px(10.))
        .px(px(8.))
        .rounded(px(14.))
        .child(agent_icon().size(px(20.)).rounded_full().bg(if dark {
            rgba(0xa08cff33)
        } else {
            rgba(0xffffffcc)
        }))
        .child(chat_title().text_color(rgb(if dark { 0xeee9ff } else { 0x2a2340 })))
        .child(running_indicator().text_color(rgb(if dark { 0xff9f5a } else { 0xff8a3d })))
        .child(unread_indicator().text_color(rgb(if dark { 0xb39dff } else { 0x7b5cff })))
}
