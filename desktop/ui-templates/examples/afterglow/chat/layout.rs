use gpui_kit::{Styled, px, rgba};
use po_ui_templates::surface::*;
pub fn view() -> Widget {
    chat_page()
        .column_width(px(618.))
        .gutter(px(20.))
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(status_region())
        .child(
            stack()
                .flex_row()
                .child(transcript_region().flex_1())
                .child(task_bar()),
        )
        .child(empty_state().bg(rgba(0x100e2ccb)).rounded_xl())
        .child(dock())
}
