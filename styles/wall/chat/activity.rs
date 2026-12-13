use puppyone_ui::prelude::*;

pub fn view(cx: &Activity) -> View {
    let (ink, muted, accent, danger) = if cx.is_dark() {
        (rgb(0xe7e9ec), rgb(0x939ca6), rgb(0x6aa8ff), rgb(0xff8777))
    } else {
        (rgb(0x15171a), rgb(0x606975), rgb(0x2f6fe4), rgb(0xb82320))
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
    let line = row()
        .items_center()
        .gap(px(8.))
        .padding([4., 6., 4., 6.])
        .text_size(px(13.))
        .text_color(muted)
        .child(cx.icon().text_color(muted))
        .child(
            cx.title()
                .when(cx.status() == ActivityStatus::Running, |v| {
                    v.text_color(accent)
                }),
        )
        .child(
            cx.summary()
                .text_color(ink)
                .when(cx.kind() == ActivityKind::Command, |v| {
                    v.font_family("Menlo").text_size(px(12.))
                }),
        )
        .child(div().flex_1())
        .child(cx.facts())
        .child(cx.diff_stats())
        .when(cx.status() == ActivityStatus::Failed, |r| {
            r.child(cx.status_label().text_color(danger).font_weight(600))
        });
    column()
        .gap(px(3.))
        .child(line)
        .child(cx.body().rounded(px(8.)).border(px(1.), muted).p(px(5.)))
}
