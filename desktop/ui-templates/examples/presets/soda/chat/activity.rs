use puppyone_ui::prelude::*;

pub fn view(cx: &Activity) -> View {
    let (ink, muted, accent, danger) = if cx.is_dark() {
        (rgb(0xddd6f5), rgb(0xafa2cf), rgb(0xb59aff), rgb(0xff859a))
    } else {
        (rgb(0x3a3254), rgb(0x71658e), rgb(0x7050db), rgb(0xb42a50))
    };
    if cx.kind() == ActivityKind::Timeline {
        let (think, explore, run, edit, output) = if cx.is_dark() {
            (
                rgb(0x3b3360),
                rgb(0x9b82ff),
                rgb(0x6b3555),
                rgb(0x3fbf97),
                rgb(0xe0975a),
            )
        } else {
            (
                rgb(0xd9d2ff),
                rgb(0x7b5cff),
                rgb(0xffc7da),
                rgb(0x62d5b0),
                rgb(0xffb86b),
            )
        };

        return row()
            .items_center()
            .gap(px(10.))
            .text_size(px(13.))
            .text_color(muted)
            .font_weight(600)
            .child(cx.title())
            .child(
                cx.ribbon()
                    .w(px(120.))
                    .h(px(8.))
                    .rounded(px(4.))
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

    let tint = match cx.kind() {
        ActivityKind::Edit => {
            if cx.is_dark() {
                rgb(0x5dd6b0)
            } else {
                rgb(0x087a5c)
            }
        }
        ActivityKind::Command => {
            if cx.is_dark() {
                rgb(0xffb881)
            } else {
                rgb(0xad510d)
            }
        }
        _ => accent,
    };
    let pill = if cx.is_dark() {
        rgba(0xbaa4ff1e)
    } else {
        rgba(0x7c5aff14)
    };
    let line = row()
        .items_center()
        .gap(px(7.))
        .padding([2., 6., 2., 6.])
        .rounded(px(13.))
        .text_size(px(13.))
        .text_color(muted)
        .child(cx.icon().text_color(tint))
        .child(
            cx.title()
                .font_weight(600)
                .when(cx.kind() != ActivityKind::Thinking, |v| {
                    v.padding([2., 8., 2., 8.])
                        .rounded(px(11.))
                        .bg(pill)
                        .text_color(tint)
                }),
        )
        .child(cx.summary().text_color(ink))
        .child(cx.facts())
        .child(cx.diff_stats())
        .when(cx.status() == ActivityStatus::Failed, |r| {
            r.child(cx.status_label().text_color(danger).font_weight(600))
        })
        .when(cx.status() == ActivityStatus::Running, |r| r.bg(pill));
    column()
        .gap(px(4.))
        .child(line)
        .child(cx.body().bg(pill).rounded(px(12.)).p(px(4.)))
}
