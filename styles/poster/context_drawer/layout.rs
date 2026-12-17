use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    let dark = po_ui_templates::is_dark();
    context_drawer()
        .child(
            drawer_header()
                .pl(px(11.))
                .pr(px(5.))
                .gap(px(5.))
                .bg(rgb(if dark { 0x1a1a1a } else { 0xffffff }))
                .border_b(px(2.))
                .border_color(rgba(if dark { 0xf4f1e8ff } else { 0x0a0a0aff })),
        )
        .child(active_surface())
}
