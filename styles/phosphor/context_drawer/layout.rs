use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    context_drawer()
        .child(
            drawer_header()
                .pl(px(8.))
                .pr(px(3.))
                .gap(px(3.))
                .bg(rgb(if dark { 0x0b140e } else { 0xf5f8f3 }))
                .border_b(px(1.))
                .border_color(rgba(if dark { 0x8cf5a848 } else { 0x1e7a3340 })),
        )
        .child(active_surface())
}
