use puppyone_ui::{Session, prelude::*};

pub fn view(cx: &Ui) -> View {
    let c = |light, dark| rgb(if cx.is_dark() { dark } else { light });
    let paper = c(0xe3e6ea, 0x0a0b0d);
    let tile = c(0xffffff, 0x14161a);
    let ink = c(0x15171a, 0xe7e9ec);
    let edge = c(0xd3d7dd, 0x23262c);
    let muted = c(0x6b717b, 0x858b95);
    let colors = [
        c(0x12a866, 0x3ddc97),
        c(0xd98e04, 0xf5b942),
        c(0x2f6fe4, 0x6aa8ff),
        muted,
    ];
    let rank = |s: &Session| match s.state() {
        State::Running => 0,
        State::Waiting => 1,
        State::Unread => 2,
        State::Idle => 3,
    };
    let dot = |color| div().w(px(8.)).h(px(8.)).rounded(px(4.)).bg(color);
    let mut rest = cx
        .sessions()
        .filter(|s| Some(s.id()) != cx.active_chat_id())
        .collect::<Vec<_>>();
    rest.sort_by_key(|s| (rank(s), s.project() == "Chats"));
    let mut bar = row()
        .items_center()
        .gap(px(10.))
        .h(px(52.))
        .padding([0., 14., 0., 82.])
        .child(text("▣").text_size(px(20.)).text_color(muted))
        .child(cx.computer_name().text_size(px(14.)).bold())
        .child(
            text(cx.sessions().count().to_string())
                .text_size(px(13.))
                .text_color(muted),
        )
        .child(div().flex_1());
    if cx.width() >= 700. {
        for (i, label) in ["working", "needs you", "done"].iter().enumerate() {
            let count = rest.iter().filter(|s| rank(s) == i).count();
            bar = bar.child(dot(colors[i])).child(
                text(format!("{count} {label}"))
                    .text_size(px(12.5))
                    .text_color(muted),
            );
        }
    }
    let stack = cx.width() < 900.;
    let count = if cx.width() < 440. || (900. ..1050.).contains(&cx.width()) {
        1
    } else {
        2
    };
    let height = if stack {
        115.
    } else {
        ((cx.height() - 92.) / 4.).clamp(132., 280.)
    };
    let mut grid = column().gap(px(10.)).scroll_y();
    for group in rest.chunks(count) {
        let mut pair = row().gap(px(10.)).h(px(height));
        for s in group {
            let idx = rank(s);
            let tint = colors[idx];
            let status = ["Working", "Needs you", "Done", "Earlier"][idx];
            let top = row()
                .gap(px(8.))
                .items_center()
                .child(cx.session_icon(s.id()).w(px(16.)).h(px(18.)))
                .child(text(s.title()).text_size(px(14.)).font_weight(600).flex_1())
                .when(idx < 3, |d| d.child(dot(tint)));
            let foot = row()
                .items_center()
                .text_size(px(11.5))
                .child(if idx == 3 {
                    cx.session_agent(s.id()).flex_1().text_color(muted)
                } else {
                    text(status).text_color(tint).flex_1()
                })
                .child(cx.session_age(s.id()).text_color(muted));
            let tile = column()
                .flex_1()
                .overflow_hidden()
                .bg(tile)
                .rounded(px(10.))
                .padding([12., 14., 10., 14.])
                .gap(px(6.))
                .border(px(1.), if idx < 2 { tint } else { edge })
                .hover_bg(c(0xf3f6fa, 0x202329))
                .child(top)
                .child(text(s.project()).text_size(px(11.5)).text_color(muted))
                .when(idx < 3 && !stack && rest.len() < 64, |d| {
                    d.child(
                        cx.session_agent(s.id())
                            .text_size(px(12.))
                            .text_color(muted)
                            .font_family("Menlo"),
                    )
                })
                .child(div().flex_1())
                .when(idx == 1 && !stack, |d| {
                    d.child(
                        text("Open to review  →")
                            .text_color(tint)
                            .p(px(8.))
                            .rounded(px(6.))
                            .text_size(px(13.))
                            .bg(c(0xfff5df, 0x29241a)),
                    )
                })
                .when(idx == 0, |d| d.child(div().h(px(2.)).bg(tint)))
                .child(foot)
                .on_click(cx.actions().open_chat(s.id()));
            pair = pair.child(tile);
        }
        if group.len() < count {
            pair = pair.child(div().flex_1())
        }
        grid = grid.child(pair);
    }
    let work = cx
        .workbench()
        .flex_1()
        .rounded(px(10.))
        .border(px(1.), edge);
    let body = if rest.is_empty() {
        column().child(work)
    } else if stack {
        column()
            .gap(px(10.))
            .child(grid.h(px((cx.height() * 0.32).max(96.))))
            .child(work)
    } else {
        row()
            .gap(px(10.))
            .child(work)
            .child(grid.w(px((cx.width() - 20.) * 0.4 - 6.)))
    };
    column()
        .size_full()
        .padding([0., 10., 10., 10.])
        .bg(paper)
        .text_color(ink)
        .child(bar)
        .child(body.flex_1())
}
