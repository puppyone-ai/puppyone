//! `markdownInsertCommands.test.ts`: source-safe insertion and clearing.
use super::super::{Cx, insert};
use crate::file_bench::{
    engines::text::{selection::Selection, state::EditorState, state::Transaction},
    viewers::markdown::{
        composition::FEATURES,
        core::{plans, state::PreviewState, syntax::Syntax},
    },
};

/// The text and selection after `command` runs on `text` with `from..to`
/// selected, or `None` when the command refuses.
fn run(
    text: &str,
    from: usize,
    to: usize,
    command: impl FnOnce(&Cx) -> Option<Transaction>,
) -> Option<(String, Selection)> {
    let mut state = EditorState::new(text);
    state.selection = Selection::range(from, to);
    let syntax = Syntax::parse_with(&state.doc, FEATURES);
    let plans = plans::compile(&state.doc, &syntax, &Default::default(), FEATURES);
    let preview = PreviewState::default();
    let tr = command(&Cx {
        state: &state,
        syntax: &syntax,
        plans: &plans,
        preview: &preview,
        read_only: false,
    })?;
    state.apply(tr);
    Some((state.doc.as_str().to_owned(), state.selection))
}

fn text(text: &str, from: usize, to: usize, command: fn(&Cx) -> Option<Transaction>) -> String {
    run(text, from, to, command).expect("the command applies").0
}

fn table(cx: &Cx) -> Option<Transaction> {
    insert::table(cx, 3, 2)
}

#[test]
fn code_fence_outlasts_selected_backticks() {
    let source = "intro\n\nconst code = ```;\n\nafter";
    let from = source.find("const").unwrap();
    let to = source.find(';').unwrap() + 1;
    assert_eq!(
        text(source, from, to, insert::code_block),
        "intro\n\n````\nconst code = ```;\n````\n\nafter"
    );
    let many = "x`".repeat(1000);
    assert_eq!(
        text(&many, 0, many.len(), insert::code_block),
        format!("```\n{many}\n```")
    );
}

#[test]
fn math_block_separates_from_prose_and_refuses_a_delimiter() {
    let (out, selection) = run("beforeafter", 6, 6, insert::math_block).unwrap();
    assert_eq!(out, "before\n\n$$\n\n$$\n\nafter");
    assert_eq!(selection, Selection::cursor(11));
    let source = "abc\n$$\ndef";
    assert!(run(source, 0, source.len(), insert::math_block).is_none());
    assert_eq!(text("hello", 0, 5, insert::math_block), "$$\nhello\n$$");
}

#[test]
fn table_escapes_selected_text_into_its_first_cell() {
    let (out, selection) = run("a|b", 0, 3, table).unwrap();
    assert_eq!(out, "| a\\|b |  |\n| --- | --- |\n|  |  |\n|  |  |");
    assert_eq!(selection, Selection::cursor(2));
    for (rows, columns) in [(0, 2), (2, 0), (500, 2), (51, 2), (30, 20)] {
        assert!(run("keep", 0, 0, |cx| insert::table(cx, rows, columns)).is_none());
    }
}

#[test]
fn rule_and_code_block_take_their_own_paragraph() {
    assert_eq!(text("ab", 1, 1, insert::rule), "a\n\n---\n\nb");
    assert_eq!(text("hello", 0, 5, insert::rule), "---");
    assert_eq!(text("hello", 0, 5, insert::code_block), "```\nhello\n```");
    assert_eq!(text("a\n\nb", 1, 1, insert::rule), "a\n\n---\n\nb");
    assert_eq!(text("a\nb", 2, 2, insert::rule), "a\n\n---\n\nb");
}

#[test]
fn footnote_takes_the_next_free_number_and_the_selected_prose() {
    let source = "hello note\n\n[^1]: existing";
    assert_eq!(
        text(source, 6, 10, insert::footnote),
        "hello [^2]\n\n[^1]: existing\n\n[^2]: note"
    );
    let (out, selection) = run("hello", 5, 5, insert::footnote).unwrap();
    assert_eq!(out, "hello[^1]\n\n[^1]: ");
    assert_eq!(selection, Selection::cursor(out.len()));
}

