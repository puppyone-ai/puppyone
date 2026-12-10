//! Link completion in a live editor: typing `[[` opens the suggestion list
//! under the caret, typing filters it, the keys move in it, accept and
//! close it, and it stays out of code and IME compositions.
use super::setup;
use crate::file_bench::{
    engines::{
        text::selection::Selection,
        view::{EditorView, extension::config_transaction},
    },
    navigation::{
        BacklinkIndex, CompletionContext, Document, ReferenceContext, ReferenceIndex, backlinks,
    },
    viewers::markdown::{
        SetCompletion, SetReferences, addons::link_completion::LinkCompletionAddon,
    },
};
use gpui::{Entity, EntityInputHandler, Modifiers, TestAppContext, VisualTestContext};
use std::sync::Arc;

const LIST: &str = "md-link-completion";

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    for _ in 0..2 {
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
    }
}

/// An editor on `notes/today.md` holding `text`, the caret at its end, in
/// a workspace of `paths`.
fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    paths: &[&str],
) -> (Entity<EditorView>, &'a mut VisualTestContext) {
    let (view, cx) = setup(cx, text);
    let documents = paths
        .iter()
        .map(|p| Document {
            path: (*p).into(),
            name: p.rsplit('/').next().unwrap().into(),
        })
        .collect();
    let references = ReferenceContext {
        source: "notes/today.md".into(),
        index: Arc::new(ReferenceIndex::complete(documents)),
    };
    let end = text.len();
    view.update(cx, |v, cx| {
        v.dispatch(config_transaction(SetReferences(Some(references))), cx);
        v.set_selection(Selection::cursor(end), cx);
    });
    draw(cx);
    (view, cx)
}

const WORKSPACE: &[&str] = &[
    "notes/today.md",
    "notes/Roadmap.md",
    "Retro.md",
    "data/results.csv",
    "img/rocket.png",
];

fn shown(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(LIST).is_some()
}

/// The rows the list shows (these tests show at most eight).
fn rows(cx: &mut VisualTestContext) -> usize {
    const ITEMS: [&str; 8] = [
        "md-link-completion-item:0",
        "md-link-completion-item:1",
        "md-link-completion-item:2",
        "md-link-completion-item:3",
        "md-link-completion-item:4",
        "md-link-completion-item:5",
        "md-link-completion-item:6",
        "md-link-completion-item:7",
    ];
    ITEMS
        .iter()
        .take_while(|item| cx.debug_bounds(item).is_some())
        .count()
}

fn text(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |v, _| v.text().to_owned())
}

fn caret(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |v, _| v.state().selection.head)
}

fn highlighted(view: &Entity<EditorView>, cx: &mut VisualTestContext) -> Option<usize> {
    view.read_with(cx, |v, _| {
        v.plugin::<LinkCompletionAddon>()
            .and_then(LinkCompletionAddon::highlighted)
    })
}

fn input(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    draw(cx);
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    draw(cx);
}

#[gpui::test]
fn typing_double_brackets_lists_files_and_typing_filters_them(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "See ", WORKSPACE);
    assert!(!shown(cx));
    input(cx, "[");
    assert!(!shown(cx), "one bracket is not a link");
    input(cx, "[");
    assert!(shown(cx));
    // Every file but this one: Markdown, the table, the image.
    assert_eq!(rows(cx), 4);
    // The list hangs under the caret's row.
    let list = cx.debug_bounds(LIST).unwrap();
    let row = view.read_with(cx, |v, _| v.layout().unwrap().range_boxes(0..3)[0]);
    assert!(list.top() >= row.bottom(), "{list:?} {row:?}");
    input(cx, "r");
    assert_eq!(rows(cx), 4, "r starts every name");
    input(cx, "oa");
    assert_eq!(rows(cx), 1);
    keys(cx, "enter");
    assert_eq!(text(&view, cx), "See [[Roadmap]]");
    assert_eq!(caret(&view, cx), "See [[Roadmap]]".len());
    assert!(!shown(cx));
    // One undo step takes the suggestion back.
    keys(cx, "secondary-z");
    assert_eq!(text(&view, cx), "See [[roa");
}

#[gpui::test]
fn arrows_move_the_highlight_and_tab_accepts_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "", WORKSPACE);
    input(cx, "[[r");
    assert_eq!(highlighted(&view, cx), Some(0));
    keys(cx, "down");
    assert_eq!(highlighted(&view, cx), Some(1));
    keys(cx, "down down down");
    assert_eq!(highlighted(&view, cx), Some(0), "it wraps");
    keys(cx, "up");
    assert_eq!(highlighted(&view, cx), Some(3));
    // The caret stayed in the target the whole time.
    assert_eq!(caret(&view, cx), 3);
    // Typing filters from the top again.
    input(cx, "e");
    assert_eq!(highlighted(&view, cx), Some(0));
    keys(cx, "down tab");
    assert_eq!(text(&view, cx), "[[results.csv]]");
}

