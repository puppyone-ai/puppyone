use super::{
    RenderActions, ast::*, blocks::*, inline::*, language, parse::parse, render,
    render_with_actions, table::*,
};
use core::prelude::v1::test;
use gpui::{prelude::*, *};

#[test]
fn block_margins_collapse_like_the_product_document() {
    // p → ul: lead-in paragraph couples tightly to its top-level list (4px);
    // ul → p: exiting a list restores the full paragraph break (14px);
    // ul → table: structured block's 16px wins.
    let blocks = parse(
        "Two follow-ups:\n\n- one\n- two\n\nNext paragraph.\n\n| A | B |\n| - | - |\n| c | d |",
    );
    assert_eq!(blocks.len(), 4);
    assert!((block_gap(&blocks[0], &blocks[1]) - LEAD_IN_LIST_GAP).abs() < 0.01);
    assert!((block_gap(&blocks[1], &blocks[2]) - 14.).abs() < 0.01);
    assert!((block_gap(&blocks[2], &blocks[3]) - 16.).abs() < 0.01);
    let Block::List { items, .. } = &blocks[1] else {
        panic!("list")
    };
    assert_eq!(items.len(), 2);
    assert!(matches!(
        items[0].blocks[0],
        Block::Paragraph { tight: true, .. }
    ));
    // A tight list adds no extra inner top margin; items stay at wrapped-line cadence.
    assert!((inner_top(&parse("- a")[0]) - em(ITEM_MARGIN)).abs() < 0.01);
    assert!((ITEM_MARGIN).abs() < 0.01);
}

#[test]
fn headings_keep_their_level_and_stand_clear_of_the_text_before() {
    let blocks = parse("Intro\n\n# Title\n\nBody\n\n### Part");
    assert!(matches!(blocks[1], Block::Heading(1, _)));
    assert!(matches!(blocks[3], Block::Heading(3, _)));
    assert!((block_gap(&blocks[0], &blocks[1]) - 24.).abs() < 0.01);
    assert!((block_gap(&blocks[1], &blocks[2]) - 4.).abs() < 0.01);
    assert!((edge_bottom(&blocks[1]) - 4.).abs() < 0.01);
}

#[test]
fn tight_list_keeps_a_space_between_code_and_emphasis() {
    let mut out = Flattened::default();
    flatten(
        &[
            Inline::Code("@CNM".into()),
            Inline::Text("  ".into()),
            Inline::Strong(vec![Inline::Text("的现状".into())]),
        ],
        false,
        inline_palette(&crate::theme::Theme::new(false), None),
        &mut out,
        (FontWeight::MEDIUM, false, false, None),
        crate::theme::sans(),
    );
    assert_eq!(
        crate::ui::rich_text::strip_inline_spacers(&out.text),
        "@CNM 的现状"
    );
}

