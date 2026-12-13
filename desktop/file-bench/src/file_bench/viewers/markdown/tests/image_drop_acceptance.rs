//! `markdownImageDropPreview.test.ts`, `markdownImageDropInsert.test.tsx`: an
//! image dragged over the document previews the block boundary nearest the
//! pointer, a release inserts at the boundary shown, as one undo step, and a
//! read-only document or a point outside the view takes nothing.
use super::setup;
use crate::file_bench::viewers::markdown::image_drop::{
    self,
    Insert::{Block, Inline},
};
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
    assert!(!view.update(cx, |v, cx| image_drop::preview(v, outside, Block, cx)));
    assert!(view.update(cx, |v, cx| image_drop::preview(v, top_half, Block, cx)));
    assert!(view.update(cx, |v, cx| image_drop::preview(v, between, Block, cx)));
    draw(cx);
    // The release keeps the boundary shown, wherever it lands.
    let position = view.update(cx, |v, cx| image_drop::capture(v, top_half, Block, cx));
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
    assert!(view.update(cx, |v, cx| image_drop::preview(v, top_half, Block, cx)));
    assert_eq!(
        view.update(cx, |v, cx| image_drop::capture(v, top_half, Block, cx)),
        Some(0)
    );
    // Nothing previewed and nothing shown after a capture.
    assert_eq!(
        view.update(cx, |v, cx| image_drop::capture(v, outside, Block, cx)),
        None
    );

    // A read-only document takes no image.
    view.update(cx, |v, cx| v.set_read_only(true, cx));
    draw(cx);
    assert!(!view.update(cx, |v, cx| image_drop::preview(v, between, Block, cx)));
    assert!(!view.update(cx, |v, cx| image_drop::insert(v, 15, "![a](a.png)", cx)));
    view.read_with(cx, |v, _| assert_eq!(v.text(), TEXT));
}

/// Obsidian's file drop: another workspace file dragged over the text shows
/// a caret where the pointer is; a release inserts `[[name]]` there, named
/// the way the document's links find it, as one undo step. Off the text (a
/// code block) and in a read-only document nothing goes in.
#[gpui::test]
fn a_file_drop_inserts_a_wiki_link_at_the_pointer(cx: &mut TestAppContext) {
    use crate::file_bench::{
        engines::view::extension::config_transaction,
        navigation::{Document, ReferenceContext, ReferenceIndex},
        viewers::markdown::SetReferences,
    };
    const TEXT: &str = "Read this first\n\n```\ncode\n```\n";
    let (view, cx) = super::setup(cx, TEXT);
    let documents = ["notes/a.md", "notes/Plan.md", "x/dup.md", "y/dup.md"]
        .iter()
        .map(|p| Document {
            path: (*p).into(),
            name: p.rsplit('/').next().unwrap().into(),
        })
        .collect();
    let references = ReferenceContext {
        source: "notes/a.md".into(),
        index: std::sync::Arc::new(ReferenceIndex::complete(documents)),
    };
    view.update(cx, |v, cx| {
        v.dispatch(config_transaction(SetReferences(Some(references))), cx)
    });
    draw(cx);
    // Just after "Read", and on the code line.
    let (after_read, on_code): (Point<Pixels>, Point<Pixels>) = view.read_with(cx, |v, _| {
        let layout = v.layout().unwrap();
        let read = layout.caret(4, false);
        let code = layout.caret(21, false);
        (
            point(read.x, read.row_top + read.row_height / 2.),
            point(code.x, code.row_top + code.row_height / 2.),
        )
    });
    assert!(view.update(cx, |v, cx| image_drop::preview(v, after_read, Inline, cx)));
    draw(cx);
    assert_eq!(
        view.update(cx, |v, cx| image_drop::capture(v, after_read, Inline, cx)),
        Some(4)
    );
    assert!(view.update(cx, |v, cx| image_drop::insert_link(
        v,
        4,
        "notes/a.md",
        "notes/Plan.md",
        cx
    )));
    view.read_with(cx, |v, _| {
        assert_eq!(v.text(), "Read[[Plan]] this first\n\n```\ncode\n```\n");
        assert_eq!(v.state().selection.head, 12, "the caret follows the link");
    });
    cx.simulate_keystrokes("secondary-z");
    view.read_with(cx, |v, _| assert_eq!(v.text(), TEXT, "one undo step"));

    // A shared name takes the path.
    assert!(view.update(cx, |v, cx| image_drop::insert_link(
        v,
        0,
        "notes/a.md",
        "x/dup.md",
        cx
    )));
    view.read_with(cx, |v, _| assert!(v.text().starts_with("[[x/dup]]Read")));
    cx.simulate_keystrokes("secondary-z");

    // No link in code.
    draw(cx);
    let code_offset = TEXT.find("code").unwrap() + 2;
    assert!(!view.update(cx, |v, cx| image_drop::preview(v, on_code, Inline, cx)));
    assert!(!view.update(cx, |v, cx| image_drop::insert_link(
        v,
        code_offset,
        "notes/a.md",
        "notes/Plan.md",
        cx
    )));

    // A read-only document takes no link.
    view.update(cx, |v, cx| v.set_read_only(true, cx));
    draw(cx);
    assert!(!view.update(cx, |v, cx| image_drop::preview(v, after_read, Inline, cx)));
    view.read_with(cx, |v, _| assert_eq!(v.text(), TEXT));
}
