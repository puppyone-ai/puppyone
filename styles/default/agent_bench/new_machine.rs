use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    new_machine()
        .column_width(px(432.))
        .rounded(px(14.))
        .pt(px(14.))
        .pb(px(18.))
        .child(machine_header().px(px(18.)))
        .child(machine_hero().pt(px(12.)).pb(px(4.)))
        .child(machine_body().px(px(18.)))
}
