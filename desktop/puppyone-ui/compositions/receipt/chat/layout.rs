use puppyone_ui::prelude::*;

pub fn view(cx: &Ui, id: SessionId) -> View {
    let pad = column()
        .p(px(14.))
        .gap(px(12.))
        .bg(rgba(0xdd9e4022))
        .child(text("NEXT ORDER").text_size(px(12.)).bold())
        .child(cx.composer(id));
    let body = if cx.width() >= 850. {
        row()
            .gap(px(18.))
            .child(
                cx.chat_stream(id)
                    .column_width(px(520.))
                    .gutter(px(16.))
                    .flex_1(),
            )
            .child(pad.w(px(340.)))
    } else {
        column()
            .child(cx.chat_stream(id).gutter(px(12.)).flex_1())
            .child(pad)
    };
    column()
        .size_full()
        .child(cx.task_bar(id))
        .child(cx.status_region(id))
        .child(body.flex_1())
}
