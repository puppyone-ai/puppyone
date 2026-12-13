use puppyone_ui::prelude::*;

pub fn view(cx: &Ui) -> View {
    let index = column()
        .scroll_y()
        .w(px(if cx.width() < 980. { 148. } else { 216. }))
        .p(px(12.))
        .gap(px(10.))
        .children(cx.sessions().enumerate().map(|(i, s)| {
            text(format!("{:02}     {}", i + 1, s.title())).on_click(cx.actions().open_chat(s.id()))
        }));
    let title = cx
        .sessions()
        .find(|s| Some(s.id()) == cx.active_chat_id())
        .map(|s| s.title())
        .unwrap_or("PuppyOne");
    row()
        .size_full()
        .bg(cx.theme().canvas)
        .p(px(12.))
        .child(index)
        .child(
            column()
                .flex_1()
                .child(text(title).text_size(px(42.)).bold())
                .child(cx.workbench().flex_1()),
        )
}
