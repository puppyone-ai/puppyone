use super::*;

#[path = "insert_tests.rs"]
mod insert_commands;
#[path = "selection_tests.rs"]
mod selection_commands;
use crate::file_bench::{
    viewers::markdown::core::{plans, state::PreviewState, syntax::Syntax},
    engines::text::state::EditorState,
    engines::view::extension::EditIntent,
};

fn run_with(text: &str, f: impl FnOnce(&Cx) -> Option<Transaction>) -> String {
    let marks: Vec<usize> = text.match_indices('|').map(|(i, _)| i).collect();
    let clean = text.replace('|', "");
    let (anchor, head) = match marks.as_slice() {
        [a] => (*a, *a),
        [a, b] => (*a, *b - 1),
        _ => panic!("mark the caret with |"),
    };
    let mut state = EditorState::new(&clean);
    state.selection = Selection::range(anchor, head);
    let syntax = Syntax::parse(&state.doc);
    let plans = plans::compile(
        &state.doc,
        &syntax,
        &Default::default(),
        crate::file_bench::viewers::markdown::composition::FEATURES,
    );
    let preview = PreviewState::default();
    let Some(tr) = f(&Cx {
        state: &state,
        syntax: &syntax,
        plans: &plans,
        preview: &preview,
        read_only: false,
    }) else {
        return "<default>".into();
    };
    state.apply(tr);
    let mut out = state.doc.as_str().to_owned();
    let s = state.selection;
    if s.is_empty() {
        out.insert(s.head, '|');
    } else {
        out.insert(s.to(), '|');
        out.insert(s.from(), '|');
    }
    out
}

fn run(text: &str, intent: EditIntent) -> String {
    run_with(text, |cx| intercept(intent, cx))
}

fn run_fmt(text: &str, cmd: FormatCommand) -> String {
    run_with(text, |cx| run_format(cmd, cx))
}

#[test]
fn enter_continues_and_ends_lists() {
    assert_eq!(run("- one|", EditIntent::Enter), "- one\n- |");
    assert_eq!(run("- [x] done|", EditIntent::Enter), "- [x] done\n- [ ] |");
    assert_eq!(
        run("1. a|\n2. b\n3. c", EditIntent::Enter),
        "1. a\n2. |\n3. b\n4. c"
    );
    assert_eq!(run("- one\n- |", EditIntent::Enter), "- one\n|");
    assert_eq!(
        run("- a\n  - b\n  - |", EditIntent::Enter),
        "- a\n  - b\n- |"
    );
    assert_eq!(run("> quote|", EditIntent::Enter), "> quote\n> |");
    assert_eq!(run("> |", EditIntent::Enter), "|");
    assert_eq!(run("plain|", EditIntent::Enter), "<default>");
}

#[test]
fn tab_moves_whole_items() {
    assert_eq!(run("- a\n- b|", EditIntent::Tab), "- a\n  - b|");
    assert_eq!(run("- a\n  - b|", EditIntent::BackTab), "- a\n- b|");
    // A first item has no previous sibling: Tab is still owned.
    assert_eq!(run("- a|", EditIntent::Tab), "- a|");
    assert_eq!(run("text|", EditIntent::Tab), "<default>");
}

/// `markdownListEditing.test.ts`: `indents below a two-digit parent using
/// its content column and restores with Shift-Tab`.
#[test]
fn tab_indents_under_a_two_digit_parent_and_back_tab_restores() {
    let flat = "9. nine\n10. ten\n- child\n  co|ntinued\n  - grandchild";
    let nested = run(flat, EditIntent::Tab);
    assert_eq!(
        nested,
        "9. nine\n10. ten\n    - child\n      co|ntinued\n      - grandchild"
    );
    assert_eq!(run(&nested, EditIntent::BackTab), flat);
}

/// `does not turn a first nested child into a continuation on Tab`.
#[test]
fn tab_keeps_a_first_nested_child_in_place() {
    let doc = "- parent\n    - [ ] child|";
    assert_eq!(run(doc, EditIntent::Tab), doc);
}

/// `moves a selected sibling group and its children once`.
#[test]
fn tab_moves_a_selected_sibling_group_with_its_children_once() {
    assert_eq!(
        run("- parent\n|- one\n  - nested\n- two|", EditIntent::Tab).replace('|', ""),
        "- parent\n  - one\n    - nested\n  - two"
    );
}

