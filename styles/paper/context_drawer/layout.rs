use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    context_drawer()
        .child(
            drawer_header()
                .pl(px(12.))
                .pr(px(6.))
                .gap(px(6.))
                .bg(rgb(if dark { 0x26211b } else { 0xfbf8f1 }))
                .border_b(px(1.))
                .border_color(rgba(if dark { 0xe9d6b439 } else { 0x55331c37 })),
        )
        .child(active_surface())
}
