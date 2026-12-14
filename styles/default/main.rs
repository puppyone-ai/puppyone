use puppyone_ui::prelude::*;

#[path = "panes.rs"]
pub mod panes;

pub fn view(cx: &Ui) -> View {
    row()
        .size_full()
        .bg(cx.theme().canvas)
        .when(cx.sidebar_open(), |r| {
            r.child(cx.sidebar().resizable(px(panes::DEFAULT_EXPLORER_WIDTH)))
        })
        .child(cx.workbench().flex_1())
        .when(cx.drawer_open(), |r| {
            r.child(
                cx.context_drawer()
                    .resizable(px(panes::DEFAULT_RIGHT_SIDEBAR_WIDTH)),
            )
        })
}