#[test]
fn reference_link_waits_for_its_url() {
    let (out, selection) = run("hello", 0, 5, insert::reference_link).unwrap();
    assert_eq!(out, "[hello][link-1]\n\n[link-1]: ");
    assert_eq!(selection, Selection::cursor(out.len()));
    let source = "a [x][link-1] b\n\n[link-1]: https://example.com";
    assert_eq!(
        text(source, 0, 1, insert::reference_link),
        "[a][link-2] [x][link-1] b\n\n[link-1]: https://example.com\n\n[link-2]: "
    );
}

#[test]
fn references_refuse_an_unfinished_code_or_html_tail() {
    for tail in ["```\nunclosed", "<script>\nunclosed", "<!-- unclosed"] {
        let source = format!("hello\n\n{tail}");
        assert!(run(&source, 5, 5, insert::footnote).is_none(), "{tail}");
        assert!(
            run(&source, 5, 5, insert::reference_link).is_none(),
            "{tail}"
        );
    }
}

#[test]
fn structural_markup_never_enters_code_math_or_metadata() {
    let commands: [fn(&Cx) -> Option<Transaction>; 6] = [
        insert::code_block,
        insert::math_block,
        insert::rule,
        insert::footnote,
        insert::reference_link,
        table,
    ];
    for source in [
        "```\nconst a = 1;\n```",
        "---\ntitle: value\n---\n\nbody",
        "$$\nx = 1 + 2\n$$",
    ] {
        for (index, command) in commands.iter().enumerate() {
            assert!(run(source, 7, 7, command).is_none(), "{source:?} #{index}");
        }
    }
    // A caret right at a block's start inserts before it.
    assert_eq!(
        text("```\ncode\n```", 0, 0, insert::rule),
        "---\n\n```\ncode\n```"
    );
}

#[test]
fn clear_formatting_removes_nested_formats_but_keeps_links_and_literal_code() {
    let source =
        "**bold *italic*** and ~~gone~~ and <u>under</u> and `a*b` and [link](https://example.com)";
    assert_eq!(
        text(source, 0, source.len(), insert::clear_formatting),
        "bold italic and gone and under and a\\*b and [link](https://example.com)"
    );
    let literal = "`![alt](path.png) <u>text</u>`";
    assert_eq!(
        text(literal, 0, literal.len(), insert::clear_formatting),
        "\\!\\[alt\\]\\(path\\.png\\) \\<u\\>text\\<\\/u\\>"
    );
    assert_eq!(
        text("a ==marked== b", 0, 14, insert::clear_formatting),
        "a marked b"
    );
    assert_eq!(
        text(
            "<mark style=\"background-color:#fde68a\">hi</mark>",
            0,
            48,
            insert::clear_formatting
        ),
        "hi"
    );
}

#[test]
fn clear_formatting_keeps_formats_outside_a_partial_selection() {
    assert!(run("**bold** tail", 9, 13, insert::clear_formatting).is_none());
    let (out, selection) = run("**bold**", 3, 5, insert::clear_formatting).unwrap();
    assert_eq!(out, "<strong>b</strong>ol<strong>d</strong>");
    assert_eq!(&out[selection.from()..selection.to()], "ol");
    for (source, from, to, expected) in [
        (
            "**foo bar baz**",
            6,
            9,
            "<strong>foo </strong>bar<strong> baz</strong>",
        ),
        ("**foo bar**", 2, 5, "foo<strong> bar</strong>"),
        ("**foo bar**", 6, 9, "<strong>foo </strong>bar"),
        ("`a*b c*d`", 3, 4, "<code>a\\*</code>b<code> c\\*d</code>"),
    ] {
        assert_eq!(
            text(source, from, to, insert::clear_formatting),
            expected,
            "{source}"
        );
    }
    // A caret inside a format clears that whole format.
    assert_eq!(
        text("x **bold** y", 5, 5, insert::clear_formatting),
        "x bold y"
    );
}
