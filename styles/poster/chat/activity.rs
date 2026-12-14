use puppyone_ui::prelude::*;

pub fn view(cx: &Activity) -> View {
    let (ink, muted, accent, danger) = if cx.is_dark() {
        (rgb(0xf4f1e8), rgb(0xb7b6b2), rgb(0xffda39), rgb(0xff7860))
    } else {
        (rgb(0x0a0a0a), rgb(0x565656), rgb(0x163abd), rgb(0xb30818))
    };

    if cx.kind() == ActivityKind::Timeline {
        return row()
            .items_center()
            .gap(px(10.))
            .text_size(px(13.))
            .text_color(ink)
            .font_weight(800)
            .child(cx.title())
            .child(
                cx.ribbon()
                    .w(px(120.))
                    .h(px(10.))
                    .gap(px(3.))
                    .text_color(ink),
            );
    }
    let verb = cx
        .title()
        .font_weight(800)
        .text_color(ink)
        .when(cx.status() == ActivityStatus::Running, |v| {
            v.text_color(accent)
        });
    let line = row()
        .items_center()
        .gap(px(8.))
        .padding([4., 6., 4., 6.])
        .text_size(px(13.))
        .text_color(muted)
        .child(cx.icon().text_color(ink))
        .child(verb)
        .child(
            cx.summary()
                .text_color(ink)
                .when(cx.kind() == ActivityKind::Edit, |v| v.font_weight(600)),
        )
        .child(cx.facts())
        .child(cx.diff_stats())
        .when(cx.status() == ActivityStatus::Failed, |r| {
            r.child(cx.status_label().text_color(danger).font_weight(600))
        });
    column()
        .child(line)
        .child(cx.body().border(px(2.), ink).p(px(4.)))
}
