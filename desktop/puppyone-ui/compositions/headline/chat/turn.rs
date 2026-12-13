use puppyone_ui::prelude::*;

pub fn view(cx: &Ui, turn: Turn) -> View {
    row()
        .gap(px(24.))
        .child(
            column()
                .w(px(220.))
                .child(cx.user_message(turn.id()))
                .child(cx.activity(turn.id())),
        )
        .child(cx.assistant_message(turn.id()).flex_1())
}
