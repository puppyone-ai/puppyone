use puppyone_ui::prelude::*;

pub fn view(cx: &Activity) -> View {
    let (ink, muted, accent, danger) = if cx.is_dark() {
        (rgb(0xc3c6cb), rgb(0x9499a2), rgb(0x7da8ff), rgb(0xff9494))
    } else {
        (rgb(0x2a2c2f), rgb(0x666a71), rgb(0x335fc5), rgb(0xb12c39))
    };
    if cx.kind() == ActivityKind::Timeline {
        let (think, explore, run, edit, output) = if cx.is_dark() {
            (
                rgb(0x3a3d43),
                rgb(0x5b8def),
                rgb(0x3a3d43),
                rgb(0x5cc98b),
                rgb(0xfa7a22),
            )
        } else {
            (
                rgb(0xcfcfcc),
                rgb(0x3b6fe0),
                rgb(0xcfcfcc),
                rgb(0x1e9e5a),
                rgb(0xf26b12),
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
                    .h(px(4.))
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

    let rule = if cx.is_dark() {
        rgb(0x303238)
    } else {
        rgb(0xe1e2e4)
    };
    let line = row()
        .items_center()
        .gap(px(8.))
        .padding([5., 12., 5., 12.])
        .border(px(1.), rule)
        .rounded(px(4.))
        .text_size(px(13.))
        .text_color(muted)
        .child(cx.icon().when(cx.status() == ActivityStatus::Running, |i| {
            i.text_color(accent)
        }))
        .child(cx.title())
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
        .child(div().flex_1())
        .child(cx.duration().font_family("Menlo").text_size(px(11.)))
        .child(cx.expand_button());
    column()
        .child(line)
        .child(cx.body().border(px(1.), rule).p(px(4.)))
}
