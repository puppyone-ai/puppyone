use super::{
    decoration::{Decorations, Surface},
    extension::PlainText,
    style::{Edges, LineHeight, LineStyle, TextStyle},
    *,
};
use crate::file_bench::engines::text::selection::Selection;
use core::prelude::v1::test;

fn plain() -> Box<PlainText> {
    let text = TextStyle {
        size: 15.,
        weight: 500.,
        italic: false,
        mono: false,
        color: rgba(0xfafafaff),
        tabular: false,
        line_height: LineHeight::Factor(1.75),
        face: Default::default(),
    };
    let line = LineStyle {
        padding: Edges::new(0., 0., 3.75, 0.),
        ..LineStyle::new(text)
    };
    Box::new(PlainText {
        line: std::rc::Rc::new(line),
        decorations: Decorations {
            surface: Surface {
                content: Edges::new(48., 48., 48., 48.),
                max_text_width: Some(724.),
                selection: rgba(0x60a5fa47),
                selection_inactive: rgba(0x60a5fa27),
                caret: rgba(0xfafafaff),
                caret_width: 1.,
                background: rgba(0x161616ff),
                link: rgba(0x60a5faff),
                inline_code: Some(rgba(0xb7b7bcff)),
                ..Default::default()
            },
            ..Default::default()
        },
    })
}

fn setup<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<EditorView>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        if cx.try_global::<gpui_kit::component::Theme>().is_none() {
            gpui_kit::init(cx);
        }
        bind_keys(cx);
    });
    let text = text.to_owned();
    let (view, cx) = cx.add_window_view(move |_, cx| EditorView::new(&text, plain(), cx));
    view.update_in(cx, |v, w, cx| v.focus(w, cx));
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    (view, cx)
}

#[gpui::test]
fn typing_motion_deletion_and_history(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, "hello\nworld");
    view.update_in(cx, |v, _, cx| v.set_selection(Selection::cursor(5), cx));
    cx.simulate_input(" there");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("x");
    view.update(cx, |v, _| assert_eq!(v.text(), "hello there\nx\nworld"));
    cx.simulate_keystrokes("alt-backspace");
    view.update(cx, |v, _| assert_eq!(v.text(), "hello there\n\nworld"));
    cx.simulate_keystrokes("secondary-z");
    view.update(cx, |v, _| assert_eq!(v.text(), "hello there\nx\nworld"));
    cx.simulate_keystrokes("secondary-up shift-down");
    view.update(cx, |v, _| {
        let s = v.state().selection;
        assert_eq!((s.anchor, s.from()), (0, 0));
        assert_eq!(
            s.to(),
            12,
            "shift-down extends to the same column of the next row"
        );
    });
    cx.simulate_keystrokes("secondary-a backspace");
    view.update(cx, |v, _| assert_eq!(v.text(), ""));
}

#[gpui::test]
fn layout_centres_the_rail_and_maps_points_to_offsets(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, "one\ntwo");
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    view.update(cx, |v, _| {
        let layout = v.layout().unwrap();
        assert_eq!(layout.blocks.len(), 2);
        let (a, b) = (layout.blocks[0].bounds, layout.blocks[1].bounds);
        assert!(
            (f32::from(a.size.height) - 30.).abs() < 1e-3,
            "26.25 line + 3.75 gap: {a:?}"
        );
        assert!((f32::from(b.top() - a.top()) - 30.).abs() < 1e-3);
        // 48px insets, or centred on the 724px rail in a wider window.
        let w = f32::from(layout.bounds.size.width);
        assert_eq!(
            f32::from(a.left() - layout.bounds.left()),
            48f32.max((w - 724f32.min(w - 96.)) / 2.)
        );
        let caret = layout.caret(4 + 3, false);
        // Kit's row is shifted so its baseline matches Chromium's; the test
        // platform's text system has synthetic metrics, so only bound it.
        let shift = f32::from(caret.row_top - b.top());
        assert!(
            caret.x > a.left() + px(10.) && shift.abs() < 8.,
            "caret {caret:?} block {b:?}"
        );
        assert_eq!(
            layout.offset_at(point(a.left(), b.top() + px(1.))),
            (4, false)
        );
        assert_eq!(
            layout.offset_at(point(a.left() + px(500.), a.top() + px(2.))),
            (3, false)
        );
    });
}

