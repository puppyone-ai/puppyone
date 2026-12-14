use puppyone_ui::prelude::*;

pub fn view(cx: &Ui) -> View {
    row()
        .size_full()
        .bg(cx.theme().canvas)
        .when(cx.sidebar_open(), |r| {
            r.child(cx.sidebar().resizable(px(320.)))
        })
        .child(cx.workbench().flex_1())
        .when(cx.drawer_open(), |r| {
            r.child(cx.context_drawer().resizable(px(560.)))
        })
}
