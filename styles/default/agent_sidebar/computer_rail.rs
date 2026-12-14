use gpui_kit::{Styled, px};
use po_ui_templates::sidebar::*;

pub fn view() -> Sidebar {
    sidebar()
        .flex()
        .flex_col()
        .child(
            stack()
                .flex()
                .flex_row()
                .flex_1()
                .child(computer_rail())
                .child(
                    stack()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .child(
                            machine_header()
                                .h(px(32.))
                                .after_title([More])
                                .trailing([Search, NewChat]),
                        )
                        .child(search_box())
                        .child(chat_list(SelectedMachine, SingleLine).flex_1()),
                ),
        )
        .child(account_footer())
}