/// A host pane narrower than the window, as the workbench lays editors out.
struct Pane {
    editor: Entity<EditorView>,
}

impl Render for Pane {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .child(div().w(px(160.)))
            .child(div().w(px(420.)).h_full().child(self.editor.clone()))
    }
}

type PaneLayout = (Bounds<Pixels>, Vec<Bounds<Pixels>>, Vec<Bounds<Pixels>>);

/// What the editor published from the frame just drawn.
fn pane_layout(view: &Entity<EditorView>, cx: &App) -> PaneLayout {
    let layout = view.read(cx).layout().expect("laid out on the first frame");
    (
        layout.bounds,
        layout.blocks.iter().map(|b| b.bounds).collect(),
        layout.leaves.iter().map(|l| l.geometry.bounds()).collect(),
    )
}

/// The layout fills the 420px pane at x 160: a 324px column at the 48px
/// gutter that every leaf stays inside.
fn assert_fits_pane((bounds, blocks, leaves): &PaneLayout) {
    assert_eq!(
        (f32::from(bounds.left()), f32::from(bounds.size.width)),
        (160., 420.),
        "the pane, not the window"
    );
    let (left, right) = (bounds.left() + px(48.), bounds.right() - px(48.));
    for b in blocks {
        assert_eq!((b.left(), b.right()), (left, right), "block {b:?}");
    }
    for l in leaves {
        assert!(
            l.left() >= left && l.right() <= right + px(0.5),
            "leaf {l:?} outside the column {left:?}..{right:?}"
        );
    }
    assert!(
        blocks.iter().any(|b| f32::from(b.size.height) > 60.),
        "the long paragraph wraps: {blocks:?}"
    );
}

#[gpui::test]
fn a_new_editor_lays_out_for_its_pane_on_its_first_frame(cx: &mut TestAppContext) {
    cx.update(|cx| {
        if cx.try_global::<gpui_kit::component::Theme>().is_none() {
            gpui_kit::init(cx);
        }
    });
    let long = "a paragraph long enough to wrap inside a narrow pane ".repeat(6);
    let text = format!("{long}\nshort\n{long}");
    let (pane, cx) = cx.add_window_view(|_, cx| Pane {
        editor: cx.new(|cx| EditorView::new(&text, plain(), cx)),
    });
    // Opening a file is a new editor; check the one frame that shows it
    // first, before anything else can draw.
    let open = |cx: &mut VisualTestContext, text: String| {
        cx.update(|w, cx| {
            let editor = pane.update(cx, |p, cx| {
                p.editor = cx.new(|cx| EditorView::new(&text, plain(), cx));
                cx.notify();
                p.editor.clone()
            });
            w.draw(cx).clear(cx);
            (editor.clone(), pane_layout(&editor, cx))
        })
    };
    let (editor, first) = open(cx, format!("{long}\n{long}"));
    assert_fits_pane(&first);
    // The first frame is final: the next one lays out the same.
    let again = cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
        pane_layout(&editor, cx)
    });
    assert_eq!(again, first);
    let (_, other) = open(cx, format!("short\n{long}\n- {long}"));
    assert_fits_pane(&other);
}

// Viewport layout: a frame lays out the blocks near the viewport only.

