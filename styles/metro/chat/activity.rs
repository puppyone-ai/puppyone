use puppyone_ui::prelude::*;

pub fn view(cx: &Activity) -> View {
    let (ink, muted, accent, danger) = if cx.is_dark() {
        (rgb(0xe9e9ea), rgb(0xa19eaf), rgb(0xa797ff), rgb(0xff907d))
    } else {
        (rgb(0x1d1c1a), rgb(0x696679), rgb(0x694bc9), rgb(0xa32d22))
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
                    .h(px(6.))
                    .gap(px(2.))
                    .rounded(px(3.)),
            );
    }
    let station = match cx.kind() {
        ActivityKind::Edit => {
            if cx.is_dark() {
                rgb(0x34ccba)
            } else {
                rgb(0x06786d)
            }
        }
        ActivityKind::Command => {
            if cx.is_dark() {
                rgb(0xff9e4b)
            } else {
                rgb(0xb55407)
            }
        }
        _ => accent,
    };
    row()
        .items_center()
        .gap(px(7.))
        .padding([4., 6., 4., 6.])
        .text_size(px(13.))
        .text_color(muted)
        .child(cx.icon().text_color(station))
        .child(
            cx.title()
                .when(cx.status() == ActivityStatus::Running, |v| {
                    v.text_color(station)
                }),
        )
        .child(cx.summary().text_color(ink))
        .child(div().flex_1())
        .child(cx.facts())
        .child(cx.diff_stats())
        .when(cx.status() == ActivityStatus::Failed, |r| {
            r.child(cx.status_label().text_color(danger).font_weight(600))
        })
}
