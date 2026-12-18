use gpui_kit::{Styled, px};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    context_drawer()
        .child(
            drawer_header()
                .pl(px(10.))
                .pr(px(8.))
                .gap(px(6.))
                .border_b_1(),
        )
        .child(active_surface())
}
