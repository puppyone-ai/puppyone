//! `markdownSelectionToolbar.test.ts`: block-type choices and highlight
//! colours over the selection.
use super::super::{
    highlight::{self, HighlightColor, HighlightState},
    selection::{self, BlockType, InlineFormat},
};
use crate::file_bench::{
    engines::text::{selection::Selection, state::EditorState},
    viewers::markdown::{
        composition::FEATURES,
        core::{plans, plans::Plan, syntax::Syntax},
    },
};

struct Doc {
    state: EditorState,
    syntax: Syntax,
    plans: Vec<Plan>,
}

fn doc(text: &str, from: usize, to: usize) -> Doc {
    let mut state = EditorState::new(text);
    state.selection = Selection::range(from, to);
    let syntax = Syntax::parse_with(&state.doc, FEATURES);
    let plans = plans::compile(&state.doc, &syntax, &Default::default(), FEATURES);
    Doc {
        state,
        syntax,
        plans,
    }
}

fn around(text: &str, word: &str) -> Doc {
    let from = text.find(word).unwrap();
    doc(text, from, from + word.len())
}

impl Doc {
    fn block(mut self, kind: BlockType) -> Option<(String, String)> {
        if !selection::can_format(&self.state, &self.syntax, &self.plans, false) {
            return None;
        }
        let tr = selection::set_block_type(&self.state, &self.syntax, kind)?;
        self.state.apply(tr);
        let s = self.state.selection;
        let text = self.state.doc.as_str().to_owned();
        let selected = text[s.from()..s.to()].to_owned();
        Some((text, selected))
    }

    fn highlight(mut self, color: Option<usize>) -> Option<Doc> {
        let tr = highlight::apply(
            &self.state,
            &self.syntax,
            &self.plans,
            color.map(HighlightColor),
        )?;
        self.state.apply(tr);
        Some(doc(
            self.state.doc.as_str(),
            self.state.selection.anchor,
            self.state.selection.head,
        ))
    }

    fn text(&self) -> &str {
        self.state.doc.as_str()
    }

    fn color(&self) -> Option<HighlightState> {
        highlight::state(&self.state, &self.syntax)
    }

    /// Every inline HTML element closes (`inlineHtml.status === "complete"`).
    fn balanced(&self) -> bool {
        let opens = self.text().matches("<mark").count() + self.text().matches("<u>").count();
        let complete = self
            .syntax
            .elements
            .iter()
            .filter(|e| InlineFormat::Highlight.matches(e) || InlineFormat::Underline.matches(e))
            .count();
        opens == complete
    }
}

const YELLOW: usize = 0;
const GREEN: usize = 1;
const BLUE: usize = 2;
const PINK: usize = 3;

#[test]
fn block_types_rewrite_the_selected_line_prefixes() {
    assert_eq!(
        doc("hello world", 0, 4).block(BlockType::Heading(2)),
        Some(("## hello world".into(), "hell".into()))
    );
    assert_eq!(
        doc("- hello\n- world", 2, 7).block(BlockType::Heading(2)),
        Some(("## hello\n- world".into(), "hello".into()))
    );
    assert_eq!(
        doc("one\ntwo", 0, 7).block(BlockType::OrderedList),
        Some(("1. one\n2. two".into(), "one\n2. two".into()))
    );
    // A selection ending at the next line's start leaves that line alone.
    let fence = "hello\n```js\nconst x = 1;\n```";
    assert_eq!(
        doc(fence, 0, 6).block(BlockType::Heading(2)).unwrap().0,
        "## hello\n```js\nconst x = 1;\n```"
    );
    for (source, kind, expected) in [
        ("# [x] Title", BlockType::Paragraph, "[x] Title"),
        ("> [x] note", BlockType::Heading(2), "## [x] note"),
        ("> - nested", BlockType::Paragraph, "nested"),
        ("- [ ] task", BlockType::Quote, "> task"),
        ("  - item", BlockType::TaskList, "  - [ ] item"),
    ] {
        let len = source.len();
        assert_eq!(
            doc(source, 0, len).block(kind).unwrap().0,
            expected,
            "{source}"
        );
    }
}

#[test]
fn block_types_normalize_heading_markers() {
    for (source, kind, expected) in [
        ("Title\n====", BlockType::Heading(2), "## Title"),
        ("Title\n----", BlockType::Quote, "> Title"),
        ("## Title ##", BlockType::Paragraph, "Title"),
    ] {
        assert_eq!(
            around(source, "Title").block(kind).unwrap().0,
            expected,
            "{source}"
        );
    }
}

