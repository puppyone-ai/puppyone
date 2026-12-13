use gpui_kit::{Styled, base::StyledExt, px, rgb, rgba};
use po_ui_templates::surface::*;
fn meter() -> Panel {
    let mut row = stack().flex_row().items_center().gap_1();
    for (i, h) in [
        6., 10., 21., 34., 15., 27., 9., 19., 39., 22., 31., 16., 7., 11., 21., 31., 24., 12., 8.,
    ]
    .into_iter()
    .enumerate()
    {
        row = row.child(
            stack()
                .flex_col()
                .rounded_full()
                .w(px(4.))
                .h(px(h))
                .bg(if i % 5 < 2 {
                    rgb(0xff698f)
                } else {
                    rgb(0x5cfff3)
                }),
        );
    }
    row
}
fn stat(name: &str, count: Panel) -> Panel {
    stack()
        .flex_row()
        .gap_2()
        .child(text(name).text_color(rgb(0xccdcf7)))
        .child(count.font_bold().text_color(rgb(0xffdb77)))
}
pub fn view() -> Panel {
    panel()
        .items_center()
        .justify_center()
        .bg(rgb(0x091632))
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(
            stack()
                .flex_col()
                .items_center()
                .gap_3()
                .p_5()
                .rounded_xl()
                .border_1()
                .border_color(rgb(0x4affe7))
                .bg(rgba(0x070e27de))
                .child(meter())
                .child(
                    text("夜 航   /   F M   8 8 . 4")
                        .font_bold()
                        .text_size(px(14.))
                        .text_color(rgb(0x84fff2)),
                )
                .child(
                    local_time()
                        .font_bold()
                        .text_size(px(48.))
                        .text_color(rgb(0xffefc2)),
                )
                .child(
                    stack()
                        .flex_row()
                        .gap_4()
                        .child(stat("运行中", running_count()))
                        .child(stat("待响应", waiting_count())),
                )
                .child(new_chat_button()),
        )
}
