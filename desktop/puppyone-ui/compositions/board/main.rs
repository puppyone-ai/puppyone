use puppyone_ui::prelude::*;

pub fn view(cx: &Ui) -> View {
    let lanes = [
        (State::Running, "Working", 0x419575),
        (State::Waiting, "Needs you", 0xc07043),
        (State::Unread, "Done", 0x6276dc),
        (State::Idle, "Earlier", 0x8c929e),
    ];
    let compact = cx.width() < 980.;
    let head = row()
        .gap(px(12.))
        .p(px(8.))
        .child(text("Board").text_size(px(20.)).bold())
        .child(
            text(format!("{} sessions", cx.sessions().count()))
                .p(px(5.))
                .text_size(px(12.)),
        )
        .child(
            text(if cx.toggled(0) {
                "Show earlier"
            } else {
                "Focus mode"
            })
            .p(px(6.))
            .rounded(px(6.))
            .bg(rgba(0x808b9e22))
            .hover_bg(rgba(0x808b9e44))
            .on_click(cx.actions().toggle(0)),
        );
    let board = row().flex_1().gap(px(8.)).children(
        lanes
            .into_iter()
            .filter(|(s, _, _)| *s != State::Idle || !cx.toggled(0))
            .map(|(state, label, tint)| {
                let cards = cx.sessions().filter(|s| s.state() == state);
                column()
                    .flex_1()
                    .gap(px(9.))
                    .rounded(px(10.))
                    .bg(rgba(0x8192a014))
                    .p(px(8.))
                    .child(div().h(px(3.)).rounded(px(2.)).bg(rgb(tint)))
                    .child(text(label).text_size(px(13.)).bold())
                    .child(
                        column()
                            .flex_1()
                            .scroll_y()
                            .gap(px(8.))
                            .children(cards.map(|s| {
                                let selected = Some(s.id()) == cx.active_chat_id();
                                column()
                                    .p(px(10.))
                                    .rounded(px(8.))
                                    .gap(px(8.))
                                    .bg(if selected {
                                        rgba(tint << 8 | 44)
                                    } else if cx.is_dark() {
                                        rgb(0x292b30)
                                    } else {
                                        rgb(0xffffff)
                                    })
                                    .hover_bg(rgba(tint << 8 | 50))
                                    .child(text(s.title()).bold().text_size(px(13.)))
                                    .child(
                                        text(s.project()).text_size(px(11.)).text_color(rgb(tint)),
                                    )
                                    .on_click(cx.actions().open_chat(s.id()))
                            })),
                    )
            }),
    );
    let all = column().gap(px(8.)).p(px(10.)).child(head).child(board);
    if compact {
        column()
            .size_full()
            .bg(cx.theme().canvas)
            .child(all.h(px((cx.height() * 0.34).min(245.))))
            .child(cx.workbench().flex_1())
    } else {
        row()
            .size_full()
            .bg(cx.theme().canvas)
            .child(all.flex_1())
            .child(cx.workbench().w(px(cx.width() * 0.4)))
    }
}