fn long_document(lines: usize, words: usize) -> String {
    (0..lines)
        .map(|i| format!("Line {i}{}", " word".repeat(words)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Draws until the passes a frame defers (anchoring, reveal) have settled.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..6 {
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }
}

fn caret_in_view(view: &Entity<EditorView>, cx: &mut VisualTestContext) {
    view.read_with(cx, |v, _| {
        let l = v.caches.layout.as_ref().unwrap();
        let head = v.state.selection.head;
        assert!(l.covers(head), "the caret's block is laid out");
        let c = l.caret(head, v.state.selection.upstream);
        assert!(
            c.row_top >= l.bounds.top() && c.row_top + c.row_height <= l.bounds.bottom(),
            "caret row {:?} within {:?}",
            c.row_top,
            l.bounds
        );
    });
}

#[gpui::test]
fn a_long_document_lays_out_only_the_blocks_near_the_viewport(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, &long_document(5000, 0));
    cx.simulate_resize(size(px(900.), px(600.)));
    settle(cx);
    view.read_with(cx, |v, _| {
        let l = v.caches.layout.as_ref().unwrap();
        assert!(l.starts_document && !l.ends_document);
        assert!(l.blocks.len() < 120, "{} blocks laid out", l.blocks.len());
        // Every line still counts toward the document height (30px each).
        assert!(f32::from(l.height) > 5000. * 30.);
    });
    view.update(cx, |v, cx| {
        v.scroll_y = 1e9;
        cx.notify();
    });
    settle(cx);
    view.read_with(cx, |v, _| {
        let l = v.caches.layout.as_ref().unwrap();
        assert!(l.ends_document && !l.starts_document);
        assert!(l.covers(v.state.doc.len()));
        assert_eq!(v.scroll_y, l.max_scroll());
    });
}

#[gpui::test]
fn the_caret_moved_far_outside_the_layout_is_revealed(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, &long_document(5000, 12));
    cx.simulate_keystrokes("secondary-down");
    settle(cx);
    view.read_with(cx, |v, _| {
        assert_eq!(v.state.selection.head, v.state.doc.len())
    });
    caret_in_view(&view, cx);
    cx.simulate_keystrokes("secondary-up");
    settle(cx);
    view.read_with(cx, |v, _| {
        assert_eq!(v.state.selection.head, 0);
        // Back at the top: the reveal margin above the first row, within
        // the content inset.
        assert!(v.scroll_y < 48., "scroll {}", v.scroll_y);
    });
    caret_in_view(&view, cx);
    // A caret scrolled out of view moves by source lines, then comes back.
    view.update(cx, |v, cx| {
        v.scroll_y = 60_000.;
        cx.notify();
    });
    settle(cx);
    cx.simulate_keystrokes("down");
    settle(cx);
    view.read_with(cx, |v, _| {
        assert_eq!(v.state.doc.line_index(v.state.selection.head), 1);
    });
    caret_in_view(&view, cx);
}

#[gpui::test]
fn page_down_walks_a_long_document_with_the_caret_in_view(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, &long_document(400, 12));
    let end = view.read_with(cx, |v, _| v.state.doc.len());
    let mut last = 0;
    for _ in 0..80 {
        cx.simulate_keystrokes("pagedown");
        settle(cx);
        caret_in_view(&view, cx);
        let head = view.read_with(cx, |v, _| v.state.selection.head);
        assert!(head > last || head == end, "page down moved forward");
        last = head;
        if head == end {
            break;
        }
    }
    assert_eq!(last, end);
}

#[gpui::test]
fn corrected_estimates_above_the_viewport_do_not_move_what_is_shown(cx: &mut TestAppContext) {
    // Long lines: estimated from their length, laid out on fewer rows here,
    // so blocks coming into view above the viewport are shorter than planned.
    let (view, cx) = setup(cx, &long_document(3000, 30));
    view.update(cx, |v, cx| {
        v.scroll_y = 40_000.;
        cx.notify();
    });
    settle(cx);
    let row_of = |view: &Entity<EditorView>, cx: &mut VisualTestContext, offset: usize| {
        view.read_with(cx, |v, _| {
            let l = v.caches.layout.as_ref().unwrap();
            f32::from(l.caret(offset, false).row_top - l.bounds.top())
        })
    };
    // The line at the top of the viewport.
    let line = view.read_with(cx, |v, _| {
        let l = v.caches.layout.as_ref().unwrap();
        let (offset, _) = l.offset_at(point(l.bounds.left() + px(300.), l.bounds.top() + px(40.)));
        v.state.doc.line_range(v.state.doc.line_index(offset)).start
    });
    let mut y = row_of(&view, cx, line);
    let start = view.read_with(cx, |v, _| v.scroll_y);
    let mut steps = 0.;
    for _ in 0..40 {
        steps += 1.;
        view.update(cx, |v, cx| {
            v.scroll_y -= 24.;
            cx.notify();
        });
        settle(cx);
        let next = row_of(&view, cx, line);
        // Scroll snaps to device pixels (2x here): a correction may round
        // by one of them.
        assert!(
            (next - (y + 24.)).abs() <= 0.5,
            "moved {} instead of 24",
            next - y
        );
        y = next;
        if y > 400. {
            break;
        }
    }
    // Where blocks came into view shorter than estimated, the scroll absorbed
    // the difference (`travelled` exceeds the steps) instead of the content
    // jumping; the per-step check above is the property. Whether a correction
    // happens while scrolling depends on the faces and on whether background
    // measurement got there first (it does on slow, instrumented runs), so
    // its absence is not a failure.
    let travelled = start - view.read_with(cx, |v, _| v.scroll_y);
    assert!(travelled >= steps * 24. - 1., "scrolled less than asked");
}

