use puppyone_ui::prelude::*;

pub fn view(_cx: &Ui, _id: SessionId) -> View {
    puppyone_ui::Kind::Composer.view()
}
