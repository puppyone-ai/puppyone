//! Table cell keys (`tableCellEditor.ts`, the shortcut reference's
//! `markdownTable` group) through the editor's real key bindings.
use super::setup;
use crate::file_bench::engines::{text::selection::Selection, view::EditorView};
use gpui::{Entity, TestAppContext, VisualTestContext};

const TABLE: &str = "| a | b |\n| --- | --- |\n| c | d |\n\nafter";

fn caret(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |v, _| v.state().selection.head)
}

fn at<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    offset: usize,
) -> (Entity<EditorView>, &'a mut VisualTestContext) {
    let (view, cx) = setup(cx, text);
    view.update(cx, |v, cx| v.set_selection(Selection::cursor(offset), cx));
    cx.run_until_parked();
    (view, cx)
}

fn pos(cell: &str) -> usize {
    TABLE.find(cell).unwrap() + cell.len()
}

#[gpui::test]
fn tab_and_shift_tab_move_between_cells(cx: &mut TestAppContext) {
    let (view, cx) = at(cx, TABLE, pos("a"));
    for expected in ["b", "c", "d"] {
        cx.simulate_keystrokes("tab");
        assert_eq!(caret(&view, cx), pos(expected), "{expected}");
    }
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(caret(&view, cx), pos("c"));
    view.read_with(cx, |v, _| {
        assert_eq!(v.text(), TABLE, "moving edits nothing")
    });
    // Shift-Tab before the first cell leaves the table.
    let (view, cx) = at(cx, &format!("intro\n\n{TABLE}"), 9);
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(caret(&view, cx), 6);
}

#[gpui::test]
fn tab_past_the_last_cell_adds_a_row(cx: &mut TestAppContext) {
    let (view, cx) = at(cx, TABLE, pos("d"));
    cx.simulate_keystrokes("tab");
    view.read_with(cx, |v, _| {
        // The structural rewrite pads the columns.
        assert_eq!(
            v.text(),
            "| a   | b   |\n| --- | --- |\n| c   | d   |\n|     |     |\n\nafter"
        );
        // The new row's first cell.
        let head = v.state().selection.head;
        assert_eq!(v.state().doc.line_index(head), 3);
        assert!(v.text()[..head].ends_with("\n| "), "{head}");
    });
    cx.simulate_keystrokes("secondary-z");
    view.read_with(cx, |v, _| assert_eq!(v.text(), TABLE));
}

#[gpui::test]
fn enter_moves_down_and_leaves_from_the_last_row(cx: &mut TestAppContext) {
    let (view, cx) = at(cx, TABLE, pos("b"));
    cx.simulate_keystrokes("enter");
    assert_eq!(caret(&view, cx), pos("d"));
    cx.simulate_keystrokes("enter");
    assert_eq!(caret(&view, cx), TABLE.find("\n\nafter").unwrap() + 1);
    view.read_with(cx, |v, _| assert_eq!(v.text(), TABLE));
}

#[gpui::test]
fn mod_enter_inserts_a_row_and_escape_leaves(cx: &mut TestAppContext) {
    let (view, cx) = at(cx, TABLE, pos("a"));
    cx.simulate_keystrokes("secondary-enter");
    view.read_with(cx, |v, _| {
        assert_eq!(
            v.text(),
            "| a   | b   |\n| --- | --- |\n|     |     |\n| c   | d   |\n\nafter"
        );
        let head = v.state().selection.head;
        assert_eq!(v.state().doc.line_index(head), 2);
    });
    let (view, cx) = at(cx, TABLE, pos("c"));
    cx.simulate_keystrokes("escape");
    assert_eq!(caret(&view, cx), TABLE.find("\n\nafter").unwrap() + 1);
    // Outside a table Mod-Enter changes nothing.
    let (view, cx) = at(cx, "plain", 5);
    cx.simulate_keystrokes("secondary-enter");
    view.read_with(cx, |v, _| assert_eq!(v.text(), "plain"));
}
