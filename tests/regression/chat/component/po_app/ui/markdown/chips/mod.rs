use super::super::{RenderActions, WorkspaceMediaSource, render_with_actions};
use crate::ui::appearance::ActiveAppearance;
use gpui::{
    Bounds, Context, Modifiers, Render, TestAppContext, VisualTestContext, Window, div, prelude::*,
    px, size,
};
use std::cell::RefCell;
use std::rc::Rc;

struct Host {
    markdown: String,
    actions: RenderActions,
}

impl Render for Host {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        div().w(px(640.)).child(render_with_actions(
            &self.markdown,
            palette,
            "chips-policy-test",
            1,
            600.,
            self.actions.clone(),
            window,
            cx,
        ))
    }
}

#[gpui::test]
fn standalone_html_pdf_csv_links_render_minimal_claude_artifact_cards_while_code_stays_chip(
    cx: &mut TestAppContext,
) {
    let html_src =
        "<!doctype html><html><head><title>二次加密</title></head><body>Demo</body></html>";
    let csv_src = "name,score\nAlice,98\nBob,84\n";
    let opened: Rc<RefCell<Vec<String>>> = Rc::default();
    let opened_cb = opened.clone();
    let source = WorkspaceMediaSource::from_loader("ws:chips-policy", move |rel| match rel {
        "demos/double-encryption.html" => Some(html_src.as_bytes().to_vec()),
        "data/sales.csv" => Some(csv_src.as_bytes().to_vec()),
        _ => None,
    });

    let markdown = "\
[打开 HTML 互动演示：二次加密是怎么回事？](./demos/double-encryption.html)

[季度报告](reports/q4.pdf)

[销售数据](data/sales.csv)

[主入口](src/app/mod.rs:42)
"
    .to_owned();

    let actions = RenderActions {
        workspace_root: None,
        media_source: Some(source),
        on_open_file: Some(Rc::new(move |p, _, _| {
            opened_cb.borrow_mut().push(p);
        })),
        on_open_url: None,
        ..Default::default()
    };

    let (_, cx) = cx.add_window_view(|_, _| Host { markdown, actions });

    let draw_once = |cx: &mut VisualTestContext| {
        cx.update(|window, app| {
            window.resize(size(px(680.), px(900.)));
            window.draw(app).clear(app);
        });
        cx.run_until_parked();
    };
    draw_once(cx);
    draw_once(cx);

    let html_card = cx
        .debug_bounds("agent-markdown-html-link-card:打开 HTML 互动演示：二次加密是怎么回事？")
        .expect("standalone .html link must render as a minimal Claude-style Artifact Card");
    assert!(
        html_card.size.height < px(90.),
        "Claude-style Artifact Card must stay compact (~56px), got {:?}",
        html_card.size.height
    );
    assert!(
        cx.debug_bounds("agent-markdown-artifact-card:PDF:季度报告")
            .is_some(),
        "standalone .pdf link must render as a minimal Artifact Card"
    );
    assert!(
        cx.debug_bounds("agent-markdown-artifact-card:CSV:销售数据")
            .is_some(),
        "standalone .csv link must render as a minimal Artifact Card"
    );
    assert!(
        cx.debug_bounds("agent-markdown-chip:主入口").is_some(),
        "code file link must stay a compact chip rather than expanding into a card"
    );

    let _: Bounds<gpui::Pixels> = html_card;
    cx.simulate_click(html_card.center(), Modifiers::none());
    assert_eq!(
        *opened.borrow(),
        vec!["./demos/double-encryption.html".to_owned()]
    );
}
