use puppyone_ui::prelude::*;

pub fn view(cx: &Ui, turn: Turn) -> View {
    column()
        .gap(px(16.))
        .child(cx.user_message(turn.id()))
        .child(cx.activity(turn.id()))
        .child(cx.assistant_message(turn.id()))
}