/// `continues ordered tasks locally in one undo transaction`;
/// `continues a source continuation without inventing another list item`.
#[test]
fn enter_continues_ordered_tasks_and_source_continuations_locally() {
    assert_eq!(
        run(
            "9. [x] first|\n10. [ ] second\n\n100. unrelated",
            EditIntent::Enter
        ),
        "9. [x] first\n10. [ ] |\n11. [ ] second\n\n100. unrelated"
    );
    assert_eq!(
        run("- item\n  continued|", EditIntent::Enter),
        "- item\n  continued\n  |"
    );
}

#[test]
fn block_toggles_follow_the_product() {
    assert_eq!(run_fmt("## Title|", FormatCommand::Heading(1)), "# Title|");
    assert_eq!(run_fmt("Title|", FormatCommand::Heading(3)), "### Title|");
    assert_eq!(run_fmt("# Title|", FormatCommand::Heading(0)), "Title|");
    assert_eq!(
        run_fmt("|a\nb|", FormatCommand::OrderedList),
        "|1. a\n2. b|"
    );
    assert_eq!(run_fmt("- a|", FormatCommand::BulletList), "a|");
    assert_eq!(run_fmt("a|", FormatCommand::TaskList), "- [ ] a|");
    assert_eq!(run_fmt("a|", FormatCommand::Quote), "> a|");
    assert_eq!(run_fmt("> a|", FormatCommand::Quote), "a|");
}

#[test]
fn inline_formats_wrap_and_unwrap() {
    assert_eq!(
        run_fmt("say he|llo now", FormatCommand::Bold),
        "say **|hello|** now"
    );
    assert_eq!(
        run_fmt("say **he|llo** now", FormatCommand::Bold),
        "say he|llo now"
    );
    assert_eq!(run_fmt("|a b|", FormatCommand::Italic), "*|a b|*");
    assert_eq!(run_fmt("x |", FormatCommand::Code), "x `|`");
    assert_eq!(
        run_fmt("go |here| x", FormatCommand::Link),
        "go [here](|) x"
    );
    assert_eq!(run_fmt("|", FormatCommand::Underline), "<u>|</u>");
}

#[test]
fn markers_delete_as_units() {
    // Backspace at a heading's visible start removes the whole marker.
    assert_eq!(run("## |Title", EditIntent::Backspace), "|Title");
    assert_eq!(run("- |item", EditIntent::Backspace), "|item");
    // A collapsed closing delimiter goes as one unit.
    assert_eq!(run("**bold**|", EditIntent::Backspace), "**bold|");
    assert_eq!(run("|**bold**", EditIntent::Delete), "|bold**");
}

/// `treats an inner selection of formatted text as the wrapping format`;
/// `covers a format when the selection is inside the token, not only on its
/// markers`: Bold over the inner text, the whole token or part of its text
/// removes the wrapping markers; a selection reaching past it does not.
#[test]
fn a_selection_inside_formatted_text_is_that_format() {
    for selected in ["A **|bold|** word", "A |**bold**| word"] {
        assert_eq!(run_fmt(selected, FormatCommand::Bold), "A |bold| word");
    }
    assert_eq!(
        run_fmt("A **|bol|d** word", FormatCommand::Bold),
        "A |bol|d word"
    );
    assert_ne!(
        run_fmt("|A **bold** word|", FormatCommand::Bold),
        "|A bold word|"
    );
}

/// `keeps a visible-content selection on the inner text rather than the
/// wrapping markers`; `normalizes hidden block marker cursor positions to the
/// visible start`; `uses the full nested blockquote prefix for visible start
/// while deleting one level`.
#[test]
fn a_caret_stays_off_hidden_block_markers() {
    let normalized = |text: &str, from: usize, to: usize| {
        let doc = crate::file_bench::engines::text::buffer::Buffer::new(text);
        let syntax = Syntax::parse(&doc);
        PreviewState::default()
            .normalize(&doc, &syntax, Selection::range(from, to))
            .map(|s| s.head)
    };
    assert_eq!(normalized("A **bold** word", 4, 8), None);
    assert_eq!(
        [0, 1, 2].map(|caret| normalized("# Heading", caret, caret)),
        [Some(2), Some(2), None]
    );
    assert_eq!(run("# |Heading", EditIntent::Backspace), "|Heading");
    assert_eq!(
        [0, 2].map(|caret| normalized(">> quote", caret, caret)),
        [Some(3), Some(3)]
    );
    assert_eq!(run(">> |quote", EditIntent::Backspace), "|> quote");
}
