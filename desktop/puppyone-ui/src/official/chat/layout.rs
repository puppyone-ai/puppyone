use puppyone_ui::prelude::*;

pub fn view(cx: &Ui, id: SessionId) -> View {
    column()
        .size_full()
        .child(cx.task_bar(id))
        .child(cx.status_region(id))
        // Unspecified metrics inherit the active static chat/layout.rs.
        .child(cx.chat_stream(id).flex_1())
        .child(cx.composer(id).mx_auto())
}
