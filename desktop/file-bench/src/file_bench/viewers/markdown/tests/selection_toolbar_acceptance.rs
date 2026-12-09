//! `markdownSelectionToolbar.test.ts` / `markdown-selection-toolbar.smoke.mjs`:
//! the floating formatting bar over a selection in Live Preview — when it
//! shows, where, and what its controls, menus and keys do.
use super::{setup, setup_with_focus};
use crate::file_bench::{
    engines::{text::selection::Selection, view::EditorView},
    viewers::markdown::{SetLivePreview, addons::selection_toolbar::SelectionToolbarAddon},
};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    for _ in 0..2 {
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    selection: Selection,
) -> (Entity<EditorView>, &'a mut VisualTestContext) {
    let (view, cx) = setup(cx, text);
    cx.update(|w, _| w.activate_window());
    view.update(cx, |v, cx| v.set_selection(selection, cx));
    draw(cx);
    (view, cx)
}

fn shown(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("md-selection-toolbar").is_some()
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("no {selector}"))
        .center();
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
}

fn text(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |v, _| v.text().to_owned())
}

fn selected(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |v, _| {
        let s = v.state().selection;
        v.text()[s.from()..s.to()].to_owned()
    })
}

#[gpui::test]
fn shows_over_a_prose_selection_only(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "intro line\n\nhello world", Selection::range(12, 17));
    assert!(shown(cx));
    let bar = cx.debug_bounds("md-selection-toolbar").unwrap();
    let word = view.read_with(cx, |v, _| v.layout().unwrap().range_boxes(12..17)[0]);
    assert!(
        bar.bottom() <= word.top(),
        "the bar sits above the selection"
    );
    // A selection on the first line has no room above: the bar goes below.
    view.update(cx, |v, cx| v.set_selection(Selection::range(0, 5), cx));
    draw(cx);
    let bar = cx.debug_bounds("md-selection-toolbar").unwrap();
    let word = view.read_with(cx, |v, _| v.layout().unwrap().range_boxes(0..5)[0]);
    assert!(
        bar.top() >= word.bottom(),
        "the bar sits below a top selection"
    );

    for (doc, selection) in [
        ("hello world", Selection::cursor(3)),
        ("```js\nhello\n```", Selection::range(6, 11)),
        (
            "| a | b |\n| --- | --- |\n| one | two |",
            Selection::range(26, 29),
        ),
    ] {
        let (_, cx) = open(cx, doc, selection);
        assert!(!shown(cx), "{doc:?}");
    }
    let (view, cx) = open(cx, "hello world", Selection::range(0, 5));
    view.update(cx, |v, cx| v.set_read_only(true, cx));
    draw(cx);
    assert!(!shown(cx), "read-only");
    let (view, cx) = open(cx, "hello world", Selection::range(0, 5));
    view.update(cx, |v, cx| {
        v.dispatch(
            crate::file_bench::engines::view::extension::config_transaction(SetLivePreview(false)),
            cx,
        )
    });
    draw(cx);
    assert!(!shown(cx), "source mode");
    let (view, cx) = setup_with_focus(cx, "hello world", false);
    cx.update(|w, _| w.activate_window());
    view.update(cx, |v, cx| v.set_selection(Selection::range(0, 5), cx));
    draw(cx);
    assert!(!shown(cx), "an unfocused editor");
}

#[gpui::test]
fn inline_controls_format_the_retained_selection(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "hello world", Selection::range(0, 4));
    click(cx, "md-selection-toolbar:strong");
    assert_eq!(text(&view, cx), "**hell**o world");
    assert_eq!(selected(&view, cx), "hell");
    // The pressed control toggles the format back off.
    click(cx, "md-selection-toolbar:strong");
    assert_eq!(text(&view, cx), "hello world");
    click(cx, "md-selection-toolbar:emphasis");
    assert_eq!(text(&view, cx), "*hell*o world");
    cx.simulate_keystrokes("secondary-z");
    assert_eq!(text(&view, cx), "hello world");
}

#[gpui::test]
fn menus_choose_block_types_and_highlight_colours(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "hello world", Selection::range(0, 4));
    click(cx, "md-selection-toolbar-block");
    assert!(cx.debug_bounds("md-selection-toolbar-menu").is_some());
    // Paragraph, H1, H2, …
    click(cx, "md-selection-toolbar-choice:2");
    assert_eq!(text(&view, cx), "## hello world");
    assert_eq!(selected(&view, cx), "hell");
    assert!(cx.debug_bounds("md-selection-toolbar-menu").is_none());

    click(cx, "md-selection-toolbar:highlight");
    click(cx, "md-selection-toolbar-choice:0");
    assert_eq!(
        text(&view, cx),
        "## <mark style=\"background-color: #fff2a8; color: #202124\">hell</mark>o world"
    );
    click(cx, "md-selection-toolbar:highlight");
    // The colours, then "Remove highlight".
    click(cx, "md-selection-toolbar-choice:5");
    assert_eq!(text(&view, cx), "## hello world");
}

#[gpui::test]
fn escape_dismisses_until_the_selection_changes(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "hello world", Selection::range(0, 4));
    click(cx, "md-selection-toolbar-block");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(shown(cx), "the first Escape closes the menu");
    assert!(cx.debug_bounds("md-selection-toolbar-menu").is_none());
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!shown(cx));
    assert_eq!(selected(&view, cx), "hell", "the selection stays");
    view.update(cx, |v, cx| v.set_selection(Selection::range(0, 5), cx));
    draw(cx);
    assert!(shown(cx));
}

#[gpui::test]
fn alt_f10_moves_focus_to_the_bar_and_keys_run_its_controls(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "hello world", Selection::range(0, 5));
    cx.simulate_keystrokes("alt-f10");
    draw(cx);
    let focus = view.read_with(cx, |v, _| {
        v.plugin::<SelectionToolbarAddon>()
            .unwrap()
            .toolbar_focus()
            .unwrap()
    });
    assert!(cx.update(|w, _| focus.is_focused(w)));
    // Block control → bold, then run it.
    cx.simulate_keystrokes("right enter");
    draw(cx);
    assert_eq!(text(&view, cx), "**hello** world");
    assert!(
        !cx.update(|w, _| focus.is_focused(w)),
        "the text has focus again"
    );

    // The block menu from the keyboard: Enter opens it on the checked
    // choice (paragraph), Down, Enter chooses Heading 1.
    cx.simulate_keystrokes("alt-f10");
    draw(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    let menu = view.read_with(cx, |v, _| {
        v.plugin::<SelectionToolbarAddon>().unwrap().open_menu()
    });
    assert!(menu.is_some());
    cx.simulate_keystrokes("down enter");
    draw(cx);
    assert_eq!(text(&view, cx), "# **hello** world");

    // Escape from the focused bar closes it and returns to the text.
    cx.simulate_keystrokes("alt-f10");
    draw(cx);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!shown(cx));
    assert!(!cx.update(|w, _| focus.is_focused(w)));
}
