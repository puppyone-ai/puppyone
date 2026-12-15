use gpui_kit::{Styled, px};
use po_ui_templates::sidebar::*;

pub fn view() -> Sidebar {
    sidebar()
        .flex()
        .flex_col()
        .child(computer_grid().gap(px(4.)))
        .child(
            machine_header()
                .group_by_path()
                .h(px(32.))
                .title_size(px(12.5))
                .count_size(px(11.5))
                .after_title([More])
                .trailing([NewChat]),
        )
        .child(search_box())
        .child(chat_list(SelectedMachine, SingleLine).flex_1())
        .child(account_footer())
}
