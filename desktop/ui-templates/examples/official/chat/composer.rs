use gpui_kit::Styled;
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    composer().child(attachments()).child(text_editor()).child(
        stack()
            .flex_row()
            .items_center()
            .child(leading_actions())
            .child(spacer())
            .child(model_picker())
            .child(primary_action()),
    )
}