#[gpui::test]
fn markdown_link_pointer_gesture_preserves_selection_and_cancels_drag(cx: &mut TestAppContext) {
    use crate::file_bench::{
        navigation::{Document, ReferenceContext, ReferenceIndex},
        viewers::markdown::MarkdownExtension,
    };
    use std::{cell::RefCell, rc::Rc, sync::Arc};
    let source = "# Title\n\n[[Target|label]]\n\n[jump](#title)\n";
    let (view, cx) = setup(cx, source);
    view.update(cx, |v, cx| {
        let mut markdown = MarkdownExtension::new(true, crate::typography::Scale::Medium);
        markdown.references = Some(ReferenceContext {
            source: "source.md".into(),
            index: Arc::new(ReferenceIndex::new(vec![Document {
                path: "Target.md".into(),
                name: "Target.md".into(),
            }])),
        });
        v.replace_extension_for_tests(Box::new(markdown), cx);
        v.set_selection(Selection::cursor(2), cx);
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &editor::EditorEvent, _| {
            sink.borrow_mut().push(event.clone())
        })
        .detach();
    });
    let at = view.read_with(cx, |v, _| {
        v.caches
            .layout
            .as_ref()
            .unwrap()
            .range_boxes(source.find("label").unwrap()..source.find("label").unwrap() + 5)[0]
            .center()
    });
    let down = |position| MouseDownEvent {
        button: MouseButton::Left,
        position,
        click_count: 1,
        modifiers: Modifiers::secondary_key(),
        ..Default::default()
    };
    let up = |position| MouseUpEvent {
        button: MouseButton::Left,
        position,
        click_count: 1,
        modifiers: Modifiers::secondary_key(),
    };
    view.update_in(cx, |v, w, cx| {
        let anchor = v.state.selection.anchor;
        v.mouse_down(&down(at), w, cx);
        v.mouse_up(&up(at), w, cx);
        assert_eq!(v.state.selection.anchor, anchor);
        assert_eq!(v.text(), source);
    });
    assert_eq!(
        *events.borrow(),
        vec![editor::EditorEvent::OpenPaths(vec!["Target.md".into()])]
    );
    events.borrow_mut().clear();
    // Leaving the threshold cancels even if the pointer returns before release.
    view.update_in(cx, |v, w, cx| {
        v.mouse_down(&down(at), w, cx);
        v.mouse_move(
            &MouseMoveEvent {
                position: at + point(px(5.), px(0.)),
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            },
            w,
            cx,
        );
        v.mouse_move(
            &MouseMoveEvent {
                position: at,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            },
            w,
            cx,
        );
        v.mouse_up(&up(at), w, cx);
        assert!(v.pointer.link_press.is_none());
        v.set_selection(Selection::cursor(0), cx);
    });
    assert!(events.borrow().is_empty());
    // Empty margins must not activate the link through nearest-caret clamping.
    view.update_in(cx, |v, w, cx| {
        let margin = point(px(1.), at.y);
        v.mouse_down(&down(margin), w, cx);
        v.mouse_up(&up(margin), w, cx);
        v.set_selection(Selection::cursor(0), cx);
    });
    assert!(events.borrow().is_empty());
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    let jump = view.read_with(cx, |v, _| {
        v.caches
            .layout
            .as_ref()
            .unwrap()
            .range_boxes(source.find("jump").unwrap()..source.find("jump").unwrap() + 4)[0]
            .center()
    });
    view.update_in(cx, |v, w, cx| {
        v.mouse_down(&down(jump), w, cx);
        v.mouse_up(&up(jump), w, cx);
        assert_eq!(v.state.selection.anchor, 2);
        assert_eq!(v.state.revision, 0);
        assert_eq!(v.text(), source);
    });
    assert!(
        events.borrow().is_empty(),
        "heading navigation is not a document edit"
    );
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    view.update_in(cx, |v, w, cx| {
        v.mouse_down(&down(at), w, cx);
        assert!(v.pointer.link_press.is_some());
        v.set_read_only(true, cx);
        v.set_read_only(false, cx);
        v.mouse_up(&up(at), w, cx);
        v.set_selection(Selection::cursor(2), cx);
    });
    assert!(
        events.borrow().is_empty(),
        "a save/modal barrier cancels the old gesture"
    );
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    view.update_in(cx, |v, w, cx| {
        v.mouse_down(&down(at), w, cx);
        assert!(v.pointer.link_press.is_some());
        v.replace_text("Changed on disk", cx);
        v.mouse_up(&up(at), w, cx);
    });
    assert!(
        events.borrow().is_empty(),
        "an old revision cannot activate a link"
    );
}

