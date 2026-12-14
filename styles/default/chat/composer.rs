use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    composer()
        .rounded(px(8.))
        .border_1()
        .child(attachments())
        .child(text_editor().px(px(10.)).pt(px(12.)).pb(px(6.)))
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap(px(2.))
                .pt(px(2.))
                .pb(px(6.))
                .px(px(6.))
                .child(leading_actions())
                .child(spacer())
                .child(model_picker())
                .child(primary_action()),
        )
}
