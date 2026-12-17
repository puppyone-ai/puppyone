use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    context_drawer()
        .child(
            drawer_header()
                .pl(px(11.))
                .pr(px(6.))
                .gap(px(6.))
                .bg(rgb(if dark { 0x1d2723 } else { 0xf8faf9 }))
                .border_b(px(1.))
                .border_color(rgba(if dark { 0x80ceb630 } else { 0x2e7d6b30 })),
        )
        .child(active_surface())
}