#[gpui::test]
fn double_click_and_drag_with_stale_layout_clamp_safely(cx: &mut TestAppContext) {
    let initial = "alpha beta gamma delta epsilon\nsecond line here";
    let (view, cx) = setup(cx, initial);
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });

    let far_right = view.read_with(cx, |v, _| {
        let layout = v.caches.layout.as_ref().unwrap();
        let start = initial.find("epsilon").unwrap();
        layout.range_boxes(start..start + 7)[0].center()
    });

    // Shrink the document to multi-byte UTF-8 ("中文") WITHOUT drawing a frame,
    // so `layout.revision != state.revision` and `far_right` maps to a byte
    // offset (> 20) well past `"中文".len()` (6), and also test an offset landing
    // inside a 3-byte UTF-8 character (`offset = 2` -> `"中文"`).
    view.update_in(cx, |v, w, cx| {
        v.replace_text("中文", cx);
        assert_ne!(v.caches.layout.as_ref().unwrap().revision, v.state.revision);

        v.mouse_down(
            &MouseDownEvent {
                button: MouseButton::Left,
                position: far_right,
                click_count: 2,
                ..Default::default()
            },
            w,
            cx,
        );
        assert_eq!(v.state.selection, Selection::range(0, 6));

        v.mouse_move(
            &MouseMoveEvent {
                position: far_right,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            },
            w,
            cx,
        );
        v.mouse_up(
            &MouseUpEvent {
                button: MouseButton::Left,
                position: far_right,
                click_count: 2,
                ..Default::default()
            },
            w,
            cx,
        );
    });

    // Also verify when the old layout offset lands mid-codepoint (e.g. byte 1 or 2 of "中文").
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    view.update_in(cx, |v, _, cx| v.replace_text("ab third", cx));
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    let byte_two = view.read_with(cx, |v, _| {
        let layout = v.caches.layout.as_ref().unwrap();
        layout.range_boxes(1..2)[0].right_center()
    });
    view.update_in(cx, |v, w, cx| {
        // Replace "ab third" (where `byte_two` hits byte ~2) with "中文 word"
        // (where byte 2 is inside '中' = 0..3) and immediately double-click & triple-click.
        v.replace_text("中文 word", cx);
        assert_ne!(v.caches.layout.as_ref().unwrap().revision, v.state.revision);

        v.mouse_down(
            &MouseDownEvent {
                button: MouseButton::Left,
                position: byte_two,
                click_count: 2,
                ..Default::default()
            },
            w,
            cx,
        );
        let s = v.state.selection;
        assert!(v.text().is_char_boundary(s.anchor) && v.text().is_char_boundary(s.head));

        v.mouse_down(
            &MouseDownEvent {
                button: MouseButton::Left,
                position: far_right,
                click_count: 3,
                ..Default::default()
            },
            w,
            cx,
        );
        let s = v.state.selection;
        assert_eq!((s.from(), s.to()), (0, "中文 word".len()));
    });
}

