//! The heading outline rail in a live editor (product
//! `markdownHeadingOutline.ts`): when it shows, its place in the gutter,
//! the current heading, hover and focus opening the list with its 140ms
//! close grace, jumping from a tick, an item and the keyboard, and the
//! outline read once per document revision.
use super::setup_with_focus;
use crate::file_bench::engines::view::extension::config_transaction;
use crate::file_bench::{
    engines::{text::selection::Selection, view::EditorView},
    viewers::markdown::{
        SetLivePreview,
        addons::heading_outline::{HeadingOutlineAddon, current_heading},
        core::interaction::outline::{
            self,
            rail::{JUMP_MARGIN, POPOVER_CLOSE_DELAY_MS, tick_top},
        },
    },
};
use gpui::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, point, px, size};
use std::{rc::Rc, time::Duration};

const RAIL: &str = "md-heading-outline-rail";
const POPOVER: &str = "md-heading-outline-popover";

fn document(sections: usize) -> String {
    (0..sections)
        .map(|i| {
            format!(
                "## Section {i}\n\n{}",
                "A paragraph of body text.\n\n".repeat(6)
            )
        })
        .collect()
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    for _ in 0..3 {
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<EditorView>, &'a mut VisualTestContext) {
    let (view, visual) = setup_with_focus(cx, text, false);
    visual.update(|w, _| w.activate_window());
    visual.simulate_resize(size(px(1000.), px(700.)));
    draw(visual);
    (view, visual)
}

fn addon<R>(
    view: &Entity<EditorView>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&HeadingOutlineAddon, &EditorView) -> R,
) -> R {
    view.read_with(cx, |v, _| {
        read(v.plugin::<HeadingOutlineAddon>().unwrap(), v)
    })
}

fn tick(rail: Bounds<Pixels>, index: usize, count: usize) -> gpui::Point<Pixels> {
    let y = tick_top(index, count, f32::from(rail.size.height));
    point(rail.center().x, rail.top() + px(y))
}

/// Where heading `index` sits below the viewport top.
fn heading_offset(view: &Entity<EditorView>, cx: &mut VisualTestContext, index: usize) -> f32 {
    view.read_with(cx, |v, _| {
        let outline = v
            .plugin::<HeadingOutlineAddon>()
            .and_then(|a| a.outline_of(v))
            .unwrap();
        v.block_top_of(outline.headings[index].from).unwrap() - v.scroll_top()
    })
}

#[gpui::test]
fn the_rail_shows_for_three_headings_in_a_scrolling_live_preview(cx: &mut TestAppContext) {
    let (view, visual) = open(cx, &document(12));
    let rail = visual.debug_bounds(RAIL).expect("a rail for 12 headings");
    let column = view.read_with(visual, |v, _| v.layout().unwrap().blocks[0].bounds.left());
    assert_eq!(rail.size.width, px(14.));
    assert!(
        rail.right() + px(8.) <= column,
        "{rail:?} reads into {column:?}"
    );
    // Centred: (12 - 1) * 19 + 14 = 223px tall in a 700px editor.
    assert_eq!(rail.size.height, px(223.));
    assert!((f32::from(rail.top()) - (700. - 223.) / 2.).abs() <= 1.);
    assert_eq!(visual.debug_bounds(POPOVER), None);

    // Source mode has no rail; Live Preview brings it back.
    view.update(visual, |v, cx| {
        v.dispatch(config_transaction(SetLivePreview(false)), cx)
    });
    draw(visual);
    assert_eq!(visual.debug_bounds(RAIL), None);
    view.update(visual, |v, cx| {
        v.dispatch(config_transaction(SetLivePreview(true)), cx)
    });
    draw(visual);
    assert!(visual.debug_bounds(RAIL).is_some());

    // The preference switches it off and on.
    outline::set_enabled(false);
    view.update(visual, |_, cx| cx.notify());
    draw(visual);
    assert_eq!(visual.debug_bounds(RAIL), None);
    outline::set_enabled(true);
    view.update(visual, |_, cx| cx.notify());
    draw(visual);
    assert!(visual.debug_bounds(RAIL).is_some());
}

