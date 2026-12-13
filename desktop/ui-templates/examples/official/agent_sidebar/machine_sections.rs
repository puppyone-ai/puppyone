use gpui_kit::Styled;
use po_ui_templates::sidebar::*;

pub fn view() -> Sidebar {
    sidebar()
        .flex()
        .flex_col()
        .child(new_chat_row())
        .child(search_box())
        .child(chat_list(MachineSections, SingleLine).flex_1())
        .child(account_footer())
}
