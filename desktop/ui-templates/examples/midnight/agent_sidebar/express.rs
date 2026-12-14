//! This composition lives entirely in the template. Only the image is a sibling file.
use gpui_kit::{Styled, base::StyledExt, px, rgb, rgba};
use po_ui_templates::sidebar::*;

// This component belongs to the author. It needs no registration in PuppyOne.
fn route_badge(number: &str) -> Sidebar {
    text(number)
        .size_10()
        .rounded_full()
        .border_2()
        .border_color(rgb(0xff865c))
        .bg(rgba(0x071634ab))
        .text_color(rgb(0xfff3d9))
        .text_size(px(17.))
        .font_bold()
}

pub fn view() -> Sidebar {
    let cream = rgb(0xfff3d9);
    let coral = rgb(0xff865c);
    let title = stack()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            text("夜行特急")
                .text_size(px(32.))
                .line_height(px(40.))
                .font_bold()
                .text_color(cream),
        )
        .child(
            stack()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(stack().flex_row().w_4().h(px(3.)).bg(coral))
                .child(
                    text("N I G H T   E X P R E S S")
                        .text_size(px(10.))
                        .font_bold()
                        .text_color(cream),
                ),
        );
    sidebar()
        .bg(rgb(0x08142e))
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(
            stack()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_4()
                .py_3()
                .child(title)
                .child(route_badge("07")),
        )
        .child(
            machine_header()
                .h_10()
                .after_title([])
                .trailing([Search, More, NewChat])
                .trailing_gap(px(8.)),
        )
        .child(search_box())
        .child(chat_list(SelectedMachine, TwoLine).flex_1())
        .child(computer_grid().gap_2())
        .child(account_footer())
}
