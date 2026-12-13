use puppyone_ui::prelude::*;

pub fn view(cx: &Ui) -> View {
    let ink = if cx.is_dark() { 0xdddddd } else { 0x232729 };
    let cards = row()
        .scroll_y()
        .flex_wrap()
        .gap(px(10.))
        .children(cx.sessions().map(|s| {
            let status = match s.state() {
                State::Running => "●  Running",
                State::Waiting => "◆  Needs you",
                State::Unread => "✓  Done",
                _ => "○  Earlier",
            };
            column()
                .w(px(168.))
                .h(px(98.))
                .p(px(12.))
                .rounded(px(12.))
                .gap(px(7.))
                .bg(rgba(0x8595aa22))
                .hover_bg(rgba(0x879fe64a))
                .child(text(s.title()).bold())
                .child(text(status).text_color(cx.theme().accent))
                .on_click(cx.actions().open_chat(s.id()))
        }));
    row()
        .size_full()
        .p(px(12.))
        .gap(px(12.))
        .text_color(rgb(ink))
        .bg(cx.theme().canvas)
        .child(cx.workbench().flex_1())
        .child(cards.w(px(if cx.width() > 990. { 350. } else { 172. })))
}
