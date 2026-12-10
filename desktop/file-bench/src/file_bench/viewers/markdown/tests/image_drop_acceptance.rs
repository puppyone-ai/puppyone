//! `markdownImageDropPreview.test.ts`, `markdownImageDropInsert.test.tsx`: an
//! image dragged over the document previews the block boundary nearest the
//! pointer, a release inserts at the boundary shown, as one undo step, and a
//! read-only document or a point outside the view takes nothing.
use super::setup;
use crate::file_bench::viewers::markdown::image_drop;
use gpui::{Pixels, Point, TestAppContext, point, px};

const TEXT: &str = "First paragraph\n\nSecond paragraph\n";

fn draw(cx: &mut gpui::VisualTestContext) {
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
}

#[gpui::test]
fn an_image_drop_previews_the_nearest_boundary_and_inserts_there_once(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, TEXT);
    draw(cx);
    // Between the paragraphs, and in the first one's top half.
    let (between, top_half, outside): (Point<Pixels>, Point<Pixels>, Point<Pixels>) = view
        .read_with(cx, |v, _| {
            let layout = v.layout().unwrap();
            let x = (layout.bounds.left() + layout.bounds.right()) / 2.;
            let first = layout.caret(15, true);
            let second = layout.caret(17, false);
            (
                point(x, (first.row_top + first.row_height + second.row_top) / 2.),
                point(x, first.row_top + px(1.)),
                point(x, layout.bounds.bottom() + px(10.)),
            )
        });
    assert!(!view.update(cx, |v, cx| image_drop::preview(v, outside, cx)));
    assert!(view.update(cx, |v, cx| image_drop::preview(v, top_half, cx)));
    assert!(view.update(cx, |v, cx| image_drop::preview(v, between, cx)));
    draw(cx);
    // The release keeps the boundary shown, wherever it lands.
    let position = view.update(cx, |v, cx| image_drop::capture(v, top_half, cx));
    assert_eq!(position, Some(15));
    assert!(view.update(cx, |v, cx| image_drop::insert(
        v,
        15,
        "![shot](img/shot.png)",
        cx
    )));
    view.read_with(cx, |v, _| {
        assert_eq!(
            v.text(),
            "First paragraph\n\n![shot](img/shot.png)\n\nSecond paragraph\n"
        );
        assert_eq!(v.state().selection.head, 38, "the caret follows the image");
    });
    cx.simulate_keystrokes("secondary-z");
    view.read_with(cx, |v, _| assert_eq!(v.text(), TEXT, "one undo step"));

    // A point in the first paragraph's top half inserts before it.
    draw(cx);
    assert!(view.update(cx, |v, cx| image_drop::preview(v, top_half, cx)));
    assert_eq!(
        view.update(cx, |v, cx| image_drop::capture(v, top_half, cx)),
        Some(0)
    );
    // Nothing previewed and nothing shown after a capture.
    assert_eq!(
        view.update(cx, |v, cx| image_drop::capture(v, outside, cx)),
        None
    );

    // A read-only document takes no image.
    view.update(cx, |v, cx| v.set_read_only(true, cx));
    draw(cx);
    assert!(!view.update(cx, |v, cx| image_drop::preview(v, between, cx)));
    assert!(!view.update(cx, |v, cx| image_drop::insert(v, 15, "![a](a.png)", cx)));
    view.read_with(cx, |v, _| assert_eq!(v.text(), TEXT));
}
