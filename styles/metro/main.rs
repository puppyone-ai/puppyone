use puppyone_ui::{Session, prelude::*};

pub fn view(cx: &Ui) -> View {
    let c = |day, night| rgb(if cx.is_dark() { night } else { day });
    let bg = c(0xf3f0e8, 0x0f1114);
    let ink = c(0x1d1c1a, 0xe9e9ea);
    let muted = c(0x7a766e, 0x8b8d94);
    let lines = [
        c(0xf08a24, 0xff9a3c),
        c(0x12a39a, 0x22c3b6),
        c(0x7a5af8, 0x8e73ff),
    ];
    let narrow = cx.width() < 960.;
    let stacked = narrow || cx.height() < 455.;
    let sign_width = (cx.width() * 0.434375).min(556.);
    let map_w = if stacked {
        cx.width().max(120.)
    } else {
        cx.width() - sign_width - 12.
    };
    let scale = (map_w / 712.).min(1.2);
    let mut groups: Vec<(&str, Vec<&Session>)> = vec![];
    for s in cx.sessions() {
        if let Some(g) = groups.iter_mut().find(|g| g.0 == s.project()) {
            g.1.push(s)
        } else {
            groups.push((s.project(), vec![s]))
        }
    }
    let current = cx.sessions().find(|s| Some(s.id()) == cx.active_chat_id());
    let mut map = column().scroll_y();
    let dense = groups.len() > 10 || stacked;
    let cap = if dense { 3 } else { 4 };
    let line_count = groups
        .iter()
        .map(|g| g.1.len().div_ceil(cap))
        .sum::<usize>();
    let mut track = 0;
    let badge = div()
        .w(px(48.))
        .h(px(26.))
        .rounded(px(14.))
        .border(px(3.), ink)
        .bg(bg);
    let header = row()
        .h(px(if dense { 70. } else { 129. }))
        .items_end()
        .gap(px(12.))
        .padding([0., 10., 0., if dense { 20. } else { 48. * scale }])
        .child(badge)
        .child(
            cx.computer_name()
                .bold()
                .text_size(px(19.))
                .line_height(px(26.)),
        )
        .child(
            text(cx.sessions().count().to_string())
                .text_color(muted)
                .line_height(px(26.)),
        );
    map = map.child(header);
    let mut active_color = lines[2];
    for (i, (project, group)) in groups.into_iter().enumerate() {
        let tint = if project == "Chats" {
            lines[2]
        } else {
            lines[i % 3]
        };
        for sessions in group.chunks(cap) {
            let h = if dense {
                108.
            } else {
                ((cx.height() - 155.) / line_count.max(3) as f32).clamp(171., 210.)
            };
            let left = if dense {
                14.
            } else {
                if sessions.len() >= 4 {
                    120. * scale
                } else {
                    140. * scale
                }
            };
            let unit = ((map_w - left - 16.) / sessions.len() as f32).min(if sessions.len() == 4 {
                140. * scale
            } else {
                160. * scale
            });
            let y = if dense { 32. } else { h * 0.56 };
            let tx = if dense {
                0.
            } else {
                (84. - 12. * (i % 3) as f32) * scale
            };
            let end = (left + unit * (sessions.len() as f32 - 0.5) + unit * 0.6).min(map_w - 10.);
            let mut band = column().h(px(h));
            if !dense && track < 2 {
                for (trunk, color) in [(60., lines[2]), (72., lines[1])]
                    .into_iter()
                    .take((2 - track).min(line_count - track - 1))
                {
                    let x = trunk * scale / map_w;
                    band = band.child(polyline([[x, 0.], [x, 1.]], px(8.), color).backdrop());
                }
            }
            let path = if dense {
                vec![[0., y / h], [end / map_w, y / h]]
            } else {
                vec![
                    [tx / map_w, 0.],
                    [tx / map_w, (y - 34.) / h],
                    [(tx + 34.) / map_w, y / h],
                    [end / map_w, y / h],
                ]
            };
            band = band.child(polyline(path, px(if dense { 5. } else { 8. }), tint).backdrop());
            let mut stations = row().padding([0., 0., 0., left]);
            for s in sessions {
                let active = Some(s.id()) == cx.active_chat_id();
                if active {
                    active_color = tint
                }
                let radius = if active { 14. } else { 10. };
                let mut stop = div()
                    .w(px(radius * 2.))
                    .h(px(radius * 2.))
                    .rounded(px(radius))
                    .bg(bg)
                    .border(px(if active { 9. } else { 4. }), tint);
                if s.state() == State::Running {
                    stop = stop.shadow(drop_shadow(0., 0., 10., tint));
                }
                let mut item = column()
                    .w(px(unit))
                    .items_center()
                    .gap(px(4.))
                    .hover_bg(rgba(0x83838317))
                    .child(column().h(px(28.)).justify_center().child(stop))
                    .child(
                        text(s.title())
                            .text_center()
                            .line_clamp(2)
                            .text_size(px(13.))
                            .line_height(px(17.))
                            .max_w(px((unit - 8.).max(20.)))
                            .when(active || s.state() == State::Unread, |d| d.bold()),
                    );
                if !dense {
                    item = item.child(
                        match s.state() {
                            State::Running => text("Working").text_color(tint).bold(),
                            State::Waiting => {
                                text("Needs you").text_color(c(0xde9b00, 0xf5b942)).bold()
                            }
                            _ => row()
                                .gap(px(6.))
                                .child(cx.session_agent(s.id()))
                                .child(cx.session_age(s.id()))
                                .text_color(muted),
                        }
                        .text_size(px(11.5)),
                    );
                }
                stations = stations.child(item.on_click(cx.actions().open_chat(s.id())));
            }
            map = map.child(
                band.child(
                    text(project)
                        .h(px(y - 14.))
                        .line_height(px(16.))
                        .padding([(y - 29.).max(0.), 0., 0., left])
                        .text_size(px(12.))
                        .text_color(tint)
                        .bold(),
                )
                .child(stations),
            );
            track += 1;
        }
    }
    let mut detail = column()
        .rounded(px(14.))
        .overflow_hidden()
        .bg(c(0xffffff, 0x17181c));
    if let Some(s) = current.filter(|_| !stacked) {
        detail = detail.child(
            column()
                .h(px(98.))
                .padding([14., 18., 12., 22.])
                .gap(px(10.))
                .items_start()
                .bg(active_color)
                .text_color(rgb(0xffffff))
                .child(
                    text(s.project())
                        .rounded(px(12.))
                        .bg(rgba(0xffffff38))
                        .padding([3., 11., 3., 11.])
                        .text_size(px(12.)),
                )
                .child(
                    row()
                        .gap(px(10.))
                        .items_center()
                        .child(
                            cx.session_icon(s.id())
                                .p(px(6.))
                                .rounded(px(15.))
                                .bg(rgb(0xffffff)),
                        )
                        .child(text(s.title()).text_size(px(22.)).bold().flex_1()),
                ),
        );
    }
    detail = detail.child(cx.workbench().flex_1().compact());
    let body = if stacked {
        column()
            .child(map.h(px((cx.height() * 0.38).clamp(110., 260.))))
            .child(detail.flex_1())
    } else {
        row().child(map.flex_1()).child(
            column()
                .padding([12., 12., 12., 0.])
                .w(px(sign_width + 12.))
                .child(detail.flex_1()),
        )
    };
    body.size_full()
        .bg(bg)
        .text_color(ink)
        .font_family("Helvetica Neue")
}
