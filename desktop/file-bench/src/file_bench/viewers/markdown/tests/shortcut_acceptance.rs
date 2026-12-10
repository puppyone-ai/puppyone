//! `markdownEditingKeymap.test.ts` and `markdownShortcutRouting.*.test.ts`:
//! the shortcut table binds every key on this platform, insertion shortcuts
//! write one undoable transaction, and the Markdown editor's keys win over
//! window-wide ones while it has focus.
use super::{MarkdownExtension, setup};
use crate::{
    file_bench::{engines::text::selection::Selection, viewers::markdown::MARKDOWN_SHORTCUTS},
    platform::conventions::Conventions,
};
use gpui::{KeyBinding, TestAppContext, actions};
use std::{cell::Cell, rc::Rc};

actions!(markdown_shortcut_tests, [WindowWide]);

/// The key of `id` on this platform (its primary binding).
fn key(id: &str) -> &'static str {
    MARKDOWN_SHORTCUTS
        .iter()
        .find(|s| s.id == id)
        .and_then(|s| s.keys().first().copied())
        .unwrap_or_else(|| panic!("no shortcut {id}"))
}

fn after(cx: &mut TestAppContext, text: &str, selection: Selection, chord: &str) -> String {
    let (view, cx) = setup(cx, text);
    view.update(cx, |v, cx| v.set_selection(selection, cx));
    cx.simulate_keystrokes(chord);
    view.read_with(cx, |v, _| v.text().to_owned())
}

#[gpui::test]
fn every_shortcut_has_keys_and_a_label(_cx: &mut TestAppContext) {
    let mut seen = std::collections::HashSet::new();
    for shortcut in MARKDOWN_SHORTCUTS {
        assert!(!shortcut.keys().is_empty(), "{}", shortcut.id);
        assert!(
            shortcut.label.starts_with("editor.shortcuts."),
            "{}",
            shortcut.id
        );
        assert_ne!(
            crate::localization::t(shortcut.label),
            shortcut.label,
            "{} has no copy",
            shortcut.id
        );
        for key in shortcut.keys() {
            assert!(seen.insert(*key), "{key} is bound twice");
        }
    }
}

#[gpui::test]
fn insertion_shortcuts_write_the_product_markup(cx: &mut TestAppContext) {
    let all = Selection::range(0, 5);
    for (id, expected) in [
        ("codeBlock", "```\nhello\n```"),
        ("mathBlock", "$$\nhello\n$$"),
        ("horizontalRule", "---"),
        ("table", "| hello |  |\n| --- | --- |\n|  |  |\n|  |  |"),
        ("footnote", "[^1]\n\n[^1]: hello"),
        ("referenceLink", "[hello][link-1]\n\n[link-1]: "),
        ("orderedList", "1. hello"),
        ("bulletList", "- hello"),
        ("taskList", "- [ ] hello"),
        ("quote", "> hello"),
    ] {
        assert_eq!(after(cx, "hello", all, key(id)), expected, "{id}");
    }
    if Conventions::current().markdown_option_shortcuts {
        for (chord, expected) in [
            ("secondary-alt-o", "1. hello"),
            ("secondary-alt-u", "- hello"),
            ("secondary-alt-x", "- [ ] hello"),
            ("secondary-alt-q", "> hello"),
            ("secondary-alt-c", "```\nhello\n```"),
            ("secondary-alt-b", "$$\nhello\n$$"),
            ("secondary-alt--", "---"),
        ] {
            assert_eq!(after(cx, "hello", all, chord), expected, "{chord}");
        }
    } else {
        assert_eq!(after(cx, "hello", all, "ctrl-shift-c"), "```\nhello\n```");
    }
}

#[gpui::test]
fn headings_follow_the_number_keys_and_keep_their_aliases(cx: &mut TestAppContext) {
    let caret = Selection::cursor(5);
    for (chord, expected) in [
        ("secondary-1", "# hello"),
        ("secondary-2", "## hello"),
        ("secondary-6", "###### hello"),
        ("secondary-alt-3", "### hello"),
    ] {
        assert_eq!(after(cx, "hello", caret, chord), expected, "{chord}");
    }
    let caret = Selection::cursor(7);
    assert_eq!(after(cx, "## hello", caret, "secondary-0"), "hello");
    assert_eq!(after(cx, "## hello", caret, "secondary-alt-0"), "hello");
}