#[test]
fn chat_cached_prose_distinguishes_the_language_of_identical_text() {
    let inlines = [Inline::Text("中文".into())];
    let palette = inline_palette(&crate::theme::Theme::new(false), None);
    for streaming in [false, true] {
        let prepare = |lang: &str| {
            crate::ui::fonts::with_content_language(
                Some(&SharedString::from(lang.to_owned())),
                || {
                    super::cache::cached_prepared_inline(
                        &inlines,
                        false,
                        palette,
                        FontWeight::MEDIUM,
                        &super::Face::default(),
                        streaming,
                    )
                },
            )
        };
        let simplified = prepare("zh-Hans");
        let traditional = prepare("zh-Hant");
        assert!(!std::sync::Arc::ptr_eq(&simplified, &traditional));
        assert!(std::sync::Arc::ptr_eq(&simplified, &prepare("zh-Hans")));
    }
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
        link: Rgba::default(),
    };
    let mut out = Flattened::default();
    flatten(
        inlines,
        true,
        palette,
        &mut out,
        (FontWeight::NORMAL, false, false, None),
        crate::theme::sans(),
    );
    // Inline code is its own monospace run backed by a rounded inline pill.
    assert!(
        out.text.replace('\u{2009}', "").contains("Use pad and"),
        "{}",
        out.text
    );
    let code = out
        .runs
        .iter()
        .scan(0, |at, run| {
            let start = *at;
            *at += run.len;
            Some((start..*at, run))
        })
        .find(|(range, _)| out.text[range.clone()].replace('\u{2009}', "") == "pad")
        .expect("inline code run");
    assert_eq!(code.1.font.family.as_ref(), crate::theme::mono());
    assert!(code.1.background_color.is_none());
    // Padding takes space in the proportional face and is absent on copy.
    let padding = "\u{2009}\u{2009}";
    let thin = padding.len();
    assert_eq!(
        crate::ui::rich_text::strip_inline_spacers(&out.text[out.code_pills[0].clone()]),
        "pad"
    );
    assert_eq!(out.code_pills, vec![code.0.start - thin..code.0.end + thin]);
    for pad in [
        code.0.start - thin..code.0.start,
        code.0.end..code.0.end + thin,
    ] {
        assert_eq!(&out.text[pad.clone()], padding);
        let run = out
            .runs
            .iter()
            .scan(0, |at, run| {
                let start = *at;
                *at += run.len;
                Some((start..*at, run))
            })
            .find(|(range, _)| *range == pad)
            .expect("pad run");
        assert_eq!(run.1.font.family.as_ref(), crate::theme::sans());
    }
    assert_eq!(out.links.len(), 1, "only the https link is navigable");
    assert_eq!(
        out.chips.len(),
        1,
        "the https link is decorated as an inline chip"
    );
    assert_eq!(
        out.runs.iter().map(|r| r.len).sum::<usize>(),
        out.text.len()
    );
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
        link: Rgba::default(),
    };
    let mut targets = 0;
    let mut images = vec![];
    for block in &blocks {
        if let Block::Paragraph { inlines, .. } = block {
            let mut out = Flattened::default();
            flatten(
                inlines,
                true,
                palette,
                &mut out,
                (FontWeight::NORMAL, false, false, None),
                crate::theme::sans(),
            );
            targets += out.links.len();
            images.extend(inlines.iter().filter_map(|i| match i {
                Inline::Image { alt, .. } => Some(alt.clone()),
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

#[path = "math_tests.rs"]
mod math_tests;

const FIBONACCI: &str =
    "用数学公式表达就是：\n\n$$F(n)=F(n-1)+F(n-2)$$\n\n其中 $F(0)=0$，$F(1)=1$。";

#[gpui::test]
fn a_fibonacci_reply_has_a_display_equation_and_inline_initial_values(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Answer(FIBONACCI));
    cx.update(|w, cx| w.draw(cx).clear(cx));
    let display = cx.debug_bounds("agent-math-display").expect("display math");
    let inline = cx.debug_bounds("agent-math-inline").expect("inline math");
    assert!(display.bottom() <= inline.top());
    assert!(
        inline.size.height < px(40.),
        "the sentence should stay on one line"
    );
    assert_eq!(
        super::plain_text(FIBONACCI),
        FIBONACCI.replace("\n\n", "\n")
    );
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

    // Pure vertical wheel over a wide table must NOT drift it horizontally;
    // explicit horizontal swipe / Shift+Wheel must pan it cleanly.
    let table_center = cx
        .debug_bounds("agent-markdown-table-scroll")
        .unwrap()
        .center();
    cx.simulate_event(ScrollWheelEvent {
        position: table_center,
        delta: ScrollDelta::Pixels(point(px(0.), px(-80.))),
        ..Default::default()
    });
    draw(cx);
    assert_eq!(
        grid(cx),
        start,
        "vertical wheel over wide chat table must never slide it horizontally"
    );
    cx.simulate_event(ScrollWheelEvent {
        position: table_center,
        delta: ScrollDelta::Pixels(point(px(-50.), px(0.))),
        ..Default::default()
    });
    draw(cx);
    assert_eq!(grid(cx), start - px(50.));
    cx.simulate_event(ScrollWheelEvent {
        position: table_center,
        delta: ScrollDelta::Pixels(point(px(0.), px(50.))),
        modifiers: Modifiers {
            shift: true,
            ..Default::default()
        },
        ..Default::default()
    });
    draw(cx);
    assert_eq!(grid(cx), start);

    // A narrow table that fits inside the column does not claim a tab stop or
    // focus box when clicked.
    let narrow = "| Col | N |\n| --- | --- |\n| Foo | 9 |";
    let (_, narrow_cx) = cx.add_window_view(|_, _| Answer(narrow));
    draw(narrow_cx);
    let narrow_vp = narrow_cx
        .debug_bounds("agent-markdown-table-scroll")
        .unwrap();
    let narrow_grid = narrow_cx.debug_bounds("agent-markdown-table-grid").unwrap();
    assert!(
        narrow_grid.size.width <= narrow_vp.size.width + px(0.5),
        "narrow table fits without horizontal overflow"
    );
    narrow_cx.update(|w, cx| w.focus_next(cx));
    draw(narrow_cx);
    assert!(
        narrow_cx.update(|w, _cx| w.focused(_cx).is_none()),
        "a non-overflowing table must not steal focus"
    );
}

#[test]
fn table_columns_size_to_content_and_detect_numeric_cells() {
    // Medium 2-column table stays content-sized instead of stretching to 660px.
    assert_eq!(column_widths(&[240., 100.], 660.), vec![240., 100.]);
    // Very tiny table gently lifts to the calm minimum floor (~48%, capped at 320px).
    assert_eq!(column_widths(&[80., 80.], 660.), vec![160., 160.]);
    // Wide table preserves natural widths for horizontal scrolling.
    assert_eq!(column_widths(&[200., 300.], 400.), vec![200., 300.]);

    assert!(is_numeric_cell("9"));
    assert!(is_numeric_cell(" 35 "));
    assert!(is_numeric_cell("$1,024.50"));
    assert!(is_numeric_cell("+42%"));
    assert!(!is_numeric_cell("排除 .git/ 目录"));
    assert!(!is_numeric_cell(""));
}

struct InteractiveAnswer {
    markdown: String,
    actions: RenderActions,
}
impl Render for InteractiveAnswer {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        use crate::ui::appearance::ActiveAppearance as _;
        let t = cx.palette();
        div().w(px(480.)).child(render_with_actions(
            &self.markdown,
            t,
            "interactive-answer",
            0,
            480.,
            self.actions.clone(),
            window,
            cx,
        ))
    }
}

#[gpui::test]
fn codex_chip_row_and_local_inline_image_route_clicks_to_sidebar(cx: &mut gpui::TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;

    cx.update(gpui_kit::init);
    let dir = tempfile::tempdir().unwrap();
    let svg_path = dir.path().join("Blackstar-mark.svg");
    std::fs::write(
        &svg_path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40" fill="#000"/></svg>"##,
    )
    .unwrap();

    let opened_files = Rc::new(RefCell::new(Vec::<String>::new()));
    let opened_urls = Rc::new(RefCell::new(Vec::<String>::new()));
    let files_sink = opened_files.clone();
    let urls_sink = opened_urls.clone();
    let actions = RenderActions {
        workspace_root: Some(dir.path().to_path_buf()),
        media_source: None,
        on_open_file: Some(Rc::new(move |path, _, _| {
            files_sink.borrow_mut().push(path);
        })),
        on_open_url: Some(Rc::new(move |url, _, _| {
            urls_sink.borrow_mut().push(url);
        })),
        ..Default::default()
    };

    // Use POSIX `/` separators inside Markdown destinations: CommonMark treats
    // `\.` in raw Windows tempdir paths (`...\Temp\.tmpXXXX\...`) as an escape
    // sequence and strips the backslash.
    let svg_md_path = svg_path.to_string_lossy().replace('\\', "/");
    let md = format!(
        "![Blackstar]({svg_md_path})\n\n[完整 SVG]({svg_md_path}) · [预览站点](http://localhost:3000/app)",
    );
    let (_, cx) = cx.add_window_view(|_, _| InteractiveAnswer {
        markdown: md,
        actions,
    });
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });

    assert!(
        cx.debug_bounds("agent-markdown-image:Blackstar").is_some(),
        "local standalone image renders as an inline preview card"
    );
    assert!(
        cx.debug_bounds("agent-markdown-chip-row").is_some(),
        "file + web links render as a Codex-style interactive chip row"
    );
    let svg_chip = cx
        .debug_bounds("agent-markdown-chip:完整 SVG")
        .expect("file chip bounds");
    let web_chip = cx
        .debug_bounds("agent-markdown-chip:预览站点")
        .expect("web chip bounds");

    cx.simulate_click(svg_chip.center(), Modifiers::none());
    cx.simulate_click(web_chip.center(), Modifiers::none());
    assert_eq!(*opened_files.borrow(), vec![svg_md_path]);
    assert_eq!(
        *opened_urls.borrow(),
        vec!["http://localhost:3000/app".to_owned()]
    );
}

#[test]
fn inline_prose_chips_carry_icons_tooltips_and_clean_copy_text() {
    let blocks = parse(
        "已修复 `src/features/desktop_agent/ui/agent_markdown/table.rs:230`，普通代码 `AgentTheme` 保持不变，打开 [本地预览](http://localhost:3000/chat) 查看。",
    );
    let Block::Paragraph { inlines, .. } = &blocks[0] else {
        panic!("paragraph")
    };
    let palette = Palette {
        text: Rgba::default(),
        strong: Rgba::default(),
        link: Rgba::default(),
    };
    let mut out = Flattened::default();
    flatten(
        inlines,
        true,
        palette,
        &mut out,
        (FontWeight::NORMAL, false, false, None),
        crate::theme::sans(),
    );
    assert_eq!(
        out.chips.len(),
        2,
        "file path + web URL become inline chips"
    );
    assert_eq!(out.chips[0].icon_name, "code-xml");
    assert_eq!(
        out.chips[0].tooltip,
        "src/features/desktop_agent/ui/agent_markdown/table.rs:230"
    );
    assert!(!out.chips[0].is_web);
    assert_eq!(out.chips[1].icon_name, "globe-2");
    assert_eq!(out.chips[1].tooltip, "http://localhost:3000/chat");
    assert!(out.chips[1].is_web);
    // A named file reads as one link: exactly its name, at the sentence's own
    // weight, with no icon slot or padding around it.
    assert_eq!(&out.text[out.chips[0].range.clone()], "table.rs:230");
    assert_eq!(&out.text[out.chips[1].range.clone()], "本地预览");
    let chip_run = out
        .runs
        .iter()
        .scan(0, |at, run| {
            let start = *at;
            *at += run.len;
            Some((start..*at, run))
        })
        .find(|(range, _)| *range == out.chips[0].range)
        .expect("one run for the chip");
    assert_eq!(chip_run.1.font.weight, FontWeight::NORMAL);
    // Copying strips reserved icon spacers cleanly.
    let copied = crate::ui::rich_text::strip_inline_spacers(&out.text);
    assert!(
        copied.contains("已修复 table.rs:230，普通代码 AgentTheme 保持不变，打开 本地预览 查看。"),
        "unexpected copied text: {copied}"
    );
}

#[gpui::test]
fn inline_image_loads_through_channel2_media_source_without_local_disk(
    cx: &mut gpui::TestAppContext,
) {
    use super::WorkspaceMediaSource;
    use std::cell::RefCell;
    use std::rc::Rc;

    let mut png = Vec::new();
    image::RgbaImage::from_pixel(4, 4, image::Rgba([0x22, 0x66, 0xCC, 0xFF]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("encode png");

    let source = WorkspaceMediaSource::from_loader("test-cloud:kpi", move |rel| {
        (rel == "charts/kpi.png").then(|| png.clone())
    });
    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    let opened_cb = opened.clone();
    let actions = RenderActions {
        workspace_root: None,
        media_source: Some(source),
        on_open_file: Some(Rc::new(move |p, _, _| opened_cb.borrow_mut().push(p))),
        on_open_url: None,
        ..Default::default()
    };

    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| InteractiveAnswer {
        markdown: "![KPI Chart](/workspace/repo/charts/kpi.png)".into(),
        actions,
    });
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    // First draw schedules off-thread Channel 2 load; background executor resolves it.
    cx.run_until_parked();
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    let bounds = cx
        .debug_bounds("agent-markdown-image:KPI Chart")
        .expect("Channel 2 workspace image rendered after async load");
    cx.simulate_click(bounds.center(), Modifiers::none());
    assert_eq!(*opened.borrow(), vec!["charts/kpi.png".to_owned()]);
}

#[gpui::test]
fn mixed_text_and_multi_image_paragraph_renders_both_prose_and_images(
    cx: &mut gpui::TestAppContext,
) {
    use super::WorkspaceMediaSource;
    use std::cell::RefCell;
    use std::rc::Rc;

    let mut png = Vec::new();
    image::RgbaImage::from_pixel(4, 4, image::Rgba([0x33, 0xAA, 0x66, 0xFF]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("encode png");

    let source = WorkspaceMediaSource::from_loader("test-mixed:imgs", move |rel| {
        matches!(rel, "charts/a.png" | "charts/b.png").then(|| png.clone())
    });
    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    let opened_cb = opened.clone();
    let actions = RenderActions {
        workspace_root: None,
        media_source: Some(source),
        on_open_file: Some(Rc::new(move |p, _, _| opened_cb.borrow_mut().push(p))),
        on_open_url: None,
        ..Default::default()
    };

    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| InteractiveAnswer {
        markdown: "Here are both charts:\n![Chart A](charts/a.png) ![Chart B](charts/b.png)".into(),
        actions,
    });
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    let bounds_a = cx
        .debug_bounds("agent-markdown-image:Chart A")
        .expect("Chart A rendered in mixed text+image paragraph");
    let bounds_b = cx
        .debug_bounds("agent-markdown-image:Chart B")
        .expect("Chart B rendered alongside Chart A");
    cx.simulate_click(bounds_a.center(), Modifiers::none());
    cx.simulate_click(bounds_b.center(), Modifiers::none());
    assert_eq!(
        *opened.borrow(),
        vec!["charts/a.png".to_owned(), "charts/b.png".to_owned()]
    );
}

#[gpui::test]
fn fenced_svg_and_html_render_visual_artifact_cards_toggle_source_and_open_preview(
    cx: &mut gpui::TestAppContext,
) {
    use super::artifact_card::html_snapshot_request;
    use crate::render_service::html_snapshot::{RenderedHtml, seed_ready_for_tests};
    use std::cell::RefCell;
    use std::rc::Rc;

    let html_src = "<!doctype html><html><head><title>Metrics Card</title></head><body><h1>42ms</h1></body></html>";
    let svg_src = r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><circle cx="16" cy="16" r="12" fill="teal"/></svg>"#;

    cx.update(gpui_kit::init);
    // Seed a deterministic snapshot image matching the window's active palette so
    // the test exercises the full `Ready(RenderImage)` visual preview branch.
    let buf = image::RgbaImage::from_pixel(40, 25, image::Rgba([0x10, 0x80, 0xE0, 0xFF]));
    let render_img = std::sync::Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
    let palette = cx.read(|cx| {
        use crate::ui::appearance::ActiveAppearance as _;
        cx.palette()
    });
    let req = html_snapshot_request(html_src, &palette);
    seed_ready_for_tests(
        &req,
        RenderedHtml {
            image: render_img,
            width: 800.,
            height: 500.,
        },
    );

    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    let opened_cb = opened.clone();
    let actions = RenderActions {
        workspace_root: None,
        media_source: None,
        on_open_file: Some(Rc::new(move |p, _, _| opened_cb.borrow_mut().push(p))),
        on_open_url: None,
        ..Default::default()
    };

    let (_, cx) = cx.add_window_view(|_, _| InteractiveAnswer {
        markdown: format!("```html\n{html_src}\n```\n\n```svg\n{svg_src}\n```"),
        actions,
    });
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });

    assert!(
        cx.debug_bounds("agent-markdown-html-card").is_some(),
        "HTML artifact card renders"
    );
    assert!(
        cx.debug_bounds("agent-markdown-html-preview").is_some(),
        "HTML GPU snapshot stage renders when snapshot is ready"
    );
    assert!(
        cx.debug_bounds("agent-markdown-svg-card").is_some(),
        "SVG artifact card renders"
    );
    assert!(
        cx.debug_bounds("agent-markdown-svg-preview").is_some(),
        "SVG 2x native preview renders"
    );

    // Clicking the HTML preview opens a materialized `.html` file via `on_open_file`.
    let html_preview = cx.debug_bounds("agent-markdown-html-preview").unwrap();
    cx.simulate_click(html_preview.center(), Modifiers::none());
    assert_eq!(opened.borrow().len(), 1);
    let materialized = std::path::PathBuf::from(&opened.borrow()[0]);
    assert_eq!(
        materialized.extension().and_then(|e| e.to_str()),
        Some("html")
    );
    assert!(materialized.is_file());

    // Clicking `[View source]` switches the HTML card from Preview to Code view.
    let toggle = cx
        .debug_bounds("agent-artifact-toggle-source:html")
        .expect("HTML toggle source button");
    cx.simulate_click(toggle.center(), Modifiers::none());
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    assert!(
        cx.debug_bounds("agent-markdown-html-preview").is_none(),
        "HTML preview hides when toggled to source mode"
    );
}

#[test]
fn apply_alpha_segments_preserves_byte_coverage_and_scales_decoration_alpha() {
    let base = Hsla {
        h: 0.5,
        s: 0.2,
        l: 0.5,
        a: 1.0,
    };
    let runs = vec![TextRun {
        len: 12,
        font: Font::default(),
        color: base,
        background_color: Some(base),
        underline: Some(UnderlineStyle {
            thickness: px(1.),
            color: Some(base),
            wavy: false,
        }),
        strikethrough: Some(StrikethroughStyle {
            thickness: px(1.),
            color: Some(base),
        }),
    }];
    let out = apply_alpha_segments_to_runs(&runs, &[(4..9, 0.25), (9..12, 0.1)]);
    assert_eq!(out.iter().map(|r| r.len).sum::<usize>(), 12);
    assert_eq!(out.len(), 3);
    assert_eq!(out[0].len, 4);
    assert!((out[0].color.a - 1.0).abs() < 1e-4);
    assert_eq!(out[1].len, 5);
    assert!((out[1].color.a - 0.25).abs() < 1e-4);
    assert!((out[1].background_color.unwrap().a - 0.25).abs() < 1e-4);
    assert!((out[1].underline.as_ref().unwrap().color.unwrap().a - 0.25).abs() < 1e-4);
    assert!((out[1].strikethrough.as_ref().unwrap().color.unwrap().a - 0.25).abs() < 1e-4);
    assert_eq!(out[2].len, 3);
    assert!((out[2].color.a - 0.1).abs() < 1e-4);
}

#[test]
fn split_streaming_parse_matches_settled_ast_on_completed_blocks() {
    let doc = "# Heading\n\nFirst paragraph with **bold**.\n\n- item 1\n- item 2\n\n```rust\nfn ok() {}\n```\n\n| A | B |\n| - | - |\n| 1 | 2 |\n\nFinal paragraph.";
    let split = super::cache::cached_parse_split(doc, true);
    let settled = super::cache::cached_parse_split(doc, false);
    assert!(!split.stable.is_empty());
    assert!(!split.tail.is_empty());
    let mut merged = Vec::new();
    merged.extend(split.stable.iter().cloned());
    merged.extend(split.tail.iter().cloned());
    assert_eq!(merged, *settled.stable);
}

#[test]
fn assistant_bold_and_headings_share_the_same_primary_ink_as_body_prose() {
    for dark in [false, true] {
        let t = crate::theme::Theme::new(dark);
        let palette = inline_palette(&t, None);
        let expected = crate::features::chat_session::ui::theme::AgentTheme::new(&t).prose_ink();
        assert_eq!(palette.text, expected, "dark={dark}");
        assert_eq!(
            palette.strong, palette.text,
            "bold and headings must use the exact same primary gray as body prose (dark={dark})"
        );

        let blocks = parse("普通正文 **加粗强调** 正文收尾");
        let Block::Paragraph { inlines, .. } = &blocks[0] else {
            panic!("paragraph")
        };
        let mut out = Flattened::default();
        flatten(
            inlines,
            true,
            palette,
            &mut out,
            (FontWeight::MEDIUM, false, false, None),
            crate::theme::sans(),
        );
        assert_eq!(out.runs.len(), 3);
        assert_eq!(out.runs[0].font.weight, FontWeight::MEDIUM);
        assert_eq!(out.runs[1].font.weight, FontWeight::SEMIBOLD);
        assert_eq!(out.runs[2].font.weight, FontWeight::MEDIUM);
        assert_eq!(
            out.runs[1].color, out.runs[0].color,
            "strong text must differ only by weight, not color (dark={dark})"
        );
        assert_eq!(out.runs[2].color, out.runs[0].color);
    }
}
