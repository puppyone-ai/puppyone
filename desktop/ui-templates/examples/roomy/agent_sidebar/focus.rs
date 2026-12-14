//! An extra view using only public controls. Compile in an author workspace.
use gpui_kit::{Styled, px};
use po_ui_templates::sidebar::*;

pub fn view() -> Sidebar {
    sidebar()
        .flex()
        .flex_col()
        .child(
            machine_header()
                .h_10()
                .after_title([])
                .trailing([NewChat, More])
                .trailing_gap(px(8.)),
        )
        .child(search_box())
        .child(chat_list(SelectedMachine, SingleLine).flex_1())
        .child(computer_grid().gap_2())
        .child(account_footer())
}
