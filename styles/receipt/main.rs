use puppyone_ui::prelude::*;

pub fn view(cx: &Ui) -> View {
    let c = |day, night| rgb(if cx.is_dark() { night } else { day });
    let counter = c(0xd8d2c6, 0x1b1a18);
    let paper = c(0xfffdf7, 0xe6e2d8);
    let muted = c(0x837d74, 0x6d6860);
    let ink = rgb(0x24231f);
    let red = rgb(0xc9361f);
    let stacked = cx.width() < 760.;
    let w = if stacked {
        cx.width()
    } else {
        (cx.width() * 0.24844).clamp(204., 318.)
    };
    let margin = if w >= 300. { 24. } else { 12. };
    let n = cx.sessions().count();
    let mut tickets = column().flex_1().scroll_y().gap(px(7.));
    for s in cx.sessions() {
        let active = Some(s.id()) == cx.active_chat_id();
        let (stamp, color) = match s.state() {
            State::Running => ("PRINTING", rgb(0x1f8a54)),
            State::Waiting => ("NEEDS YOU", red),
            State::Unread => ("NEW", rgb(0x2f6fe4)),
            State::Idle => ("", muted),
        };
        let title = row()
            .items_center()
            .gap(px(8.))
            .h(px(18.))
            .child(cx.session_icon(s.id()).w(px(16.)).h(px(16.)))
            .child(text(s.title()).text_size(px(13.)).font_weight(600).flex_1());
        if n > 64 {
            let compact = column()
                .h(px(53.))
                .padding([6., 9., 6., 9.])
                .bg(paper)
                .hover_bg(rgb(0xfff6d8))
                .text_color(ink)
                .when(active, |d| d.border(px(2.), red))
                .child(title)
                .child(
                    row()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(11.))
                        .text_color(muted)
                        .child(cx.session_agent(s.id()))
                        .child(cx.session_age(s.id()))
                        .child(text(stamp).text_color(color).bold()),
                )
                .on_click(cx.actions().open_chat(s.id()));
            tickets = tickets.child(compact);
            continue;
        }
        let meta = row()
            .items_center()
            .gap(px(5.))
            .h(px(21.))
            .font_family("Menlo")
            .text_size(px(11.))
            .text_color(muted)
            .child(div().w(px(19.)))
            .child(cx.session_agent(s.id()))
            .when(w > 260., |d| d.child(cx.session_age(s.id())))
            .child(div().flex_1())
            .when(!stamp.is_empty(), |d| {
                d.child(
                    text(stamp)
                        .text_size(px(10.))
                        .line_height(px(15.))
                        .bold()
                        .text_color(color)
                        .padding([0., 5., 0., 5.])
                        .border(px(1.), color)
                        .rounded(px(3.)),
                )
            });
        let ticket = column()
            .w(px(w - 2. * margin - 14.))
            .h(px(60.))
            .bg(paper)
            .text_color(ink)
            .hover_bg(rgb(0xfff6d8))
            .shadow(drop_shadow(0., 3., 7., rgba(0x00000022)))
            .child(
                row()
                    .flex_1()
                    .when(active, |d| d.child(div().w(px(4.)).bg(red)))
                    .child(
                        column()
                            .flex_1()
                            .padding([9., 11., 0., 11.])
                            .gap(px(3.))
                            .child(title)
                            .child(meta),
                    ),
            )
            .when(n <= 16, |d| {
                d.child(
                    polyline(
                        (0..=52).map(|i| [i as f32 / 52., if i % 2 == 0 { 1. } else { 0.36 }]),
                        px(5.),
                        counter,
                    )
                    .h(px(6.)),
                )
            })
            .on_click(cx.actions().open_chat(s.id()));
        tickets = tickets.child(
            row()
                .h(px(60.))
                .padding([0., 0., 0., if active { 14. } else { 0. }])
                .child(ticket),
        );
    }
    let side = column()
        .padding([if stacked { 36. } else { 46. }, margin, 8., margin])
        .gap(px(16.))
        .child(
            row()
                .items_center()
                .h(px(30.))
                .gap(px(8.))
                .text_color(c(0x2a2926, 0xe9e5dc))
                .child(text("▣").text_size(px(20.)))
                .child(cx.computer_name().bold())
                .child(text(n.to_string())),
        )
        .child(tickets);
    let root = if stacked {
        column().child(side.h(px((cx.height() * 0.29).clamp(124., 205.))))
    } else {
        row().child(side.w(px(w)))
    };
    root.size_full().bg(counter).child(
        cx.workbench()
            .compact()
            .bg(counter)
            .text_color(c(0x524e47, 0xbab5aa))
            .flex_1(),
    )
}
