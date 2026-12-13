use gpui_kit::{Styled, rgb};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    composer()
        .rounded_xl()
        .border_1()
        .border_color(rgb(0x5e8b9d))
        .child(attachments())
        .child(
            stack()
                .flex_row()
                .items_center()
                .child(model_picker())
                .child(spacer())
                .child(leading_actions()),
        )
        .child(
            stack()
                .flex_row()
                .items_center()
                .child(text_editor())
                .child(primary_action()),
        )
}
