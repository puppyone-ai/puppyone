use puppyone_ui::prelude::*;

pub fn view(cx: &Ui) -> View {
    let mut lines = std::collections::BTreeMap::new();
    for session in cx.sessions() {
        lines
            .entry(session.project())
            .or_insert_with(Vec::new)
            .push(session);
    }
    let map =
        column()
            .scroll_y()
            .flex_1()
            .p(px(26.))
            .gap(px(22.))
            .child(text("METRO").text_size(px(38.)).bold())
            .children(
                lines
                    .into_iter()
                    .enumerate()
                    .map(|(i, (project, stations))| {
                        let color = rgb([0xe76a46, 0x17a084, 0x536af2, 0xbe75e2][i % 4]);
                        column()
                            .gap(px(5.))
                            .child(
                                text(format!("{:02}   {}", i + 1, project))
                                    .text_color(color)
                                    .bold(),
                            )
                            .child(
                                polyline(
                                    [
                                        [0., 0.8],
                                        [0.24, 0.8],
                                        [0.30, 0.2],
                                        [0.68, 0.2],
                                        [0.74, 0.8],
                                        [1., 0.8],
                                    ],
                                    4.,
                                    color,
                                )
                                .h(px(30.)),
                            )
                            .child(row().flex_wrap().gap(px(7.)).children(
                                stations.into_iter().map(|s| {
                                    text(format!("◉  {}", s.title()))
                                        .p(px(8.))
                                        .rounded(px(14.))
                                        .bg(if cx.active_chat_id() == Some(s.id()) {
                                            color
                                        } else {
                                            rgba(0x8994a322)
                                        })
                                        .text_size(px(13.))
                                        .hover_bg(rgba(0x99aabb44))
                                        .on_click(cx.actions().open_chat(s.id()))
                                }),
                            ))
                    }),
            );
    row()
        .size_full()
        .bg(cx.theme().canvas)
        .child(map)
        .child(cx.workbench().flex_1())
}
