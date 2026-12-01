use super::{
    ast::*, autolink::autolink, blocks::*, inline::*, language, parse::parse, render, table::*,
};
use core::prelude::v1::test;
use gpui::{prelude::*, *};

#[test]
fn block_margins_collapse_like_the_product_document() {
    // p → ul: the paragraph's 0.75em wins over the list's 0.5em;
    // ul → table 10px.
    let blocks = parse("Two follow-ups:\n\n- one\n- two\n\n| A | B |\n| - | - |\n| c | d |");
    assert_eq!(blocks.len(), 3);
    let gap = |a: &Block, b: &Block| edge_bottom(a).max(edge_top(b));
    assert!((gap(&blocks[0], &blocks[1]) - em(0.75)).abs() < 0.01);
    assert!((gap(&blocks[1], &blocks[2]) - 10.).abs() < 0.01);
    let Block::List { items, .. } = &blocks[1] else {
        panic!("list")
    };
    assert_eq!(items.len(), 2);
    assert!(matches!(
        items[0].blocks[0],
        Block::Paragraph { tight: true, .. }
    ));
    // A leading list keeps its first item's margin inside the answer.
    assert!((inner_top(&parse("- a")[0]) - em(ITEM_MARGIN)).abs() < 0.01);
}

#[test]
fn headings_keep_their_level_and_stand_clear_of_the_text_before() {
    let blocks = parse("Intro\n\n# Title\n\nBody\n\n### Part");
    assert!(matches!(blocks[1], Block::Heading(1, _)));
    assert!(matches!(blocks[3], Block::Heading(3, _)));
    let gap = |a: &Block, b: &Block| edge_bottom(a).max(edge_top(b));
    assert!((gap(&blocks[0], &blocks[1]) - em(20. / 14.)).abs() < 0.01);
    assert!((gap(&blocks[1], &blocks[2]) - em(0.75)).abs() < 0.01);
}

#[test]
fn inline_code_and_links_flatten_into_runs_and_targets() {
    let blocks = parse("Use `pad` and [docs](https://example.com) or [x](javascript:alert(1)).");
    let Block::Paragraph { inlines, .. } = &blocks[0] else {
        panic!("paragraph")
    };
    let palette = Palette {
        text: Rgba::default(),
        strong: Rgba::default(),
    };
    let mut out = (String::new(), vec![], vec![]);
    flatten(
        inlines,
        true,
        palette,
        &mut out,
        (FontWeight::NORMAL, false, false, None),
    );
    // Inline code is its own monospace run, with no padding around it.
    assert!(out.0.contains("Use pad and"), "{}", out.0);
    let code = out
        .1
        .iter()
        .scan(0, |at, run| {
            let start = *at;
            *at += run.len;
            Some((start..*at, run))
        })
        .find(|(range, _)| &out.0[range.clone()] == "pad")
        .expect("inline code run");
    assert_eq!(code.1.font.family.as_ref(), crate::theme::mono());
    assert_eq!(out.2.len(), 1, "only the https link is navigable");
    assert_eq!(out.1.iter().map(|r| r.len).sum::<usize>(), out.0.len());
}

