use puppyone_ui::prelude::*;

pub fn view(cx: &Activity) -> View {
    let (ink, muted, accent, danger) = if cx.is_dark() {
        (rgb(0x8cf5a8), rgb(0x65b67b), rgb(0xc8ff92), rgb(0xffa478))
    } else {
        (rgb(0x13401e), rgb(0x466e50), rgb(0x146932), rgb(0x903421))
    };
    if cx.kind() == ActivityKind::Timeline {
        let (think, explore, run, edit, output) = if cx.is_dark() {
            (
                rgb(0x2f6340),
                rgb(0x8cf5a8),
                rgb(0x2f6340),
                rgb(0x5fcb80),
                rgb(0x8cf5a8),
            )
        } else {
            (
                rgb(0xa9c2ac),
                rgb(0x13401e),
                rgb(0xa9c2ac),
                rgb(0x3f7f4b),
                rgb(0x13401e),
            )
        };

        return row()
            .items_center()
            .gap(px(10.))
            .text_color(muted)
            .font_family("Menlo")
            .text_size(px(12.))
            .child(cx.title())
            .child(
                cx.ribbon()
                    .w(px(120.))
                    .h(px(9.))
                    .rounded(px(0.))
                    .gap(px(3.))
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

    let marker = match cx.kind() {
        ActivityKind::Command => text("$").font_weight(700).text_color(ink).w(px(14.)),
        ActivityKind::Edit => text("±").text_color(accent).w(px(14.)),
        _ => cx.icon().text_color(muted),
    };
    let line = row()
        .items_center()
        .gap(px(7.))
        .padding([3., 6., 3., 6.])
        .font_family("Menlo")
        .text_size(px(12.))
        .text_color(muted)
        .child(marker)
        .child(cx.title())
        .child(cx.summary().text_color(ink))
        .child(cx.facts())
        .child(cx.diff_stats())
        .when(cx.status() == ActivityStatus::Failed, |r| {
            r.child(cx.status_label().text_color(danger).font_weight(600))
        })
        .when(cx.status() == ActivityStatus::Running, |r| {
            r.child(text("▌").text_color(accent))
        });
    column()
        .child(line)
        .child(cx.body().border(px(1.), muted).p(px(3.)))
}