/// The document's history stays within its step budget through a destroyed
/// view: the newest 200 steps and a pending redo reach the next view.
#[gpui::test]
fn a_bounded_history_keeps_its_newest_steps_and_redo_through_a_new_view(cx: &mut TestAppContext) {
    use crate::file_bench::{
        document_session::models::DocumentModels,
        engines::text::{
            change::ChangeSet,
            history::MAX_STEPS,
            state::{Transaction, UserEvent},
        },
    };
    let models = DocumentModels::default();
    let handle = models.handle();
    let first = cx.update(|cx| {
        cx.new(|cx| {
            let mut view = EditorView::new("", plain(), cx);
            view.attach_model(&handle);
            view
        })
    });
    first.update(cx, |view, cx| {
        for _ in 0..220 {
            let end = view.text().len();
            view.dispatch(
                Transaction::edit(ChangeSet::replace(end..end, "x"), None, UserEvent::Command),
                cx,
            );
        }
        view.undo(false, cx);
        assert_eq!(view.text().len(), 219);
    });
    let released = first.downgrade();
    drop(first);
    // Dropped entities are released when the effect cycle ends.
    cx.update(|_| {});
    assert!(released.upgrade().is_none());
    let second = cx.update(|cx| {
        cx.new(|cx| {
            let mut view = EditorView::new(&"x".repeat(219), plain(), cx);
            view.attach_model(&handle);
            view
        })
    });
    second.update(cx, |view, cx| {
        view.undo(true, cx);
        assert_eq!(view.text().len(), 220, "the pending redo survived");
        let mut undone = 0;
        while view.history.can_undo() {
            view.undo(false, cx);
            undone += 1;
        }
        assert_eq!(undone, MAX_STEPS);
        assert_eq!(view.text().len(), 220 - MAX_STEPS);
    });
}

/// Resizing the window wraps every paragraph again and estimates again the
/// blocks above the viewport that were never laid out: the text at the
/// viewport top stays where it is, through any number of resizes.
#[gpui::test]
fn resizing_the_window_keeps_the_text_at_the_viewport_top(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, &long_document(400, 120));
    cx.simulate_resize(size(px(900.), px(700.)));
    settle(cx);
    view.update(cx, |v, cx| {
        v.scroll_y = 20_013.;
        cx.notify();
    });
    settle(cx);
    let row_of = |view: &Entity<EditorView>, cx: &mut VisualTestContext, offset: usize| {
        view.read_with(cx, |v, _| {
            let l = v.caches.layout.as_ref().unwrap();
            f32::from(l.caret(offset, false).row_top - l.bounds.top())
        })
    };
    // The first character of the top row (what the view anchors): a later
    // one on that row may wrap to the next row at another width.
    let offset = view.read_with(cx, |v, _| {
        let l = v.caches.layout.as_ref().unwrap();
        l.offset_at(point(l.bounds.left() + px(1.), l.bounds.top() + px(2.)))
            .0
    });
    let row = row_of(&view, cx, offset);
    for width in [700., 560., 480., 640., 820., 900.].repeat(3) {
        cx.simulate_resize(size(px(width), px(700.)));
        settle(cx);
        let now = row_of(&view, cx, offset);
        // Scroll snaps to device pixels (2x here).
        assert!(
            (now - row).abs() <= 0.5,
            "at {width}px the top text moved {}",
            now - row
        );
    }
}

