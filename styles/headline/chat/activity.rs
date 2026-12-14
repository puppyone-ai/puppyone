use puppyone_ui::prelude::*;

pub fn view(cx: &Activity) -> View {
    let (ink, muted, accent, danger) = if cx.is_dark() {
        (rgb(0xeeebe5), rgb(0xa9a59e), rgb(0xff4b3e), rgb(0xff7966))
    } else {
        (rgb(0x111111), rgb(0x615f57), rgb(0xe5322d), rgb(0xb22719))
    };

    if cx.kind() == ActivityKind::Timeline {
        return row().text_size(px(12.)).text_color(muted).child(cx.title());
    }
    let headline = cx
        .title()
        .when(cx.status() == ActivityStatus::Running, |v| {
            v.text_color(accent).font_weight(700)
        });
    row()
        .items_center()
        .gap(px(5.))
        .padding([4., 0., 4., 0.])
        .text_color(muted)
        .text_size(px(12.))
        .line_height(px(17.))
        .child(headline)
        .child(
            cx.summary()
                .text_color(ink)
                .when(cx.kind() == ActivityKind::Command, |v| v.text_size(px(11.))),
        )
        .when(cx.status() == ActivityStatus::Failed, |r| {
            r.child(cx.status_label().text_color(danger))
        })
        .child(div().flex_1())
        .child(cx.duration().text_size(px(11.)))
}
