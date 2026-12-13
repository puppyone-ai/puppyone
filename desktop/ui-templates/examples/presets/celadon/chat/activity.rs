use puppyone_ui::prelude::*;

pub fn view(cx: &Activity) -> View {
    let (ink, muted, accent, danger) = if cx.is_dark() {
        (rgb(0xc8d6cf), rgb(0x91a99d), rgb(0x5fc1a6), rgb(0xff9a85))
    } else {
        (rgb(0x2b3a34), rgb(0x596e64), rgb(0x216652), rgb(0xb23c29))
    };
    if cx.kind() == ActivityKind::Timeline {
        let (think, explore, run, edit, output) = if cx.is_dark() {
            (
                rgb(0x2a3833),
                rgb(0x5fc1a6),
                rgb(0x2a3833),
                rgb(0x3d8c78),
                rgb(0xc9a46a),
            )
        } else {
            (
                rgb(0xc7d6cf),
                rgb(0x2e7d6b),
                rgb(0xc7d6cf),
                rgb(0x7fb8a6),
                rgb(0xd7b98a),
            )
        };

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
                    .rounded(px(2.))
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

    let active = cx.status() == ActivityStatus::Running || cx.kind() == ActivityKind::Edit;
    row()
        .items_center()
        .gap(px(8.))
        .padding([4., 6., 4., 6.])
        .text_size(px(13.))
        .text_color(muted)
        .child(cx.icon().text_color(if active { accent } else { muted }))
        .child(
            cx.title()
                .when(active, |v| v.text_color(accent).font_weight(600)),
        )
        .child(cx.summary().text_color(ink))
        .child(cx.facts())
        .child(cx.diff_stats())
        .when(cx.status() == ActivityStatus::Failed, |r| {
            r.child(cx.status_label().text_color(danger).font_weight(600))
        })
}