#[gpui::test]
fn two_headings_or_a_document_that_fits_have_no_rail(cx: &mut TestAppContext) {
    let long_two = format!("# One\n\n{}# Two\n", "Body.\n\n".repeat(80));
    let (_, visual) = open(cx, &long_two);
    assert_eq!(visual.debug_bounds(RAIL), None);
}

#[gpui::test]
fn a_short_document_with_three_headings_has_no_rail(cx: &mut TestAppContext) {
    let (_, visual) = open(cx, "# One\n\n## Two\n\n### Three\n");
    assert_eq!(visual.debug_bounds(RAIL), None);
}

#[gpui::test]
fn a_tick_scrolls_its_heading_to_the_top_and_becomes_current(cx: &mut TestAppContext) {
    let (view, visual) = open(cx, &document(12));
    view.update(visual, |v, cx| v.set_selection(Selection::cursor(3), cx));
    assert_eq!(view.read_with(visual, |v, _| current_heading(v)), Some(0));
    let rail = visual.debug_bounds(RAIL).unwrap();
    visual.simulate_click(tick(rail, 6, 12), Modifiers::none());
    draw(visual);
    let below_top = heading_offset(&view, visual, 6);
    assert!(
        (below_top - JUMP_MARGIN).abs() <= 1.,
        "heading 6 sits {below_top}px below the top"
    );
    view.read_with(visual, |v, _| {
        assert_eq!(current_heading(v), Some(6));
        // The jump scrolls only: the caret stays where it was.
        assert_eq!(v.state().selection, Selection::cursor(3));
    });
    let focused = visual
        .update(|window, cx| gpui::Focusable::focus_handle(view.read(cx), cx).is_focused(window));
    assert!(focused, "a jump gives the editor focus back");
    assert_eq!(visual.debug_bounds(POPOVER), None);

    // Scrolling back up makes the first heading current again.
    view.update(visual, |v, cx| v.set_scroll_top(0., cx));
    draw(visual);
    assert_eq!(view.read_with(visual, |v, _| current_heading(v)), Some(0));
}

#[gpui::test]
fn hovering_opens_the_list_which_closes_140ms_after_the_pointer_leaves(cx: &mut TestAppContext) {
    let (view, visual) = open(cx, &document(12));
    let rail = visual.debug_bounds(RAIL).unwrap();
    visual.simulate_mouse_move(tick(rail, 4, 12), None, Modifiers::none());
    draw(visual);
    let popover = visual.debug_bounds(POPOVER).expect("hover opens the list");
    assert_eq!(addon(&view, visual, |a, _| a.previewed()), Some(4));
    // Beside the rail, centred against the editor, clamp(196, 22vw, 248).
    assert_eq!(popover.left(), rail.left() + px(22.));
    assert_eq!(popover.size.width, px(220.));
    assert!((f32::from(popover.center().y) - 350.).abs() <= 1.);
    // Each heading's row; the previewed one follows the pointer.
    assert!(visual.debug_bounds("md-heading-outline-item:4").is_some());
    visual.simulate_mouse_move(tick(rail, 5, 12), None, Modifiers::none());
    draw(visual);
    assert_eq!(addon(&view, visual, |a, _| a.previewed()), Some(5));

    // Leaving the rail for the text: still open within the grace…
    visual.simulate_mouse_move(point(px(600.), px(40.)), None, Modifiers::none());
    draw(visual);
    assert!(visual.debug_bounds(POPOVER).is_some());
    visual
        .executor()
        .advance_clock(Duration::from_millis(POPOVER_CLOSE_DELAY_MS + 10));
    draw(visual);
    assert_eq!(visual.debug_bounds(POPOVER), None);

    // …and moving from the rail into the list keeps it open.
    visual.simulate_mouse_move(tick(rail, 2, 12), None, Modifiers::none());
    draw(visual);
    let popover = visual.debug_bounds(POPOVER).unwrap();
    visual.simulate_mouse_move(popover.center(), None, Modifiers::none());
    draw(visual);
    visual.executor().advance_clock(Duration::from_millis(400));
    draw(visual);
    assert!(visual.debug_bounds(POPOVER).is_some());

    // Choosing an item jumps there and closes the list.
    let item = visual.debug_bounds("md-heading-outline-item:3").unwrap();
    visual.simulate_click(item.center(), Modifiers::none());
    draw(visual);
    assert!((heading_offset(&view, visual, 3) - JUMP_MARGIN).abs() <= 1.);
    assert_eq!(addon(&view, visual, |a, _| a.previewed()), None);
    assert_eq!(visual.debug_bounds(POPOVER), None);
}

