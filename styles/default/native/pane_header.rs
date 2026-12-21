use po_ui_templates::native::prelude::*;

pub fn view(ui: &mut PaneHeaderUi) -> impl IntoElement {
    let caption = div()
        .flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .pl(px(ui.gap))
        .children(ui.title_view.take())
        .children(ui.location.take().filter(|_| ui.terminal));
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .gap(px(ui.control_gap))
        .child(div().pl(px(ui.mark_inset)).children(ui.mark()))
        .children(ui.caption(caption))
        .children(ui.actions.take())
}