#[test]
fn the_toolbar_reads_the_selection() {
    for (source, word, kind) in [
        ("hello", "hello", BlockType::Paragraph),
        ("### hello", "hello", BlockType::Heading(3)),
        ("hello\n---", "hello", BlockType::Heading(2)),
        ("- [x] hello", "hello", BlockType::TaskList),
        ("- hello", "hello", BlockType::BulletList),
        ("12) hello", "hello", BlockType::OrderedList),
        ("> hello", "hello", BlockType::Quote),
    ] {
        let d = around(source, word);
        assert_eq!(selection::block_type(&d.state, &d.syntax), kind, "{source}");
    }
    let d = around("a **bold** b", "bold");
    assert!(selection::format_active(
        &d.state,
        &d.syntax,
        InlineFormat::Strong
    ));
    assert!(!selection::format_active(
        &d.state,
        &d.syntax,
        InlineFormat::Emphasis
    ));
    let d = around("a <u>under</u> b", "under");
    assert!(selection::format_active(
        &d.state,
        &d.syntax,
        InlineFormat::Underline
    ));
}

#[test]
fn prose_is_formattable_and_code_tables_and_metadata_are_not() {
    for source in [
        "```js\nhello\n```",
        "---\ntitle: hello\n---",
        "| hello | world |\n| --- | --- |\n| one | two |",
        "$$\nhello\n$$",
    ] {
        let d = around(source, "hello");
        assert!(
            !selection::can_format(&d.state, &d.syntax, &d.plans, false),
            "{source}"
        );
    }
    let d = doc("hello world", 3, 3);
    assert!(!selection::can_format(&d.state, &d.syntax, &d.plans, false));
    let d = doc("hello world", 0, 4);
    assert!(selection::can_format(&d.state, &d.syntax, &d.plans, false));
    assert!(!selection::can_format(&d.state, &d.syntax, &d.plans, true));
    // Inline markers cannot span paragraphs; block types can.
    let d = doc("one\n\ntwo", 0, 8);
    assert!(!selection::can_format_inline(&d.state, &d.syntax));
    assert!(
        doc("one\n\ntwo", 0, 8)
            .block(BlockType::BulletList)
            .is_some()
    );
    let d = around("- item text", "item");
    assert!(selection::can_format_inline(&d.state, &d.syntax));
}

#[test]
fn highlight_colours_persist_replace_and_remove() {
    let yellow = doc("hello world", 0, 4).highlight(Some(YELLOW)).unwrap();
    assert_eq!(
        yellow.text(),
        "<mark style=\"background-color: #fff2a8; color: #202124\">hell</mark>o world"
    );
    assert_eq!(
        yellow.color(),
        Some(HighlightState::Color(HighlightColor(YELLOW)))
    );
    let pink = yellow.highlight(Some(PINK)).unwrap();
    assert!(pink.text().contains("background-color: #ffd6e7"));
    assert_eq!(pink.text().matches("<mark").count(), 1);
    let none = pink.highlight(None).unwrap();
    assert_eq!(none.text(), "hello world");
    assert_eq!(none.color(), None);
}

#[test]
fn highlight_changes_only_the_selected_part() {
    let blue = doc("==one **two** three==", 6, 13)
        .highlight(Some(BLUE))
        .unwrap();
    assert_eq!(
        blue.text(),
        "<mark>one </mark><mark style=\"background-color: #cbe6ff; color: #202124\">**two**</mark><mark> three</mark>"
    );
    assert_eq!(
        blue.color(),
        Some(HighlightState::Color(HighlightColor(BLUE)))
    );
    let removed = doc("==one two three==", 6, 9).highlight(None).unwrap();
    assert_eq!(removed.text(), "<mark>one </mark>two<mark> three</mark>");
    let saved = "<mark style=\"background-color: #ffd6e7; color: #202124\">hello</mark> world";
    let d = around(saved, "hello");
    assert_eq!(d.color(), Some(HighlightState::Color(HighlightColor(PINK))));
    assert_eq!(d.highlight(None).unwrap().text(), "hello world");
    assert_eq!(
        around("==hello== x", "hello").color(),
        Some(HighlightState::Default)
    );
}

#[test]
fn highlight_html_stays_balanced_across_format_boundaries() {
    for (source, first, last) in [
        ("<u>one two</u> three", "two", "three"),
        ("one <strong>two three</strong>", "one", "two"),
        ("<u>one two</u> three <em>four five</em>", "two", "four"),
    ] {
        let from = source.find(first).unwrap();
        let to = source.find(last).unwrap() + last.len();
        let green = doc(source, from, to).highlight(Some(GREEN)).unwrap();
        assert!(green.balanced(), "{}", green.text());
        assert_eq!(
            green.color(),
            Some(HighlightState::Color(HighlightColor(GREEN))),
            "{}",
            green.text()
        );
    }
    for (from, to) in [(0, 10), (7, 14)] {
        let purple = doc("<u>one two</u> three", from, to)
            .highlight(Some(4))
            .unwrap();
        assert!(purple.balanced(), "{}", purple.text());
    }
}

#[test]
fn highlight_refuses_code_markers_read_only_and_paragraph_spans() {
    for (source, from, to) in [
        ("`hello`", 1, 6),
        ("<u>hello</u>", 1, 6),
        ("one\n\ntwo", 0, 8),
    ] {
        assert!(
            doc(source, from, to).highlight(Some(PINK)).is_none(),
            "{source}"
        );
    }
    let d = doc("hello", 0, 5);
    assert!(!highlight::can_highlight(
        &d.state, &d.syntax, &d.plans, true
    ));
}
