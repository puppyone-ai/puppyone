use puppyone_ui::{Session, prelude::*};

pub fn view(cx: &Ui) -> View {
    let dark = cx.is_dark();
    let (paper, ink, muted, subtle, red) = if dark {
        (0x0e0e0e, 0xf0eee8, 0x8e8a82, 0x5f5c56, 0xff4b3e)
    } else {
        (0xf3f1eb, 0x111111, 0x77736b, 0xa7a39a, 0xe5322d)
    };
    let (ink, red) = (rgb(ink), rgb(red));
    let w = cx.width();
    let compact = w < 1000.;
    let stacked = w < 600.;
    let rail = if compact { (w * 0.255).max(155.) } else { 330. };
    let pad = if compact { 14. } else { 28. };
    let mut groups: Vec<(&str, Vec<&Session>)> = Vec::new();
    for s in cx.sessions() {
        if let Some(g) = groups.iter_mut().find(|g| g.0 == s.project()) {
            g.1.push(s)
        } else {
            groups.push((s.project(), vec![s]))
        }
    }
    groups.sort_by_key(|(name, _)| *name == "Chats");
    let mut number = 0;
    let mut contents = column().flex_1().scroll_y().gap(px(18.));
    for (project, cards) in groups {
        let mut section = column().child(div().h(px(2.)).bg(ink).mb(px(8.))).child(
            text(project.to_uppercase())
                .text_color(rgb(muted))
                .h(px(22.))
                .text_size(px(11.))
                .line_height(px(22.))
                .bold(),
        );
        for s in cards {
            number += 1;
            let active = Some(s.id()) == cx.active_chat_id();
            let unread = s.state() == State::Unread;
            let dot = div().w(px(8.)).h(px(8.)).rounded(px(4.));
            let row = row()
                .items_center()
                .gap(px(if compact { 6. } else { 12. }))
                .h(px(30.))
                .child(
                    text(format!("{number:02}"))
                        .w(px(20.))
                        .text_size(px(13.))
                        .font_weight(600)
                        .text_color(if active { red } else { rgb(subtle) }),
                )
                .child(
                    text(s.title())
                        .flex_1()
                        .text_color(if active { red } else { ink })
                        .text_size(px(if compact { 13. } else { 15. }))
                        .when(active || unread, |d| d.bold()),
                )
                .when(s.state() != State::Idle, |r| {
                    r.child(match s.state() {
                        State::Waiting => dot.border(px(2.), red),
                        State::Running => dot.bg(red).shadow(drop_shadow(0., 0., 6., red)),
                        _ => dot.bg(ink),
                    })
                })
                .hover_bg(rgba(0x88888822))
                .on_click(cx.actions().open_chat(s.id()));
            section = section.child(row);
        }
        contents = contents.child(section);
    }
    let index = column()
        .gap(px(8.))
        .padding([if stacked { 38. } else { 44. }, pad, 8., pad])
        .when(!stacked, |d| {
            d.child(
                row()
                    .h(px(91.))
                    .items_end()
                    .gap(px(12.))
                    .child(
                        text(format!("{:02}", cx.sessions().count()))
                            .font_family("DIN Condensed")
                            .font_weight(700)
                            .text_size(px(if compact { 50. } else { 84. }))
                            .line_height(px(88.))
                            .text_color(red),
                    )
                    .child(
                        cx.computer_name()
                            .flex_1()
                            .text_size(px(15.))
                            .bold()
                            .mb(px(4.)),
                    ),
            )
        })
        .child(contents);
    let (side, top) = if w >= 1150. {
        (47., 38.)
    } else if compact {
        (14., 8.)
    } else {
        (30., 16.)
    };
    let body = column()
        .flex_1()
        .overflow_hidden()
        .padding([
            top,
            if w >= 1150. { 52. } else { side },
            if cx.height() > 600. { 13. } else { 8. },
            side,
        ])
        .child(cx.workbench().compact().flex_1());
    let page = if stacked {
        column()
            .child(index.h(px((cx.height() * 0.3).clamp(96., 180.))))
            .child(div().h(px(1.)).bg(ink))
    } else {
        row()
            .child(index.w(px(rail)))
            .child(div().w(px(1.)).bg(ink))
    };
    page.size_full()
        .bg(rgb(paper))
        .text_color(ink)
        .font_family("Helvetica Neue")
        .child(body)
}
