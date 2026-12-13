use puppyone_ui::prelude::*;

pub fn view(cx: &Activity) -> View {
    let (ink, muted, accent, danger) = (rgb(0x282723), rgb(0x69645d), rgb(0xb33a24), rgb(0xa32616));

    // Both modes print on light paper.
    let paper = if cx.is_dark() {
        rgb(0xece9e0)
    } else {
        rgb(0xfbfaf6)
    };
    let line = row()
        .items_center()
        .gap(px(6.))
        .bg(paper)
        .font_family("Menlo")
        .text_size(px(11.5))
        .line_height(px(16.));
    if cx.kind() == ActivityKind::Timeline {
        return line.text_color(muted).child(cx.title().font_weight(600));
    }
    line.text_color(ink)
        .padding([1., 6., 1., 6.])
        .child(
            cx.title()
                .when(cx.status() == ActivityStatus::Running, |v| {
                    v.text_color(accent)
                }),
        )
        .child(cx.summary())
        .child(cx.facts())
        .child(cx.diff_stats())
        .when(cx.status() == ActivityStatus::Failed, |r| {
            r.child(cx.status_label().text_color(danger).font_weight(600))
        })
        .child(div().flex_1())
        .child(cx.duration().text_color(muted).font_weight(600))
}
