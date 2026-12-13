// Same artwork and same native controls. The Rust composition is different.
use gpui_kit::{Styled, base::StyledExt, px, rgb, rgba};
use po_ui_templates::sidebar::*;

pub fn view() -> Sidebar {
    let mint = rgb(0x82ffdd);
    let stamp = text("SL")
        .size_12()
        .rounded(px(9.))
        .bg(mint)
        .font_black()
        .text_size(px(23.))
        .text_color(rgb(0x0a1835));
    let title = stack()
        .flex_col()
        .gap_1()
        .child(
            text("S U N S E T    L I N E")
                .text_color(mint)
                .text_size(px(10.))
                .font_bold(),
        )
        .child(
            text("落日海岸线")
                .text_color(rgb(0xfffff8))
                .text_size(px(24.))
                .font_bold(),
        );

    sidebar()
        .bg(rgb(0x0a1835))
        .child(wallpaper("wallpaper.jpg").size_full())
        .child(
            stack()
                .flex_row()
                .items_center()
                .gap_3()
                .p_4()
                .bg(rgba(0x08142e70))
                .child(stamp)
                .child(title),
        )
        .child(search_box())
        .child(chat_list(SelectedMachine, SingleLine).flex_1())
        .child(
            machine_header()
                .h_10()
                .after_title([More])
                .trailing([NewChat, Search])
                .trailing_gap(px(8.)),
        )
        .child(computer_grid().gap_1())
        .child(account_footer())
}
