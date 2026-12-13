use puppyone_ui::prelude::*;

pub fn view(cx: &Ui) -> View {
    let dark = cx.is_dark();
    let ink = if dark { 0xf7ead7 } else { 0x53392f };
    let stubs = row()
        .gap(px(8.))
        .flex_wrap()
        .scroll_y()
        .h(px(64.))
        .children(cx.sessions().map(|s| {
            column()
                .p(px(7.))
                .w(px(152.))
                .gap(px(4.))
                .bg(if cx.active_chat_id() == Some(s.id()) {
                    rgba(0xe77c3f55)
                } else {
                    rgba(0xcc915529)
                })
                .hover_bg(rgba(0xe77c3f47))
                .on_click(cx.actions().open_chat(s.id()))
                .child(text(s.title()).bold().text_size(px(12.)))
                .child(text(s.project()).text_size(px(11.)))
        }));
    column()
        .size_full()
        .p(px(16.))
        .gap(px(10.))
        .bg(rgb(if dark { 0x2c2721 } else { 0xf1eadd }))
        .text_color(rgb(ink))
        .child(text("PUPPYONE    /    RECEIPTS").bold().text_size(px(16.)))
        .child(stubs)
        .child(cx.workbench().flex_1())
}
