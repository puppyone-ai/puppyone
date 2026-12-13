//! Hand-built station mark, tuning meter and native navigation.
use gpui_kit::{Styled, base::StyledExt, px, rgb, rgba};
use po_ui_templates::sidebar::*;

fn station() -> Sidebar {
    let mark = stack().flex().flex_row().items_center().gap_1();
    let mut meter = mark;
    for (i, h) in [7., 18., 12., 26., 33., 18., 9.].into_iter().enumerate() {
        meter = meter.child(
            stack()
                .flex_col()
                .w(px(3.))
                .h(px(h))
                .rounded_full()
                .bg(if i < 4 { rgb(0xff5083) } else { rgb(0x53fdf5) }),
        );
    }
    stack()
        .flex()
        .flex_col()
        .px_4()
        .py_3()
        .gap_2()
        .child(
            stack()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("霓虹電台")
                        .font_bold()
                        .text_size(px(31.))
                        .line_height(px(40.))
                        .text_color(rgb(0xfff2ce)),
                )
                .child(meter),
        )
        .child(
            stack()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("A F T E R G L O W")
                        .font_bold()
                        .text_size(px(11.))
                        .text_color(rgb(0x6dfbff)),
                )
                .child(
                    text(" FM 88.4 ")
                        .font_bold()
                        .text_size(px(10.))
                        .px_1()
                        .py_1()
                        .rounded_sm()
                        .bg(rgb(0xff5682))
                        .text_color(rgb(0x170a22)),
                ),
        )
}
pub fn view() -> Sidebar {
    sidebar()
        .bg(rgb(0x0a0820))
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(station())
        .child(
            machine_header()
                .h_10()
                .after_title([])
                .trailing([Search, More, NewChat])
                .trailing_gap(px(9.)),
        )
        .child(search_box())
        .child(chat_list(SelectedMachine, TwoLine).flex_1())
        .child(
            stack()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px_3()
                .py_2()
                .child(
                    text("●  接收站")
                        .text_color(rgb(0x78fff5))
                        .text_size(px(11.))
                        .font_bold(),
                )
                .child(
                    text("S T A T I O N S")
                        .text_size(px(10.))
                        .text_color(rgba(0xffeff5df)),
                ),
        )
        .child(computer_grid().gap_2())
        .child(account_footer())
}
