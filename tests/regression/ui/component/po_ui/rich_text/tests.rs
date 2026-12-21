use super::boundary::{CapturedBoundary, RowTextProvider, append_run_text, stitch_offscreen_span};
use core::prelude::v1::test;
use gpui::{IndentAdjustment, LineFragment, SharedString, TestAppContext, TextRun, black, font, px};
use std::rc::Rc;

/// Chinese answers wrap as Chinese text does: closing punctuation never
/// starts a line and an opening bracket never ends one
/// (`vendor/gpui-pre/PUPPYONE_PATCH.md`).
#[gpui::test]
fn chinese_punctuation_stays_off_line_edges(cx: &mut TestAppContext) {
    let text = "网关是可选服务，要单独部署。还要配好（三个变量）才能用？是的！接下来改哪个界面？";
    let closing = ['，', '。', '）', '？', '！'];
    let system = cx.text_system().clone();
    let mut wrapper = system.line_wrapper(font(crate::theme::sans()), px(14.));
    let mut wrapped = 0;
    for width in (60..420).step_by(7) {
        for boundary in wrapper.wrap_line(
            &[LineFragment::text(text)],
            px(width as f32),
            IndentAdjustment::default(),
        ) {
            wrapped += 1;
            let next = text[boundary.ix..].chars().next().unwrap();
            let previous = text[..boundary.ix].chars().next_back().unwrap();
            assert!(
                !closing.contains(&next),
                "a line starts with {next:?} at {width}px"
            );
            assert_ne!(
                previous, '（',
                "a line ends with an opening bracket at {width}px"
            );
        }
    }
    assert!(wrapped > 0, "the sentence wrapped");
}

