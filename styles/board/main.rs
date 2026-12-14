use puppyone_ui::{Session, prelude::*};

pub fn view(cx: &Ui) -> View {
    let c = |day, night| rgb(if cx.is_dark() { night } else { day });
    let bg = c(0xeeece6, 0x111111);
    let ink = c(0x22211f, 0xededed);
    let muted = c(0x77736c, 0x8e8e8e);
    let subtle = c(0xa6a29a, 0x656565);
    let lanes = [
        (State::Running, "Working", c(0x1f9d61, 0x3ddc97)),
        (State::Waiting, "Needs you", c(0xd98e04, 0xf5b942)),
        (State::Unread, "Done", c(0x3b6fe0, 0x6aa8ff)),
        (State::Idle, "Earlier", subtle),
    ];
    let narrow = cx.width() < 1040.;
    let tiny = cx.width() < 600.;
    let focused = cx.toggled(0);
    let header = row()
        .items_center()
        .gap(px(8.))
        .h(px(52.))
        .padding([0., 16., 0., 92.])
        .child(
            text("▣")
                .w(px(26.))
                .h(px(26.))
                .text_center()
                .line_height(px(26.))
                .rounded(px(7.))
                .bg(c(0xe2dfd8, 0x262626)),
        )
        .child(cx.computer_name().text_size(px(14.)).bold())
        .child(
            text(cx.sessions().count().to_string())
                .text_color(muted)
                .text_size(px(13.)),
        )
        .child(div().flex_1())
        .child(
            text(if focused { "Show all" } else { "◫" })
                .text_size(px(if focused { 12. } else { 18. }))
                .text_color(muted)
                .rounded(px(5.))
                .p(px(5.))
                .hover_bg(rgba(0x89898933))
                .on_click(cx.actions().toggle(0)),
        );
    let lane = |s: &Session| {
        if Some(s.id()) == cx.active_chat_id() && s.state() == State::Idle {
            State::Unread
        } else {
            s.state()
        }
    };
    let mut cols = row().gap(px(10.)).padding([4., 14., 14., 14.]).flex_1();
    let dot = |color| div().w(px(8.)).h(px(8.)).rounded(px(4.)).bg(color);
    for (state, label, tint) in lanes {
        if focused && state == State::Idle {
            continue;
        }
        let mut cards: Vec<_> = cx.sessions().filter(|s| lane(s) == state).collect();
        cards.sort_by_key(|s| (Some(s.id()) == cx.active_chat_id(), s.project() == "Chats"));
        let header = row()
            .h(px(26.))
            .items_center()
            .gap(px(7.))
            .padding([0., 4., 0., 4.])
            .child(dot(tint))
            .child(text(label).text_size(px(12.5)).font_weight(600))
            .child(
                text(cards.len().to_string())
                    .text_size(px(12.))
                    .text_color(muted),
            );
        let mut list = column().flex_1().gap(px(8.)).scroll_y();
        for s in cards {
            let selected = Some(s.id()) == cx.active_chat_id();
            let edge = if selected {
                lanes[2].2
            } else if state == State::Waiting {
                tint
            } else {
                rgba(0x88888824)
            };
            let title = row()
                .items_start()
                .gap(px(8.))
                .child(cx.session_icon(s.id()).w(px(16.)).h(px(18.)))
                .child(
                    text(s.title())
                        .text_size(px(14.))
                        .line_height(px(18.))
                        .line_clamp(2)
                        .flex_1()
                        .font_weight(if state == State::Unread { 600 } else { 500 }),
                )
                .when(s.state() == State::Unread && !selected, |d| {
                    d.child(dot(tint))
                });
            let foot = row()
                .items_center()
                .gap(px(6.))
                .text_size(px(11.))
                .text_color(muted)
                .child(text(s.project()).flex_1())
                .child(cx.session_age(s.id()));
            let card = column()
                .padding([10., 11., 9., 11.])
                .gap(px(8.))
                .bg(c(0xffffff, 0x1d1d1d))
                .rounded(px(10.))
                .border(px(if selected { 2. } else { 1. }), edge)
                .shadow(drop_shadow(0., 2., 7., rgba(0x00000016)))
                .hover_bg(c(0xf9f9ff, 0x29292c))
                .child(title)
                .when(cx.sessions().count() <= 64, |d| {
                    d.child(
                        cx.session_agent(s.id())
                            .text_size(px(12.))
                            .text_color(muted),
                    )
                })
                .when(state == State::Waiting, |d| {
                    d.child(
                        text("Open to review  →")
                            .text_size(px(12.))
                            .text_color(tint)
                            .bold()
                            .p(px(4.)),
                    )
                })
                .child(foot)
                .when(state == State::Running, |d| {
                    d.child(div().h(px(3.)).bg(tint).rounded(px(2.)))
                })
                .on_click(cx.actions().open_chat(s.id()));
            list = list.child(card);
        }
        let col = column().flex_1().gap(px(8.)).child(header).child(list);
        cols = cols.child(col);
    }
    // A narrow window keeps all sessions accessible without squeezing four text columns.
    if tiny {
        cols = column()
            .scroll_y()
            .flex_1()
            .gap(px(4.))
            .padding([0., 12., 6., 12.])
            .children(
                cx.sessions()
                    .filter(|s| !focused || lane(s) != State::Idle)
                    .map(|s| {
                        let tint = lanes.iter().find(|l| l.0 == lane(s)).unwrap().2;
                        row()
                            .items_center()
                            .gap(px(8.))
                            .h(px(32.))
                            .child(dot(tint))
                            .child(text(s.title()).flex_1())
                            .child(text(s.project()).text_size(px(11.)).text_color(muted))
                            .on_click(cx.actions().open_chat(s.id()))
                    }),
            );
    }
    let left = column().child(header).child(cols).overflow_hidden();
    let body = if narrow {
        column()
            .child(left.h(px((cx.height() * 0.39).clamp(130., 318.))))
            .child(cx.workbench().flex_1())
    } else {
        row().child(left.flex_1()).child(
            cx.workbench()
                .w(px((cx.width() * 0.40625).clamp(390., 520.)))
                .shadow(drop_shadow(-12., 0., 32., rgba(0x00000018))),
        )
    };
    body.size_full().bg(bg).text_color(ink)
}