#[gpui::test]
fn the_focused_rail_moves_between_headings_with_the_keyboard(cx: &mut TestAppContext) {
    let (view, visual) = open(cx, &document(12));
    view.update(visual, |v, cx| v.set_scroll_top(0., cx));
    draw(visual);
    let focus = addon(&view, visual, |a, _| a.rail_focus()).expect("the rail's tab stop");
    visual.update(|window, cx| window.focus(&focus, cx));
    draw(visual);
    // Focus opens the list on the current heading.
    assert_eq!(
        addon(&view, visual, |a, _| (a.cursor(), a.previewed())),
        (Some(0), Some(0))
    );
    assert!(visual.debug_bounds(POPOVER).is_some());
    for (keys, expected) in [
        ("down down", 2),
        ("right", 3),
        ("up", 2),
        ("left", 1),
        ("end", 11),
        ("down", 11),
        ("home", 0),
        ("up", 0),
    ] {
        visual.simulate_keystrokes(keys);
        draw(visual);
        assert_eq!(
            addon(&view, visual, |a, _| a.cursor()),
            Some(expected),
            "{keys}"
        );
        assert_eq!(
            addon(&view, visual, |a, _| a.previewed()),
            Some(expected),
            "{keys}"
        );
    }
    // Escape closes the list and keeps the rail focused.
    visual.simulate_keystrokes("escape");
    draw(visual);
    assert_eq!(visual.debug_bounds(POPOVER), None);
    assert!(visual.update(|window, _| focus.is_focused(window)));
    // The editor kept its text: no key reached it.
    assert_eq!(
        view.read_with(visual, |v, _| v.text().to_owned()),
        document(12)
    );

    visual.simulate_keystrokes("down down down enter");
    draw(visual);
    assert!((heading_offset(&view, visual, 3) - JUMP_MARGIN).abs() <= 1.);
    let editor_focused = visual
        .update(|window, cx| gpui::Focusable::focus_handle(view.read(cx), cx).is_focused(window));
    assert!(editor_focused);
    assert_eq!(addon(&view, visual, |a, _| a.cursor()), None);
}

#[gpui::test]
fn the_outline_is_read_once_per_revision(cx: &mut TestAppContext) {
    let (view, visual) = open(cx, &document(4));
    let first = addon(&view, visual, |a, v| a.outline_of(v)).unwrap();
    view.update(visual, |v, cx| v.set_scroll_top(300., cx));
    draw(visual);
    let again = addon(&view, visual, |a, v| a.outline_of(v)).unwrap();
    assert!(Rc::ptr_eq(&first, &again), "scrolling reuses the outline");
    assert_eq!(
        first
            .headings
            .iter()
            .map(|h| h.title.as_str())
            .collect::<Vec<_>>(),
        ["Section 0", "Section 1", "Section 2", "Section 3"]
    );
    // An edit reads the new revision's headings.
    view.update(visual, |v, cx| {
        v.set_selection(Selection::cursor(0), cx);
        v.replace_text(&format!("# *Intro*\n\n{}", document(4)), cx);
    });
    draw(visual);
    let edited = addon(&view, visual, |a, v| a.outline_of(v)).unwrap();
    assert!(!Rc::ptr_eq(&first, &edited));
    assert_eq!(edited.headings.len(), 5);
    assert_eq!(
        (edited.headings[0].level, edited.headings[0].title.as_str()),
        (1, "Intro")
    );
}