/// Multi-run shaped rich text (`compute_wrap_boundaries`, used by chat
/// messages with inline code pills and file chips) obeys the same Chinese
/// kinsoku rules so `，` / `。` / `、` never orphan at line start.
#[gpui::test]
fn shaped_chinese_text_and_pills_keep_punctuation_off_line_edges(cx: &mut TestAppContext) {
    let closing = ['，', '。', '、', '）', '？', '！', '”'];
    let opening = ['（', '“'];
    let segments = [
        ("你把 \u{2009}", false),
        ("I", true),
        ("\u{2009} 发给朋友。它从 \u{2009}", false),
        ("A", true),
        ("\u{2009} 向右走了 \u{2009}", false),
        ("3", true),
        ("\u{2009} 步，又向右走了 \u{2009}", false),
        ("5", true),
        ("\u{2009} 步。每一轮的\u{2009}", false),
        ("a", true),
        ("\u{2009}、\u{2009}", false),
        ("b", true),
        ("\u{2009}和（“往左退 8 步”）！", false),
    ];
    let text: String = segments.iter().map(|(s, _)| *s).collect();
    let sans = font(crate::theme::sans());
    let mono = font(crate::theme::mono());
    let runs: Vec<TextRun> = segments
        .iter()
        .map(|(s, is_mono)| TextRun {
            len: s.len(),
            font: if *is_mono { mono.clone() } else { sans.clone() },
            color: black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();
    let mut wrapped = 0;
    let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
    cx.update(|window, _| {
        for width in (90..460).step_by(5) {
            let lines = window
                .text_system()
                .shape_text(
                    SharedString::from(text.clone()),
                    px(14.),
                    &runs,
                    Some(px(width as f32)),
                    None,
                )
                .expect("shape_text");
            for line in lines {
                for boundary in &line.wrap_boundaries {
                    wrapped += 1;
                    let ix = line.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix]
                        .index;
                    let after = text[ix..].trim_start_matches('\u{2009}');
                    let next = after.chars().next().unwrap();
                    let previous = text[..ix].chars().next_back().unwrap();
                    assert!(
                        !closing.contains(&next),
                        "shaped line starts with {next:?} (at byte {ix}) for width {width}px"
                    );
                    assert!(
                        !opening.contains(&previous),
                        "shaped line ends with {previous:?} (at byte {ix}) for width {width}px"
                    );
                }
            }
        }
    });
    assert!(wrapped > 0, "the rich text wrapped");
}

#[test]
fn inline_objects_map_display_bytes_back_to_whole_source_spans() {
    use super::objects::{InlineReplacement, RunText};
    let source = "中文 $x^2$ 中 $β$ tail";
    let object = |s: &str, display: &str| {
        let start = source.find(s).unwrap();
        InlineReplacement {
            range: start..start + s.len(),
            text: display.into(),
            element: None,
            center_offset: px(0.),
        }
    };
    let mut objects = [object("$x^2$", "x²"), object("$β$", "\u{2009}\u{a0}\u{a0}")];
    let text = RunText::replace(source.into(), &mut objects);
    let [first, second] = objects.map(|o| o.range);
    assert_eq!(text.copy(first.start + 1..first.start + 1), "");
    assert_eq!(text.copy(first.start + 1..first.end), "$x^2$");
    assert_eq!(
        text.source_end(first.start + 1),
        text.source_offset(first.end)
    );
    assert_eq!(text.copy(first.end..second.start), " 中 ");
    assert_eq!(text.copy(second.start..second.start + 3), "$β$");
    assert_eq!(text.copy(second.end..text.len()), " tail");
    assert_eq!(text.copy(0..text.len()), source);
    for i in [
        0,
        first.start,
        first.end,
        second.start,
        second.end,
        text.len(),
    ] {
        assert_eq!(text.display_offset(text.source_offset(i)), i);
    }
}

#[test]
fn offscreen_span_stitching_handles_same_row_and_multi_row_ranges() {
    let start_same = CapturedBoundary {
        endpoint: None,
        row_index: 1,
        row_text: "alpha beta gamma".into(),
        prefix_end: 6,
        suffix_start: 6,
    };
    let end_same = CapturedBoundary {
        endpoint: None,
        row_index: 1,
        row_text: "alpha beta gamma".into(),
        prefix_end: 10,
        suffix_start: 10,
    };
    assert_eq!(stitch_offscreen_span(&start_same, &end_same, None), "beta");

    let end_later = CapturedBoundary {
        endpoint: None,
        row_index: 3,
        row_text: "delta epsilon".into(),
        prefix_end: 5,
        suffix_start: 5,
    };
    let provider: RowTextProvider = Rc::new(|ix| match ix {
        2 => Some("middle row".into()),
        _ => None,
    });
    assert_eq!(
        stitch_offscreen_span(&start_same, &end_later, Some(&provider)),
        "beta gamma\n\nmiddle row\n\ndelta"
    );
}

#[test]
fn append_run_text_omits_leading_and_empty_separators() {
    let mut buf = String::new();
    append_run_text(&mut buf, "first", "\n");
    append_run_text(&mut buf, "", "\n");
    append_run_text(&mut buf, "second", "\t");
    append_run_text(&mut buf, "third", "");
    assert_eq!(buf, "first\tsecondthird");
}

/// A code pill that begins a wrapped line is drawn on that line only: GPUI
/// places its start index at the end of the line above, which used to draw a
/// stray bar from there to the paragraph's right edge.
#[test]
fn a_span_starting_a_wrapped_line_draws_only_on_that_line() {
    use super::geometry::fragments_by_line;
    use gpui::{Pixels, point};
    // "and keep \u{2009}timeout()\u{2009} next", wrapped after "keep ": the
    // break falls on the pill's leading thin space at byte 9.
    let text = "and keep \u{2009}timeout()\u{2009} next";
    let pill = 9..text.find(" next").unwrap();
    let wrap = 9;
    let line = px(20.);
    // 8px per character; the second line starts again at x = 0.
    let position = |ix: usize| -> Option<gpui::Point<Pixels>> {
        let chars = text[..ix].chars().count() as f32;
        let at_wrap = text[..wrap].chars().count() as f32;
        Some(if ix <= wrap {
            point(px(chars * 8.), px(0.))
        } else {
            point(px((chars - at_wrap) * 8.), line)
        })
    };
    let pieces = fragments_by_line(text, pill.clone(), px(0.), position);
    let width = (text[pill].chars().count() as f32) * 8.;
    assert_eq!(pieces, vec![(px(0.), line, px(width))]);
}

/// A span that really wraps ends its first piece where its line's text ends,
/// and a piece holding only its padding spaces is not drawn.
#[test]
fn a_wrapped_span_ends_at_its_lines_text_and_drops_bare_padding() {
    use super::geometry::fragments_by_line;
    use gpui::{Pixels, point};
    // "x \u{2009}abc(def)\u{2009} y", wrapped before "(" at byte 7 and again
    // before the trailing thin space.
    let text = "x \u{2009}abc(def)\u{2009} y";
    let span = 2..text.find(" y").unwrap();
    let first_wrap = text.find('(').unwrap();
    let second_wrap = text.find(')').unwrap() + 1;
    let line = px(20.);
    let x_of = |from: usize, ix: usize| (text[from..ix].chars().count() as f32) * 8.;
    let position = |ix: usize| -> Option<gpui::Point<Pixels>> {
        Some(if ix <= first_wrap {
            point(px(x_of(0, ix)), px(0.))
        } else if ix <= second_wrap {
            point(px(x_of(first_wrap, ix)), line)
        } else {
            point(px(x_of(second_wrap, ix)), line * 2.)
        })
    };
    let pieces = fragments_by_line(text, span, px(0.), position);
    assert_eq!(
        pieces,
        vec![
            (px(x_of(0, 2)), px(0.), px(x_of(0, first_wrap))),
            (px(0.), line, px(x_of(first_wrap, second_wrap))),
        ],
        "the first piece stops at 'abc', not the right edge; the lone thin space after the wrap is not drawn"
    );
}

/// A reference chip wraps whole: the line wrapper may break before its
/// leading thin space, never between its icon slot and its label.
#[gpui::test]
fn a_reference_chip_never_breaks_between_its_icon_slot_and_label(cx: &mut TestAppContext) {
    let chip = format!("{}client.ts\u{2009}\u{2009}", super::INLINE_CHIP_LEAD);
    let text =
        format!("The report lives in its folder, the helper in {chip}, and the config next to it.");
    let start = text.find(super::INLINE_CHIP_LEAD).unwrap();
    let label_end = text.find("client.ts").unwrap() + "client.ts".len();
    let system = cx.text_system().clone();
    let mut wrapper = system.line_wrapper(font(crate::theme::sans()), px(14.));
    let mut wrapped = 0;
    // Every line at least as wide as the chip; a narrower one must cut it.
    for width in (170..700).step_by(3) {
        for boundary in wrapper.wrap_line(
            &[LineFragment::text(&text)],
            px(width as f32),
            IndentAdjustment::default(),
        ) {
            wrapped += 1;
            assert!(
                boundary.ix <= start || boundary.ix >= label_end,
                "a line breaks inside the chip at byte {} ({width}px)",
                boundary.ix
            );
        }
    }
    assert!(wrapped > 0, "the sentence wrapped");
    assert_eq!(
        super::strip_inline_spacers(&text),
        "The report lives in its folder, the helper in client.ts, and the config next to it."
    );
    // A selection starting inside the icon slot copies just the label.
    let inside_slot = start + super::INLINE_CHIP_LEAD.char_indices().nth(3).unwrap().0;
    let partial = &text[inside_slot..label_end];
    assert_eq!(super::strip_inline_spacers(partial), "client.ts");
}

#[test]
fn cached_reflow_preserves_inline_fonts() {
    use super::{
        DocumentSelection, RichText, reset_text_layout_cache_stats, text_layout_cache_stats,
    };
    use gpui::{prelude::*, *};

    struct Paragraph(DocumentSelection);
    const INK: Hsla = hsla(0.1, 0.02, 0.16, 0.86);
    const LEAD: &str = "“反乌托邦”的英文是 ";
    const STRONG: &str = "dystopia";
    const NEXT: &str = "，例如 ";
    const EMPHASIS: &str = "dystopian novel";

    impl Render for Paragraph {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let body = font("Arial");
            let runs = [
                (LEAD, body.clone()),
                (STRONG, body.clone().bold()),
                (NEXT, body.clone()),
                (EMPHASIS, body.italic()),
            ]
            .map(|(s, font)| TextRun {
                font,
                color: INK,
                ..TextStyle::default().to_run(s.len())
            });
            // The column width hint can stay the same while the available
            // width inside the column changes (e.g. an inset or a resize).
            let paragraph = RichText::with_shared_runs(
                "reflow-paragraph",
                [LEAD, STRONG, NEXT, EMPHASIS].concat().into(),
                Vec::from(runs).into(),
                1,
                TextStyleRefinement::default(),
            )
            .cache_width(600.)
            .with_host(self.0.clone(), 0);
            let row = self.0.wrap_row(0, paragraph.into_any_element());
            self.0.host(
                "reflow-host",
                || px(0.),
                div().size_full().child(row).into_any_element(),
            )
        }
    }

    // The default test backend flattens all fonts into a single synthetic
    // glyph run. Use Core Text on macOS to check the actual shaped faces.
    #[cfg(target_os = "macos")]
    let mut app = TestAppContext::build_with_text_system(
        TestDispatcher::new(0),
        None,
        std::sync::Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    #[cfg(not(target_os = "macos"))]
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    app.update(gpui_kit::init);
    let (view, cx) = app.add_window_view(|_, cx| {
        Paragraph(DocumentSelection::new(
            cx.weak_entity(),
            cx.focus_handle(),
            cx,
        ))
    });
    let selection = view.read_with(cx, |v, _| v.0.clone());
    reset_text_layout_cache_stats();
    for width in [600., 180., 390., 160., 600.] {
        cx.update(|window, cx| {
            window.resize(size(px(width), px(400.)));
            window.bounds_changed(cx);
            window.draw(cx).clear(cx);
            let frame = selection.frame.borrow();
            let layout = &frame.runs[0].layout;
            let decorations = layout.decoration_runs();
            assert!(!decorations.is_empty());
            assert!(
                decorations.iter().all(|run| run.color == INK),
                "lost prose ink at {width}px"
            );
            let line = &layout.line_layouts()[0];
            #[cfg(target_os = "macos")]
            for (offset, face) in [
                (LEAD.len(), font("Arial").bold()),
                (
                    LEAD.len() + STRONG.len() + NEXT.len(),
                    font("Arial").italic(),
                ),
            ] {
                assert_eq!(
                    line.unwrapped_layout.font_id_for_index(offset),
                    Some(window.text_system().resolve_font(&face)),
                    "lost inline style at {offset} after resizing to {width}px"
                );
            }
            if width == 600. || width <= 180. {
                assert_eq!(line.wrap_boundaries.is_empty(), width == 600.);
            }
        });
    }
    assert!(text_layout_cache_stats().0 >= 4);
    app.quit();
}