/// `Agent Markdown renderer`: GFM tables, task lists, nested lists,
/// strikethrough and rules parse into their blocks; raw HTML stays text,
/// an unsafe link is no link and an image is only its alt text; a
/// `mermaid` fence is kept for the diagram.
#[test]
fn gfm_blocks_parse_and_unsafe_content_stays_inert() {
    let blocks = parse("| Level | Action |\n| :--- | :---: |\n| 1 | Read |\n| 2 | Open |");
    let Block::Table { head, rows, .. } = &blocks[0] else {
        panic!("table")
    };
    assert_eq!((head.len(), rows.len()), (2, 2));
    let blocks = parse("- [x] Done\n- [ ] Next\n  - Nested\n\n~~obsolete~~\n\n---");
    let Block::List { items, .. } = &blocks[0] else {
        panic!("list")
    };
    assert_eq!(
        items.iter().map(|i| i.task).collect::<Vec<_>>(),
        [Some(true), Some(false)]
    );
    assert!(
        items[1]
            .blocks
            .iter()
            .any(|b| matches!(b, Block::List { depth: 2, .. })),
        "nested under its item"
    );
    let Block::Paragraph { inlines, .. } = &blocks[1] else {
        panic!("paragraph")
    };
    assert!(matches!(&inlines[0], Inline::Strike(_)));
    assert_eq!(blocks[2], Block::Rule);
    let blocks = parse(
        "<script>window.pwned = true</script>\n\n[unsafe](javascript:alert(1))\n\n![tracking pixel](https://tracker.example/pixel.png)",
    );
    let text = format!("{blocks:?}");
    assert!(text.contains("<script>"), "raw HTML stays text: {text}");
    let palette = Palette {
        text: Rgba::default(),
        strong: Rgba::default(),
    };
    let mut targets = 0;
    let mut images = vec![];
    for block in &blocks {
        if let Block::Paragraph { inlines, .. } = block {
            let mut out = (String::new(), vec![], vec![]);
            flatten(
                inlines,
                true,
                palette,
                &mut out,
                (FontWeight::NORMAL, false, false, None),
            );
            targets += out.2.len();
            images.extend(inlines.iter().filter_map(|i| match i {
                Inline::Image(alt) => Some(alt.clone()),
                _ => None,
            }));
        }
    }
    assert_eq!(targets, 0, "no navigable link");
    assert_eq!(images, ["tracking pixel"]);
    let blocks = parse("```mermaid\ngraph TD; A-->B\n```");
    assert_eq!(
        blocks[0],
        Block::Code {
            language: "mermaid".into(),
            text: "graph TD; A-->B".into()
        }
    );
}

/// `supports task lists, nested lists, strikethrough, autolinks, rules,
/// and footnotes`: a bare URL is a link to its normalized address, and
/// a referenced footnote is numbered where it is used and listed after
/// the answer.
#[test]
fn bare_urls_link_and_footnotes_follow_the_answer() {
    let blocks = parse(
        "- [x] Done\n- [ ] Next\n  - Nested\n\n~~obsolete~~\n\nhttps://example.com\n\n---\n\nNote[^1]\n\n[^1]: Detail",
    );
    let Block::List { items, .. } = &blocks[0] else {
        panic!("list")
    };
    assert_eq!(
        items.iter().map(|i| i.task).collect::<Vec<_>>(),
        [Some(true), Some(false)]
    );
    assert!(
        items[1]
            .blocks
            .iter()
            .any(|b| matches!(b, Block::List { depth: 2, .. }))
    );
    let Block::Paragraph { inlines, .. } = &blocks[1] else {
        panic!("strike")
    };
    assert!(matches!(&inlines[0], Inline::Strike(_)));
    let Block::Paragraph { inlines, .. } = &blocks[2] else {
        panic!("autolink")
    };
    let [Inline::Link(href, text)] = &inlines[..] else {
        panic!("{inlines:?}")
    };
    assert_eq!(plain(text), "https://example.com");
    assert_eq!(safe_href(href).as_deref(), Some("https://example.com/"));
    assert_eq!(blocks[3], Block::Rule);
    let Block::Paragraph { inlines, .. } = &blocks[4] else {
        panic!("reference")
    };
    assert_eq!(
        inlines,
        &[Inline::Text("Note".into()), Inline::FootnoteRef("1".into())]
    );
    let Block::Footnotes(notes) = blocks.last().unwrap() else {
        panic!("footnotes")
    };
    assert_eq!(notes.len(), 1);
    assert!(format!("{:?}", notes[0]).contains("Detail"));
    assert_eq!(blocks.len(), 6, "the definition left the flow");
    // An unreferenced definition is not listed.
    assert!(
        !parse("Text\n\n[^x]: Orphan")
            .iter()
            .any(|b| matches!(b, Block::Footnotes(_)))
    );
}

/// GFM's autolink literals, without a sentence's trailing punctuation.
#[test]
fn autolink_literals_end_where_the_address_does() {
    let links = |text: &str| -> Vec<(String, String)> {
        autolink(text)
            .into_iter()
            .filter_map(|i| match i {
                Inline::Link(href, text) => Some((href, plain(&text))),
                _ => None,
            })
            .collect()
    };
    let pair = |href: &str, text: &str| (href.to_owned(), text.to_owned());
    assert_eq!(
        links("Visit www.example.com."),
        [pair("http://www.example.com", "www.example.com")]
    );
    assert_eq!(
        links("(see https://a.example/x?y=1)!"),
        [pair("https://a.example/x?y=1", "https://a.example/x?y=1")]
    );
    assert_eq!(
        links("Wiki https://en.wikipedia.org/wiki/Rust_(language) ok"),
        [pair(
            "https://en.wikipedia.org/wiki/Rust_(language)",
            "https://en.wikipedia.org/wiki/Rust_(language)"
        )]
    );
    assert_eq!(
        links("mail me@example.com, please"),
        [pair("mailto:me@example.com", "me@example.com")]
    );
    assert!(links("https://localhost and xhttps://a.example").is_empty());
    assert_eq!(
        plain(&autolink("go to https://a.example.")),
        "go to https://a.example."
    );
}

