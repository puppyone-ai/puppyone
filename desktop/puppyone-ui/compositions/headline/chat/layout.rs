use puppyone_ui::prelude::*;

pub fn view(cx: &Ui, id: SessionId) -> View {
    let title = cx
        .sessions()
        .find(|s| Some(s.id()) == cx.active_chat_id())
        .map_or("PuppyOne", |s| s.title());
    let ink = rgb(if cx.is_dark() { 0xf0eee8 } else { 0x111111 });
    let tight = cx.width() < 960. || cx.height() < 640.;
    let size = if tight {
        32.
    } else {
        (cx.width() * 0.055).min(70.)
    };
    let rule = || div().h(px(2.)).bg(ink);
    let show = cx.height() > 460.;
    column()
        .size_full()
        .bg(rgb(if cx.is_dark() { 0x0e0e0e } else { 0xf3f1eb }))
        .child(cx.task_bar(id))
        .child(cx.status_region(id))
        .when(show, |d| {
            d.child(
                text(title)
                    .font_family("Helvetica Neue")
                    .bold()
                    .max_w(px(if tight { cx.width() } else { size * 8.6 }))
                    .text_size(px(size))
                    .text_color(ink)
                    .line_height(px(size * 0.98))
                    .line_clamp(if tight { 1 } else { 2 })
                    .mb(px(if tight { 12. } else { 26. })),
            )
            .child(rule())
        })
        .child(
            cx.chat_stream(id)
                .column_width(px(4096.))
                .gutter(px(0.))
                .flex_1(),
        )
        .child(rule())
        .child(cx.composer(id).when(cx.width() >= 850., |n| {
            n.compact().text_size(px(24.)).line_height(px(32.))
        }))
}
