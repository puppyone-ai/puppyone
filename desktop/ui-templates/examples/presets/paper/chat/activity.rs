use puppyone_ui::prelude::*;

pub fn view(cx: &Activity) -> View {
    let (ink, muted, accent, danger) = if cx.is_dark() {
        (rgb(0xd8cebc), rgb(0xb09e87), rgb(0xe5806a), rgb(0xff9580))
    } else {
        (rgb(0x3a3229), rgb(0x786956), rgb(0xb0412c), rgb(0x9e291b))
    };
    if cx.kind() == ActivityKind::Timeline {
        let (think, explore, run, edit, output) = if cx.is_dark() {
            (
                rgb(0x4a4237),
                rgb(0xa88a60),
                rgb(0x4a4237),
                rgb(0x8faf6a),
                rgb(0xe5806a),
            )
        } else {
            (
                rgb(0xcbbfa8),
                rgb(0x8a6e4b),
                rgb(0xcbbfa8),
                rgb(0x5b7f3a),
                rgb(0xb0412c),
            )
        };

        return row()
            .items_center()
            .gap(px(10.))
            .text_size(px(13.))
            .text_color(muted)
            .font_family("Georgia")
            .child(cx.title())
            .child(
                cx.ribbon()
                    .w(px(120.))
                    .h(px(2.))
                    .rounded(px(1.))
                    .gap(px(2.))
                    .lane_colors(LaneColors {
                        think,
                        explore,
                        run,
                        edit,
                        waiting: think,
                        output,
                    }),
            );
    }

    row()
        .items_center()
        .gap(px(8.))
        .padding([4., 6., 4., 6.])
        .text_size(px(14.))
        .font_family("Georgia")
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
        .child(cx.facts())
        .child(cx.diff_stats())
        .when(cx.status() == ActivityStatus::Failed, |r| {
            r.child(cx.status_label().text_color(danger).font_weight(600))
        })
}