/// `renders semantic GFM tables inside a bounded horizontal viewport`:
/// each column keeps its authored alignment.
#[test]
fn table_columns_keep_their_authored_alignment() {
    let blocks = parse(
        "| Level | Action | Meaning |\n| :--- | :---: | ---: |\n| 1 | Read | Distribute |\n| 2 | Open | Activate |",
    );
    let Block::Table { head, rows, align } = &blocks[0] else {
        panic!("table")
    };
    assert_eq!((head.len(), rows.len()), (3, 2));
    assert_eq!(align, &[Align::Left, Align::Center, Align::Right]);
    assert_eq!(
        align.iter().map(|a| text_align(*a)).collect::<Vec<_>>(),
        [
            Some(TextAlign::Left),
            Some(TextAlign::Center),
            Some(TextAlign::Right)
        ]
    );
    assert_eq!(text_align(Align::None), None);
    assert!(plain(&rows[1][2]).contains("Activate"));
}

struct Answer(&'static str);
impl Render for Answer {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        use crate::ui::appearance::ActiveAppearance as _;
        let t = cx.palette();
        div()
            .w(px(240.))
            .child(render(self.0, t, "answer", 0, 240., window, cx))
    }
}

/// `uses the message language for locale-aware reading typography` and
/// the bounded table viewport: a Chinese answer names `zh-Hans` and its
/// text takes that script's faces; a wide table's viewport takes
/// keyboard focus and scrolls with the arrows.
#[gpui::test]
fn an_answer_names_its_language_and_its_table_viewport_takes_the_keyboard(
    cx: &mut gpui::TestAppContext,
) {
    use crate::ui::fonts::test_support::take_asked;
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    assert_eq!(
        language("用户访谈已经完成，接下来修复编辑器问题。"),
        "zh-Hans"
    );
    assert_eq!(language("Release notes"), "en");
    let (_, cx) = cx.add_window_view(|_, _| Answer("用户访谈已经完成，接下来修复编辑器问题。"));
    take_asked();
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("agent-markdown-lang:zh-Hans").is_some());
    assert_eq!(take_asked(), [Some("zh-Hans".into())]);

    let wide = "| A | B | C | D |\n| :--- | :---: | ---: | - |\n| aaaaaaaaaaaaaaaaaaaa | bbbbbbbbbbbbbbbbbbbb | cccccccccccccccccccc | dddddddddddddddddddd |";
    let (_, cx) = cx.add_window_view(|_, _| Answer(wide));
    let draw = |cx: &mut gpui::VisualTestContext| {
        cx.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        })
    };
    draw(cx);
    let viewport = cx.debug_bounds("agent-markdown-table-scroll").unwrap();
    let grid = |cx: &mut gpui::VisualTestContext| {
        cx.debug_bounds("agent-markdown-table-grid")
            .unwrap()
            .origin
            .x
    };
    let start = grid(cx);
    assert!(
        cx.debug_bounds("agent-markdown-table-grid")
            .unwrap()
            .size
            .width
            > viewport.size.width,
        "the table is wider than its viewport"
    );
    // Not focused yet: the arrows move nothing.
    cx.simulate_keystrokes("right");
    draw(cx);
    assert_eq!(grid(cx), start);
    // The viewport is a tab stop; focused, the arrows scroll it.
    cx.update(|w, cx| w.focus_next(cx));
    draw(cx);
    cx.simulate_keystrokes("right");
    draw(cx);
    assert_eq!(grid(cx), start - px(40.));
    cx.simulate_keystrokes("left left");
    draw(cx);
    assert_eq!(grid(cx), start, "never before the start");
}

#[test]
fn table_columns_share_extra_width_in_proportion() {
    assert_eq!(column_widths(&[100., 100.], 300.), vec![150., 150.]);
    assert_eq!(column_widths(&[200., 300.], 400.), vec![200., 300.]);
}