#[gpui::test]
fn an_insertion_is_one_undo_step(cx: &mut TestAppContext) {
    let (view, cx) = setup(cx, "intro\n\nhello");
    view.update(cx, |v, cx| v.set_selection(Selection::range(7, 12), cx));
    cx.simulate_keystrokes(key("codeBlock"));
    view.read_with(cx, |v, _| {
        assert_eq!(v.text(), "intro\n\n```\nhello\n```");
        assert_eq!(v.state().selection, Selection::cursor(11));
    });
    cx.simulate_keystrokes("secondary-z");
    view.read_with(cx, |v, _| assert_eq!(v.text(), "intro\n\nhello"));
}

/// ⌘\ toggles the Explorer and ⌘0 may reset the zoom window-wide; inside a
/// focused Markdown editor its own bindings win. GPUI ranks a binding
/// without a context as deep as the focused one, so the tie goes to the
/// later registration: the editor's keymap registers with its first editor,
/// after the window's keymap.
#[gpui::test]
fn editor_keys_win_over_window_wide_bindings(cx: &mut TestAppContext) {
    let fired = Rc::new(Cell::new(0));
    cx.update(|cx| {
        cx.bind_keys([
            KeyBinding::new("secondary-\\", WindowWide, None),
            KeyBinding::new("secondary-0", WindowWide, None),
        ]);
        let fired = fired.clone();
        cx.on_action(move |_: &WindowWide, _| fired.set(fired.get() + 1));
    });
    let (view, cx) = setup(cx, "x **bold** y");
    view.update(cx, |v, cx| v.set_selection(Selection::range(0, 12), cx));
    cx.simulate_keystrokes("secondary-\\");
    view.read_with(cx, |v, _| assert_eq!(v.text(), "x bold y"));
    cx.simulate_keystrokes("secondary-z");
    view.update(cx, |v, cx| v.set_selection(Selection::cursor(1), cx));
    cx.simulate_keystrokes("secondary-1");
    view.read_with(cx, |v, _| assert_eq!(v.text(), "# x **bold** y"));
    cx.simulate_keystrokes("secondary-0");
    view.read_with(cx, |v, _| assert_eq!(v.text(), "x **bold** y"));
    assert_eq!(fired.get(), 0, "a window-wide binding ran");
}

#[gpui::test]
fn insertion_shortcuts_leave_code_and_read_only_documents_alone(cx: &mut TestAppContext) {
    let fence = "```\nconst a = 1;\n```";
    for id in [
        "codeBlock",
        "mathBlock",
        "horizontalRule",
        "table",
        "footnote",
    ] {
        assert_eq!(
            after(cx, fence, Selection::cursor(8), key(id)),
            fence,
            "{id}"
        );
    }
    let (view, cx) = setup(cx, "hello");
    view.update(cx, |v, cx| {
        v.set_read_only(true, cx);
        v.set_selection(Selection::range(0, 5), cx);
    });
    for id in ["codeBlock", "table", "clearFormat", "heading1"] {
        cx.simulate_keystrokes(key(id));
        view.read_with(cx, |v, _| assert_eq!(v.text(), "hello", "{id}"));
    }
}

/// `revealSource`: Enter on a selected image or formula shows its source
/// instead of replacing it with a line break.
#[gpui::test]
fn enter_on_a_selected_widget_reveals_its_source(cx: &mut TestAppContext) {
    for (text, selection, caret, revealed) in [
        ("![alt](a.png)", Selection::range(0, 13), 2, Some(0..13)),
        (
            "intro\n\n![alt](a.png)\n",
            Selection::range(7, 21),
            9,
            Some(7..20),
        ),
        ("$$\nx^2\n$$", Selection::range(0, 9), 3, None),
        ("a $x$ b", Selection::range(2, 5), 3, None),
    ] {
        let (view, cx) = setup(cx, text);
        view.update(cx, |v, cx| v.set_selection(selection, cx));
        cx.simulate_keystrokes("enter");
        view.update(cx, |v, _| {
            assert_eq!(v.text(), text);
            assert_eq!(v.state().selection, Selection::cursor(caret), "{text:?}");
            let preview = &v.extension_mut::<MarkdownExtension>().unwrap().preview;
            assert_eq!(preview.revealed_source, revealed, "{text:?}");
        });
    }
    // Any other selection is still replaced by the line break.
    assert_eq!(
        after(cx, "one two", Selection::range(3, 4), "enter"),
        "one\ntwo"
    );
}
