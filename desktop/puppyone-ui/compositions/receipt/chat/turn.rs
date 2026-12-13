use puppyone_ui::prelude::*;

pub fn view(cx: &Ui, turn: Turn) -> View {
    column()
        .gap(px(4.))
        .child(
            cx.user_message(turn.id())
                .compact()
                .font_family("Menlo")
                .text_color(rgb(0x282723))
                .text_size(px(13.))
                .line_height(px(18.)),
        )
        .child(cx.activity(turn.id()))
        .child(cx.assistant_message(turn.id()))
}
