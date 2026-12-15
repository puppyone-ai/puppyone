use puppyone_ui::prelude::*;

pub fn view(cx: &Activity) -> View {
    if cx.kind() == ActivityKind::Timeline {
        return row()
            .items_center()
            .gap(px(10.))
            .child(cx.title())
            .child(cx.ribbon().w(px(120.)).h(px(6.)).gap(px(2.)));
    }
    cx.default_view()
}
