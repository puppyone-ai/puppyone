use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    markdown()
        .child(paragraph().font_family("SF Pro Rounded"))
        .child(
            heading()
                .font_family("SF Pro Rounded")
                .text_color(rgb(if dark { 0xb39dff } else { 0x6a4cff })),
        )
        .child(
            quote()
                .font_family("SF Pro Rounded")
                .text_color(rgb(if dark { 0xb39dff } else { 0x7b5cff })),
        )
        .child(code_block().rounded(px(14.)).bg(if dark {
            rgba(0xffffff0f)
        } else {
            rgb(0xf3f0ff).into()
        }))
        .child(table().rounded(px(14.)))
}
