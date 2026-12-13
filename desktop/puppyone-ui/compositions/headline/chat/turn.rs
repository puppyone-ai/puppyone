use puppyone_ui::prelude::*;

pub fn view(cx: &Ui, turn: Turn) -> View {
    let wide = cx.width() >= 960.;
    let prompt = column()
        .gap(px(12.))
        .child(
            cx.user_message(turn.id())
                .compact()
                .text_size(px(if wide { 21. } else { 17. }))
                .line_height(px(if wide { 26. } else { 22. }))
                .font_weight(600)
                .text_color(rgb(if cx.is_dark() { 0xff4b3e } else { 0xe5322d })),
        )
        .child(cx.activity(turn.id()).compact());
    let answer = cx.assistant_message(turn.id());
    if wide {
        row()
            .gap(px(if cx.width() > 1140. { 44. } else { 24. }))
            .child(prompt.w(px(if cx.width() > 1140. { 230. } else { 180. })))
            .child(answer.flex_1())
    } else {
        column().gap(px(8.)).child(prompt).child(answer)
    }
}