/// Links are followable beyond the live, editable case: a read-only
/// document (a large file) follows on click; source text follows on
/// ⌘/Ctrl-click (a plain click places the caret) and on ⌘/Ctrl-Enter at the
/// caret; a followable link shows the pointing hand.
#[gpui::test]
fn links_follow_in_read_only_and_source_text_and_show_a_pointer(cx: &mut TestAppContext) {
    use crate::file_bench::{
        navigation::{Document, ReferenceContext, ReferenceIndex},
        viewers::markdown::MarkdownExtension,
    };
    use std::{cell::RefCell, rc::Rc, sync::Arc};
    let source = "# Title\n\n[[Target|label]] and text\n";
    let (view, cx) = setup(cx, source);
    let install = |live: bool, view: &Entity<EditorView>, cx: &mut VisualTestContext| {
        view.update(cx, |v, cx| {
            let mut markdown = MarkdownExtension::new(true, crate::typography::Scale::Medium);
            markdown.live = live;
            markdown.references = Some(ReferenceContext {
                source: "source.md".into(),
                index: Arc::new(ReferenceIndex::complete(vec![Document {
                    path: "Target.md".into(),
                    name: "Target.md".into(),
                }])),
            });
            v.replace_extension_for_tests(Box::new(markdown), cx);
            v.set_selection(Selection::cursor(2), cx);
        });
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
    };
    install(true, &view, cx);
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, event: &editor::EditorEvent, _| {
            if let editor::EditorEvent::OpenPaths(paths) = event {
                sink.borrow_mut().push(paths.clone())
            }
        })
        .detach();
    });
    let label = |view: &Entity<EditorView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |v, _| {
            let at = source.find("label").unwrap();
            v.caches.layout.as_ref().unwrap().range_boxes(at..at + 5)[0].center()
        })
    };
    let click = |view: &Entity<EditorView>, at, modifiers, cx: &mut VisualTestContext| {
        view.update_in(cx, |v, w, cx| {
            v.mouse_down(
                &MouseDownEvent {
                    button: MouseButton::Left,
                    position: at,
                    click_count: 1,
                    modifiers,
                    ..Default::default()
                },
                w,
                cx,
            );
            v.mouse_up(
                &MouseUpEvent {
                    button: MouseButton::Left,
                    position: at,
                    click_count: 1,
                    modifiers,
                },
                w,
                cx,
            );
        });
    };
    // Editable live preview: plain click edits; ⌘/Ctrl hover shows the
    // pointing hand (including on modifier press without moving), and
    // ⌘/Ctrl-click follows.
    let at = label(&view, cx);
    let hover = |view: &Entity<EditorView>,
                 position,
                 modifiers,
                 cx: &mut VisualTestContext| {
        view.update_in(cx, |v, w, cx| {
            v.mouse_move(
                &MouseMoveEvent {
                    position,
                    modifiers,
                    ..Default::default()
                },
                w,
                cx,
            );
            v.pointer.over_link
        })
    };
    assert!(!hover(&view, at, Modifiers::default(), cx));
    assert!(view.update_in(cx, |v, w, cx| {
        v.modifiers_changed(
            &ModifiersChangedEvent {
                modifiers: Modifiers::secondary_key(),
                ..Default::default()
            },
            w,
            cx,
        );
        v.pointer.over_link
    }));
    assert!(!view.update_in(cx, |v, w, cx| {
        v.modifiers_changed(
            &ModifiersChangedEvent {
                modifiers: Modifiers::default(),
                ..Default::default()
            },
            w,
            cx,
        );
        v.pointer.over_link
    }));
    assert!(hover(&view, at, Modifiers::secondary_key(), cx));
    assert!(!hover(&view, point(px(1.), px(1.)), Modifiers::secondary_key(), cx));

    // ⌘/Ctrl-click on a rendered link follows it without editing.
    click(&view, at, Modifiers::secondary_key(), cx);
    assert_eq!(events.borrow().len(), 1, "⌘/Ctrl-click follows in live preview");

    // Plain click in editable live preview places the caret and reveals source.
    click(&view, at, Modifiers::default(), cx);
    assert_eq!(
        events.borrow().len(),
        1,
        "a plain click in editable live preview places the caret to edit"
    );
    // Once revealed, ⌘/Ctrl-click on the label still follows it.
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    click(&view, label(&view, cx), Modifiers::secondary_key(), cx);
    assert_eq!(
        events.borrow().len(),
        2,
        "⌘/Ctrl-click follows a revealed link in live preview"
    );

    // Read-only live preview: plain hover shows pointing hand and plain click follows.
    view.update(cx, |v, cx| v.set_read_only(true, cx));
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    let at = label(&view, cx);
    assert!(hover(&view, at, Modifiers::default(), cx));
    click(&view, at, Modifiers::default(), cx);
    assert_eq!(events.borrow().len(), 3, "read-only documents follow links");
    view.update(cx, |v, cx| v.set_read_only(false, cx));

    // Source text: a plain click places the caret, ⌘/Ctrl-click follows.
    install(false, &view, cx);
    let at = label(&view, cx);
    click(&view, at, Modifiers::default(), cx);
    assert_eq!(events.borrow().len(), 3, "a plain click in source text edits");
    assert!(!hover(&view, at, Modifiers::default(), cx));
    assert!(hover(&view, at, Modifiers::secondary_key(), cx));
    click(&view, at, Modifiers::secondary_key(), cx);
    assert_eq!(events.borrow().len(), 4);

    // ⌘/Ctrl-Enter follows the link at the caret, and nothing elsewhere.
    view.update(cx, |v, cx| {
        v.set_selection(Selection::cursor(source.find("label").unwrap() + 2), cx);
        assert!(v.follow_link_at_caret(cx));
        v.set_selection(Selection::cursor(source.find("text").unwrap()), cx);
        assert!(!v.follow_link_at_caret(cx));
    });
    assert_eq!(
        *events.borrow(),
        vec![vec!["Target.md".to_string()]; 5]
    );
}
