use puppyone_ui::prelude::*;

pub fn view(cx: &Activity) -> View {
    let (ink, muted, accent, danger) = if cx.is_dark() {
        (rgb(0xededed), rgb(0xa6a6a6), rgb(0x6aa8ff), rgb(0xff8c81))
    } else {
        (rgb(0x22211f), rgb(0x68645e), rgb(0x3b6fe0), rgb(0xb22b19))
    };

    if cx.kind() == ActivityKind::Timeline {
        return row()
            .items_center()
            .gap(px(10.))
            .text_size(px(13.))
            .text_color(muted)
            .child(cx.title())
            .child(
                cx.ribbon()
                    .w(px(120.))
                    .h(px(5.))
                    .gap(px(2.))
                    .rounded(px(1.)),
            );
    }
    let active = cx.status() == ActivityStatus::Running;
    let line = row()
        .items_center()
        .gap(px(7.))
        .padding([4., 6., 4., 6.])
        .text_size(px(13.))
        .text_color(muted)
        .child(cx.icon().text_color(if active { accent } else { muted }))
        .child(cx.title())
        .child(cx.summary().text_color(ink))
        .child(div().flex_1())
        .child(cx.facts())
        .child(cx.diff_stats())
        .when(cx.status() == ActivityStatus::Failed, |r| {
            r.child(cx.status_label().text_color(danger).font_weight(600))
        });
    let card = if cx.is_dark() {
        rgb(0x222222)
    } else {
        rgb(0xf4f3f1)
    };
    column()
        .gap(px(2.))
        .child(line)
        .child(cx.body().bg(card).p(px(5.)).rounded(px(8.)))
}
