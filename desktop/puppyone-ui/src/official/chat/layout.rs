use puppyone_ui::prelude::*;

pub fn view(cx: &Ui, id: SessionId) -> View {
    column()
        .size_full()
        .child(cx.task_bar(id))
        .child(cx.status_region(id))
        .child(
            cx.chat_stream(id)
                .column_width(px(680.))
                .gutter(px(24.))
                .flex_1(),
        )
        .child(cx.composer(id).max_w(px(680.)).mx_auto().mb(px(20.)))
}
