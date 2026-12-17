use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    context_drawer()
        .child(
            drawer_header()
                .pl(px(10.))
                .pr(px(4.))
                .gap(px(4.))
                .bg(rgb(if dark { 0x1a1c1f } else { 0xffffff }))
                .border_b(px(1.))
                .border_color(rgba(if dark { 0xffffff20 } else { 0x1b1c1e25 })),
        )
        .child(active_surface())
}
