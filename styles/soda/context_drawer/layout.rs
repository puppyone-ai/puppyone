use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    context_drawer()
        .child(
            drawer_header()
                .pl(px(12.))
                .pr(px(7.))
                .gap(px(7.))
                .bg(rgb(if dark { 0x262040 } else { 0xffffff }))
                .border_b(px(1.))
                .border_color(rgba(if dark { 0xc8b4ff34 } else { 0x694cd337 })),
        )
        .child(active_surface())
}
