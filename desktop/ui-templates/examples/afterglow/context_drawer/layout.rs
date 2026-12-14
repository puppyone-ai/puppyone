use gpui_kit::{Styled, px, rgb, rgba};
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    context_drawer()
        .bg(rgb(0x100c20))
        .gap(px(5.))
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .bg(rgba(0x120d28df))
                .child(computer_icon())
                .child(computer_name().text_color(rgb(0xffe5b0)))
                .child(online_indicator())
                .child(spacer())
                .child(more_button())
                .child(collapse_button()),
        )
        .child(active_surface().flex_1())
        .child(
            stack()
                .flex_row()
                .items_center()
                .justify_center()
                .p_1()
                .bg(rgba(0x161431ec))
                .child(files_button())
                .child(screen_button())
                .child(history_button())
                .child(settings_button()),
        )
}
