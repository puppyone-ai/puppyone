use super::*;
use gpui::{
    Context, InteractiveElement as _, IntoElement, Render, StatefulInteractiveElement as _,
    TestAppContext, px, size,
};

struct Padded {
    handle: ScrollHandle,
    content: f32,
}
impl Render for Padded {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .id("scroller")
                .w(px(200.))
                .h(px(100.))
                .pt(px(30.))
                .pb(px(20.))
                .px(px(16.))
                .overflow_y_scroll()
                .track_scroll(&self.handle)
                .child(div().w_full().h(px(self.content)))
                .child(vertical("scrollbar", &self.handle)),
        )
    }
}

#[gpui::test]
fn a_padded_owner_scrolls_only_as_far_as_its_content(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for (content, max) in [(40., 0.), (50., 0.), (90., 40.)] {
        let handle = ScrollHandle::new();
        let (_, cx) = cx.add_window_view(|_, _| Padded {
            handle: handle.clone(),
            content,
        });
        cx.simulate_resize(size(px(400.), px(300.)));
        cx.run_until_parked();
        assert_eq!(handle.max_offset().y, px(max), "content {content}");
        assert_eq!(handle.max_offset().x, px(0.), "content {content}");
    }
}