#[gpui::test]
fn escape_leaving_the_target_or_closing_it_closes_the_list(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "", WORKSPACE);
    input(cx, "[[ro");
    assert!(shown(cx));
    keys(cx, "escape");
    assert!(!shown(cx));
    assert_eq!(text(&view, cx), "[[ro");
    // With the list closed the keys are the editor's again.
    keys(cx, "enter");
    assert_eq!(text(&view, cx), "[[ro\n");
    keys(cx, "backspace");
    // Typing in the target opens it again.
    input(cx, "a");
    assert!(shown(cx));
    // The caret leaves the target.
    keys(cx, "left left left left");
    assert!(!shown(cx));
    keys(cx, "right right right right");
    assert!(!shown(cx), "moving back in does not open it");
    // Closing the link closes it.
    input(cx, "d");
    assert!(shown(cx));
    input(cx, "]]");
    assert!(!shown(cx));
    assert_eq!(text(&view, cx), "[[road]]");
}

#[gpui::test]
fn no_list_inside_code(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, "```\n", WORKSPACE);
    input(cx, "[[r");
    assert!(!shown(cx));
    let (_, cx) = open(cx, "a `", WORKSPACE);
    input(cx, "[[r");
    assert!(shown(cx), "an unclosed backtick is still text");
    let (_, cx) = open(cx, "a `x` and `", WORKSPACE);
    input(cx, "[[r`");
    assert!(!shown(cx), "the closing backtick makes it code");
}

#[gpui::test]
fn heading_suggestions_for_this_document_follow_its_text(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "# Plan\n\n## Risks\n\nSee ", WORKSPACE);
    input(cx, "[[#");
    assert_eq!(rows(cx), 2);
    input(cx, "ri");
    assert_eq!(rows(cx), 1);
    keys(cx, "enter");
    assert_eq!(text(&view, cx), "# Plan\n\n## Risks\n\nSee [[#Risks]]");
}

#[gpui::test]
fn an_ime_composition_neither_opens_nor_breaks_the_list(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "", &["notes/today.md", "笔记/计划.md", "Retro.md"]);
    // Marked text never opens it.
    view.update_in(cx, |v, w, cx| {
        v.replace_and_mark_text_in_range(None, "[[", Some(2..2), w, cx)
    });
    draw(cx);
    assert!(!shown(cx));
    view.update_in(cx, |v, w, cx| v.unmark_text(w, cx));
    draw(cx);
    keys(cx, "backspace backspace");
    assert_eq!(text(&view, cx), "");
    input(cx, "[[");
    assert!(shown(cx));
    // Composing hides it, and its keys go to the input method meanwhile.
    view.update_in(cx, |v, w, cx| {
        v.replace_and_mark_text_in_range(None, "ji", Some(2..2), w, cx)
    });
    draw(cx);
    assert!(!shown(cx));
    // The committed text filters it.
    view.update_in(cx, |v, w, cx| v.replace_text_in_range(None, "计划", w, cx));
    draw(cx);
    assert!(shown(cx));
    assert_eq!(rows(cx), 1);
    keys(cx, "enter");
    assert_eq!(text(&view, cx), "[[计划]]");
}

#[gpui::test]
fn a_read_only_editor_shows_no_list(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "", WORKSPACE);
    input(cx, "[[");
    assert!(shown(cx));
    view.update(cx, |v, cx| v.set_read_only(true, cx));
    draw(cx);
    assert!(!shown(cx));
}

#[gpui::test]
fn a_click_accepts_a_row_and_markdown_links_get_relative_destinations(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "", WORKSPACE);
    input(cx, "[[r");
    let second = cx.debug_bounds("md-link-completion-item:1").unwrap().center();
    cx.simulate_click(second, Modifiers::none());
    draw(cx);
    assert_eq!(text(&view, cx), "[[Retro]]");
    let (view, cx) = open(cx, "", WORKSPACE);
    input(cx, "[results](res");
    assert_eq!(rows(cx), 1);
    keys(cx, "enter");
    assert_eq!(text(&view, cx), "[results](../data/results.csv)");
}

#[gpui::test]
fn headings_of_another_document_come_from_the_completion_context(cx: &mut TestAppContext) {
    let (view, cx) = open(cx, "", WORKSPACE);
    let guide = "# Roadmap\n\n## Next quarter\n\n## Later\n";
    let index = Arc::new(ReferenceIndex::complete(vec![Document {
        path: "notes/Roadmap.md".into(),
        name: "Roadmap.md".into(),
    }]));
    let parsed = backlinks::parse_source("notes/Roadmap.md", guide).unwrap();
    let sources = [(
        "notes/Roadmap.md".to_owned(),
        backlinks::CachedSource {
            stamp: Default::default(),
            hash: 0,
            parsed: Arc::new(parsed),
        },
    )]
    .into_iter()
    .collect();
    let outlines = BacklinkIndex::resolve(Arc::new(sources), &index, false);
    view.update(cx, |v, cx| {
        v.dispatch(
            config_transaction(SetCompletion(Some(CompletionContext {
                outlines: Some(Arc::new(outlines)),
                icon_theme: "default".into(),
            }))),
            cx,
        )
    });
    input(cx, "[[Roadmap#");
    assert_eq!(rows(cx), 3);
    input(cx, "nex");
    keys(cx, "enter");
    assert_eq!(text(&view, cx), "[[Roadmap#Next quarter]]");
}
