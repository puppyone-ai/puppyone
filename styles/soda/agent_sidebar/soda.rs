//! Soda: the sidebar is a slice of the candy wallpaper.
use gpui_kit::{Styled, px};
use po_ui_templates::sidebar::*;

pub fn view() -> Sidebar {
    sidebar()
        .plain_controls()
        .flex()
        .flex_col()
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(computer_grid().gap(px(4.)))
        .child(
            machine_header()
                .h(px(32.))
                .after_title([More])
                .trailing([NewChat]),
        )
        .child(search_box())
        .child(chat_list(SelectedMachine, SingleLine).flex_1())
        .child(account_footer())
}
