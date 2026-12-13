//! A pill-round card with a round violet send button.
use gpui_kit::{Styled, px, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    let c = |light: u32, dark_: u32| rgb(if dark { dark_ } else { light });
    composer()
        .rounded(px(24.))
        .bg(c(0xffffff, 0x30284c))
        .border_1()
        .border_color(c(0xe6dfff, 0x3d3460))
        .child(attachments())
        .child(text_editor())
        .child(
            stack()
                .flex_row()
                .items_center()
                .child(leading_actions())
                .child(spacer())
                .child(model_picker())
                .child(
                    primary_action()
                        .size(px(34.))
                        .rounded_full()
                        .bg(c(0x7b5cff, 0x8f74ff))
                        .text_color(rgb(0xffffff))
                        .running_bg(c(0xff8a3d, 0xff9f5a))
                        .busy_bg(c(0xb9a8ff, 0x5a4a9e))
                        .disabled_bg(c(0xe6e0ff, 0x3b3360)),
                ),
        )
}
