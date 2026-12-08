//! T3 style contracts: rich-block state rings outside rhythm gaps, table outer
//! frame stability on hover/cell focus, document-level vertical + horizontal
//! scrolling for code blocks, uniform code editable/highlighted glyph metrics,
//! theme-adaptive syntax colors, metadata-free code panels, HTML source toggle
//! reveal & clickability policy, prose divider vs shared table tokens, shared
//! Markdown/CSV structure controls, and drag grip hit-target sizing
//! (`markdownEditorLayout.test.ts` #16, #17, #19–#24, #26–#27).
use super::{ALL_SCALES, ALL_THEMES, all_variants, displayed, settle};
use crate::{
    file_bench::{
        engines::table::{
            controls::{
                PLUS_HORIZONTAL_STROKE, PLUS_VERTICAL_STROKE, RAIL, grip_size, grip_visual_size,
            },
            operation::Axis,
            style::EditableTableStyle,
        },
        engines::text::selection::Selection,
        engines::view::extension::config_transaction,
        registry::DocumentAssets,
        tokens::Tokens,
        viewers::markdown::{
            MarkdownExtension, SetAssets, SetDialect,
            features::{code_block::highlight, mermaid},
            shared::widgets::source_toggle::toggle_left,
            style::MarkdownTheme,
            tests::{setup, setup_with_focus},
        },
    },
    formats::markdown::MarkdownDialect,
    render_service::{self, Rendered},
    typography::Scale,
};
use gpui::{
    Bounds, Modifiers, Pixels, RenderImage, TestAppContext, VisualTestContext, point, px, size,
};
use image::{Frame as ImageFrame, RgbaImage};
use std::{path::Path, sync::Arc};

/// `markdownEditorLayout.test.ts` #16: `paints state on the inner surface so
/// wrapper spacing stays outside the ring`. `BlockStyle` defines a `2px` ring
/// with distinct non-transparent hover and selected colors, and selecting any
/// rich block (code, Mermaid, HTML, MDX Tabs, image) paints on the inner surface
/// without changing the block's outer margins or total height.
#[gpui::test]
fn t3_16_rich_block_state_ring_paints_on_inner_surface_outside_rhythm_gaps(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    for (dark, scale, theme) in all_variants() {
        assert_eq!(
            theme.block.ring_width, 2.0,
            "rich block ring width must be 2px"
        );
        assert!(theme.block.hover_ring.a > 0.0, "hover ring must be visible");
        assert!(
            theme.block.selected_ring.a > 0.0,
            "selected ring must be visible"
        );
        assert_ne!(
            theme.block.hover_ring, theme.block.selected_ring,
            "hover and selected rings must be visually distinct (dark={dark}, scale={scale:?})"
        );
        assert!(
            theme.code_block.gap_before + theme.code_block.gap_after > 0.0,
            "positive control: code block must carry outer rhythm spacing"
        );
    }

    // Seed Mermaid and Image assets so all 5 rich block widgets render in ready state.
    let mmd_src = "graph TD; T3RingA-->T3RingB";
    let rgba = RgbaImage::from_pixel(120, 60, image::Rgba([40, 120, 210, 255]));
    let mmd_req = mermaid::widget::request_for_tests(mmd_src, true, Scale::Medium, 1.0);
    render_service::seed_ready_for_tests(
        &mmd_req,
        Rendered {
            image: Arc::new(RenderImage::new(vec![ImageFrame::new(rgba.clone())])),
            width: 240.,
            height: 120.,
            baseline: 0.,
        },
    );
    let mut png = Vec::new();
    rgba.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let png_arc = Arc::new(png);

    let cases: [(&str, String, bool); 5] = [
        (
            "code",
            "Before\n\n```rust\nlet x = 1;\n```\n\nAfter\n".into(),
            false,
        ),
        (
            "mermaid",
            format!("Before\n\n```mermaid\n{mmd_src}\n```\n\nAfter\n"),
            false,
        ),
        (
            "html",
            "Before\n\n<div><p>HTML block</p></div>\n\nAfter\n".into(),
            false,
        ),
        (
            "tabs",
            "Before\n\n<Tabs><Tab label=\"One\">Body</Tab></Tabs>\n\nAfter\n".into(),
            true,
        ),
        (
            "image",
            "Before\n\n![pic](ring.png)\n\nAfter\n".into(),
            false,
        ),
    ];

    for (kind, doc, is_mdx) in cases {
        let (view, visual) = setup_with_focus(cx, &doc, false);
        visual.simulate_resize(size(px(1000.), px(700.)));
        if is_mdx {
            view.update(visual, |v, cx| {
                v.dispatch(
                    config_transaction(SetDialect(MarkdownDialect::OpenKnowledgeMdx)),
                    cx,
                );
            });
        }
        if kind == "image" {
            let bytes = png_arc.clone();
            let assets = DocumentAssets {
                workspace: "memory://t3-16-ring".into(),
                document: "doc.md".into(),
                read: Arc::new(move |rel: &Path| {
                    (rel == Path::new("ring.png")).then(|| (*bytes).clone())
                }),
            };
            view.update(visual, |v, cx| {
                v.dispatch(config_transaction(SetAssets(Some(assets))), cx);
            });
            for _ in 0..6 {
                settle(&view, visual);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        } else {
            settle(&view, visual);
        }

        let block_bounds = |v: &crate::file_bench::engines::view::EditorView| {
            v.layout()
                .unwrap()
                .blocks
                .iter()
                .find(|b| b.source.start >= "Before\n\n".len() && b.source.start < doc.len() - 6)
                .unwrap_or_else(|| panic!("{kind}: rich block not found"))
                .bounds
        };

        let resting = view.read_with(visual, |v, _| block_bounds(v));

        // Select across the whole document (activating selected ring on the rich block).
        view.update(visual, |v, cx| {
            v.set_selection(Selection::range(0, doc.len()), cx);
        });
        settle(&view, visual);
        let selected = view.read_with(visual, |v, _| block_bounds(v));

        assert!(
            (f32::from(selected.origin.y) - f32::from(resting.origin.y)).abs() <= 0.5
                && (f32::from(selected.size.height) - f32::from(resting.size.height)).abs() <= 0.5
                && (f32::from(selected.size.width) - f32::from(resting.size.width)).abs() <= 0.5,
            "{kind}: selecting rich block must not change outer margins or total height ({resting:?} -> {selected:?})"
        );
    }

    // Code block height strictly keeps `gap_before + gap_after` outside inner panel.
    let code_doc = "```rust\nlet x = 1;\n```\n";
    let (view, visual) = setup_with_focus(cx, code_doc, false);
    visual.simulate_resize(size(px(1000.), px(700.)));
    settle(&view, visual);
    let theme = MarkdownTheme::resolve(true, Scale::Medium);
    let block_h = view.read_with(visual, |v, _| {
        f32::from(v.layout().unwrap().blocks[0].bounds.size.height)
    });
    let expected_panel_h = (theme.code_block.padding.top
        + theme.code_block.line_height
        + theme.code_block.padding.bottom)
        .max(44.0);
    let expected_total_h =
        theme.code_block.gap_before + expected_panel_h + theme.code_block.gap_after;
    assert!(
        (block_h - expected_total_h).abs() <= 1.0,
        "code block outer height ({block_h}) must keep gap_before+gap_after outside inner panel ({expected_total_h})"
    );
}

/// `markdownEditorLayout.test.ts` #17: `keeps the outer table frame unchanged on
/// hover and cell focus`. Hovering the table or focusing a cell leaves both the
/// outer frame dimensions and resting border state unchanged; only whole-block
/// document selection switches the outer frame to `document_selection`.
#[gpui::test]
fn t3_17_table_outer_frame_unchanged_on_hover_and_cell_focus(cx: &mut TestAppContext) {
    for (dark, scale, theme) in all_variants() {
        assert_ne!(
            theme.table.border, theme.table.document_selection,
            "positive control: document selection frame must differ from resting table border (dark={dark}, scale={scale:?})"
        );
    }

    let doc = "Before\n\n| Name | Value |\n| --- | --- |\n| Alpha | 100 |\n\nAfter\n";
    let (view, visual) = setup(cx, doc);
    visual.simulate_resize(size(px(1000.), px(700.)));
    settle(&view, visual);

    let table_start = doc.find("| Name").unwrap();
    let table_bounds = |v: &crate::file_bench::engines::view::EditorView| {
        v.layout()
            .unwrap()
            .blocks
            .iter()
            .find(|b| b.source.start == table_start)
            .expect("table block")
            .bounds
    };

    let resting_bounds = view.read_with(visual, |v, _| table_bounds(v));
    assert!(
        visual.debug_bounds("md-table-frame:resting").is_some(),
        "table starts with resting border state"
    );

    // Hover over the table: outer frame size and resting state remain unchanged.
    visual.simulate_mouse_move(resting_bounds.center(), None, Modifiers::none());
    settle(&view, visual);
    let hovered_bounds = view.read_with(visual, |v, _| table_bounds(v));
    assert!(
        visual.debug_bounds("md-table-frame:resting").is_some()
            && visual.debug_bounds("md-table-frame:selected").is_none(),
        "hovering table must keep outer frame border unchanged"
    );
    assert!(
        (f32::from(hovered_bounds.size.width) - f32::from(resting_bounds.size.width)).abs() <= 0.5
            && (f32::from(hovered_bounds.size.height) - f32::from(resting_bounds.size.height))
                .abs()
                <= 0.5,
        "hovering table must not resize outer frame"
    );

    // Focus a cell inside the table: outer frame size and resting border stay identical.
    let cell_offset = doc.find("Alpha").unwrap() + 2;
    view.update(visual, |v, cx| {
        v.set_selection(Selection::cursor(cell_offset), cx);
    });
    settle(&view, visual);
    let focused_bounds = view.read_with(visual, |v, _| table_bounds(v));
    assert!(
        visual.debug_bounds("md-table-frame:resting").is_some()
            && visual.debug_bounds("md-table-frame:selected").is_none(),
        "focusing a table cell must keep outer frame border unchanged"
    );
    assert!(
        (f32::from(focused_bounds.size.width) - f32::from(resting_bounds.size.width)).abs() <= 0.5
            && (f32::from(focused_bounds.size.height) - f32::from(resting_bounds.size.height))
                .abs()
                <= 0.5,
        "cell focus must not resize outer table frame ({:?} -> {:?})",
        resting_bounds.size,
        focused_bounds.size
    );

    // Positive control: selecting across the whole table activates the document-selection frame.
    view.update(visual, |v, cx| {
        v.set_selection(Selection::range(0, doc.len()), cx);
    });
    settle(&view, visual);
    assert!(
        visual.debug_bounds("md-table-frame:selected").is_some(),
        "positive control: whole-table selection must switch outer frame to document selection color"
    );
}

/// `markdownEditorLayout.test.ts` #19: `keeps vertical scrolling at the document
/// level for code blocks`. A 40-line code block expands vertically to contain all
/// 40 lines without an inner vertical scrollbar, while a long single line creates
/// horizontal scroll overflow (`md-code-scroll-content` wider than `md-code-scroll`).
#[gpui::test]
fn t3_19_code_block_scrolls_horizontally_while_growing_vertically_with_document(
    cx: &mut TestAppContext,
) {
    let lines: String = (0..40)
        .map(|i| format!("let line_{i:02}: usize = {i};\n"))
        .collect();
    let doc = format!("```rust\n{lines}```\n");
    let (view, visual) = setup_with_focus(cx, &doc, false);
    visual.simulate_resize(size(px(1000.), px(700.)));
    for dark in ALL_THEMES {
        for scale in ALL_SCALES {
            view.update(visual, |v, cx| v.set_appearance(dark, scale, cx));
            settle(&view, visual);
            let theme = MarkdownTheme::resolve(dark, scale);
            let block_h = view.read_with(visual, |v, _| {
                f32::from(v.layout().unwrap().blocks[0].bounds.size.height)
            });
            let min_expected = 40.0 * theme.code_block.line_height
                + theme.code_block.padding.top
                + theme.code_block.padding.bottom
                + theme.code_block.gap_before
                + theme.code_block.gap_after;
            assert!(
                block_h >= min_expected - 2.0,
                "40-line code block must expand to full document height >= {min_expected}px (dark={dark}, scale={scale:?}, got {block_h}px)"
            );
            let scroll = visual
                .debug_bounds("md-code-scroll")
                .expect("code scroll viewport");
            let content = visual
                .debug_bounds("md-code-scroll-content")
                .expect("code scroll content");
            assert!(
                (f32::from(content.size.height) - f32::from(scroll.size.height)).abs() <= 1.0,
                "code block must have no inner vertical scroll overflow"
            );
        }
    }

    // Horizontal overflow check: a long 220-char line overflows the horizontal scrollport.
    let long_line = "const very_long_identifier_segment = ".to_owned() + &"x".repeat(220) + ";";
    let wide_doc = format!("```ts\n{long_line}\n```\n");
    let (wide_view, visual) = setup_with_focus(cx, &wide_doc, false);
    visual.simulate_resize(size(px(1000.), px(700.)));
    settle(&wide_view, visual);
    let scroll = visual
        .debug_bounds("md-code-scroll")
        .expect("wide code scroll viewport");
    let content = visual
        .debug_bounds("md-code-scroll-content")
        .expect("wide code scroll content");
    assert!(
        f32::from(content.size.width) > f32::from(scroll.size.width) + 200.0,
        "long code line must produce horizontal scrollable content ({:?} > {:?})",
        content.size.width,
        scroll.size.width
    );
}

/// Regression test for strict axis-locked horizontal scrolling and exact height
/// estimation on tall & wide fenced code blocks in File Preview:
/// 1. Pure vertical wheel over a wide code block scrolls ONLY the document
///    (0px horizontal code drift).
/// 2. A trackpad vertical swipe started on prose above the code block stays
///    vertically latched even when sloppy diagonal/tail momentum enters the
///    code block mid-gesture.
/// 3. Intentional horizontal swipe and `Shift + Wheel` pan ONLY the code block
///    horizontally (`overscroll-behavior-x: contain`, 0px vertical document shift).
/// 4. Scrolling UP from the bottom of a long document into a 50-line code block
///    incurs 0px height-estimate jump (`estimate_height` matches rendered height).
#[gpui::test]
fn t3_19b_code_block_vertical_scroll_and_momentum_never_drift_horizontally(
    cx: &mut TestAppContext,
) {
    use gpui::{Modifiers, ScrollDelta, ScrollWheelEvent, TouchPhase, point};
    let lead_paras: String = (0..6)
        .map(|i| format!("Lead paragraph {i} before the code block.\n\n"))
        .collect();
    let long_line = "const wide_payload_identifier = ".to_owned() + &"x".repeat(220) + ";";
    let mut code_body = format!("{long_line}\n");
    for i in 1..50 {
        code_body.push_str(&format!("let row_{i:02}: usize = {i};\n"));
    }
    let tail_paras: String = (0..18)
        .map(|i| format!("Tail paragraph {i} after the code block.\n\n"))
        .collect();
    let doc = format!("{lead_paras}```rust\n{code_body}```\n\n{tail_paras}");

    let (view, visual) = setup_with_focus(cx, &doc, false);
    visual.simulate_resize(size(px(900.), px(520.)));
    settle(&view, visual);

    let visible_over_code = |visual: &mut gpui::VisualTestContext| {
        let b = visual
            .debug_bounds("md-code-scroll")
            .expect("code scroll viewport");
        let top = f32::from(b.top()).max(24.0);
        let bottom = f32::from(b.bottom()).min(496.0);
        assert!(
            bottom > top,
            "code block must intersect the 520px viewport: {b:?}"
        );
        point(b.center().x, px((top + bottom) * 0.5))
    };
    let content_x = |visual: &mut gpui::VisualTestContext| {
        visual
            .debug_bounds("md-code-scroll-content")
            .expect("code scroll content")
            .origin
            .x
    };
    let doc_scroll_y = |visual: &mut gpui::VisualTestContext| {
        view.read_with(visual, |v, _| f32::from(v.layout().unwrap().scroll))
    };
    let initial_x = content_x(visual);
    let over_code = visible_over_code(visual);

    // 1. Pure vertical wheel over the wide code block: document scrolls down,
    //    code block horizontal origin does NOT budge by even 0.1px.
    visual.simulate_event(ScrollWheelEvent {
        position: over_code,
        delta: ScrollDelta::Pixels(point(px(0.), px(-90.))),
        ..Default::default()
    });
    settle(&view, visual);
    assert!(
        doc_scroll_y(visual) > 50.0,
        "vertical wheel over code block must scroll document vertically"
    );
    assert_eq!(
        content_x(visual),
        initial_x,
        "vertical wheel over wide code block must NEVER shift code horizontally"
    );

    // 2. Trackpad vertical gesture started above the code block, then entering
    //    the code block mid-gesture with slight horizontal drift and tail wobble:
    //    document's Capture-phase latch keeps code horizontal offset at 0.
    let over_code = visible_over_code(visual);
    let above_code = point(over_code.x, px(12.));
    visual.simulate_event(ScrollWheelEvent {
        position: above_code,
        delta: ScrollDelta::Pixels(point(px(0.), px(-24.))),
        touch_phase: TouchPhase::Started,
        ..Default::default()
    });
    visual.simulate_event(ScrollWheelEvent {
        position: over_code,
        delta: ScrollDelta::Pixels(point(px(4.), px(-28.))),
        touch_phase: TouchPhase::Moved,
        ..Default::default()
    });
    visual.simulate_event(ScrollWheelEvent {
        position: over_code,
        delta: ScrollDelta::Pixels(point(px(-2.5), px(-1.0))),
        touch_phase: TouchPhase::Moved,
        ..Default::default()
    });
    visual.simulate_event(ScrollWheelEvent {
        position: over_code,
        delta: ScrollDelta::Pixels(point(px(0.), px(0.))),
        touch_phase: TouchPhase::Ended,
        ..Default::default()
    });
    settle(&view, visual);
    assert_eq!(
        content_x(visual),
        initial_x,
        "mid-gesture vertical momentum entering code block must keep horizontal offset locked at 0"
    );

    // 3. Intentional horizontal swipe and Shift + vertical wheel over the wide
    //    code block pan ONLY the code block sideways without moving document `scroll_y`.
    let y_before_horiz = doc_scroll_y(visual);
    let over_code_now = visible_over_code(visual);
    visual.simulate_event(ScrollWheelEvent {
        position: over_code_now,
        delta: ScrollDelta::Pixels(point(px(-90.), px(-3.))),
        touch_phase: TouchPhase::Started,
        ..Default::default()
    });
    visual.simulate_event(ScrollWheelEvent {
        position: over_code_now,
        delta: ScrollDelta::Pixels(point(px(0.), px(0.))),
        touch_phase: TouchPhase::Ended,
        ..Default::default()
    });
    settle(&view, visual);
    let x_after_swipe = content_x(visual);
    assert!(
        (f32::from(initial_x - x_after_swipe) - 90.0).abs() <= 1.0,
        "intentional horizontal swipe should pan code block ~90px (initial={initial_x:?}, after={x_after_swipe:?})"
    );
    assert!(
        (doc_scroll_y(visual) - y_before_horiz).abs() <= 0.5,
        "horizontal pan inside code block must not move document vertically"
    );

    visual.simulate_event(ScrollWheelEvent {
        position: over_code_now,
        delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
        modifiers: Modifiers {
            shift: true,
            ..Default::default()
        },
        ..Default::default()
    });
    settle(&view, visual);
    let x_after_shift = content_x(visual);
    assert!(
        (f32::from(initial_x - x_after_shift) - 150.0).abs() <= 1.0,
        "Shift + vertical wheel should pan code block horizontally to ~150px (after={x_after_shift:?})"
    );
    assert!(
        (doc_scroll_y(visual) - y_before_horiz).abs() <= 0.5,
        "Shift + vertical wheel over wide code block must not scroll document vertically"
    );

    // 4. Exact `estimate_height`: CodeBlockWidget's estimated height matches its
    //    laid-out height to within 0.5px so scrolling UP into a tall block never jumps.
    let (block_h, estimated_h) = view.read_with(visual, |v, _| {
        let layout = v.layout().unwrap();
        let code_geo = layout
            .blocks
            .iter()
            .find(|b| f32::from(b.bounds.size.height) > 800.0)
            .expect("50-line code block geometry");
        let theme = MarkdownTheme::resolve(false, Scale::default());
        let p = theme.code_block.padding;
        let expected = crate::file_bench::viewers::markdown::features::code_block::layout::heights(
            p.top,
            p.bottom,
            50.0 * theme.code_block.line_height,
            theme.code_block.gap_before,
            theme.code_block.gap_after,
        )
        .1;
        (f32::from(code_geo.bounds.size.height), expected)
    });
    assert!(
        (block_h - estimated_h).abs() <= 0.5,
        "50-line code block height must match exact estimate (rendered={block_h}, estimated={estimated_h})"
    );
}

/// `markdownEditorLayout.test.ts` #20: `keeps editable and highlighted code glyph
/// metrics identical`. `CodeBlockWidget` shapes one editable text leaf with
/// `CodeBlockStyle::text()` and applies syntax highlighting strictly via color
/// overrides—never altering font weight or italic style that would shift glyph metrics.
#[test]
fn t3_20_code_block_editable_and_highlighted_glyph_metrics_identical() {
    let sample = "// comment\nconst answer: number = 42;\nfunction greet(name: string) { return `hi ${name}`; }\n";
    for (dark, scale, theme) in all_variants() {
        let code_text = theme.code_block.text();
        assert!(code_text.mono, "code block must use monospace font");
        assert!(!code_text.italic, "base code style must not be italic");
        assert_eq!(code_text.size, theme.code_block.size);
        assert_eq!(code_text.weight, theme.code_block.weight);
        assert_eq!(code_text.line_height_px(), theme.code_block.line_height);

        let spans = highlight::highlight(sample, "ts", &theme.code_block.syntax);
        assert!(
            !spans.is_empty(),
            "positive control: TypeScript snippet must emit syntax highlight spans"
        );
        for (range, style) in spans.iter() {
            assert!(
                style.font_weight.is_none(),
                "highlight span {:?} must not override font_weight (dark={dark}, scale={scale:?})",
                &sample[range.clone()]
            );
            assert!(
                style.font_style.is_none(),
                "highlight span {:?} must not override font_style (dark={dark}, scale={scale:?})",
                &sample[range.clone()]
            );
        }
    }
}

/// `markdownEditorLayout.test.ts` #21: `maps Markdown code tokens through
/// theme-adaptive semantic colors`. All 10 semantic syntax token roles resolve to
/// opaque theme tokens, adapt between Light and Dark themes, and never alter weight.
#[test]
fn t3_21_code_block_tokens_use_theme_adaptive_semantic_colors() {
    for scale in ALL_SCALES {
        let light = MarkdownTheme::resolve(false, scale).code_block.syntax;
        let dark = MarkdownTheme::resolve(true, scale).code_block.syntax;
        let pairs = [
            ("comment", light.comment, dark.comment),
            ("keyword", light.keyword, dark.keyword),
            ("string", light.string, dark.string),
            ("constant", light.constant, dark.constant),
            ("special", light.special, dark.special),
            ("type_name", light.type_name, dark.type_name),
            ("function", light.function, dark.function),
            ("property", light.property, dark.property),
            ("operator", light.operator, dark.operator),
            ("meta", light.meta, dark.meta),
        ];
        let mut adapted_count = 0usize;
        for (name, l, d) in pairs {
            assert!(
                l.a > 0.0 && d.a > 0.0,
                "token {name} must be visible in light & dark"
            );
            if l != d {
                adapted_count += 1;
            }
        }
        assert!(
            adapted_count >= 8,
            "code syntax palette must adapt between Light and Dark themes (only {adapted_count}/10 differed for {scale:?})"
        );
    }
}

/// `markdownEditorLayout.test.ts` #22: `keeps code panels free of language
/// metadata and its reserved row`. A fenced block with language info (`rust`)
/// renders no header label text and reserves zero extra vertical header row.
#[gpui::test]
fn t3_22_code_panels_omit_language_metadata_and_reserved_header_row(cx: &mut TestAppContext) {
    let doc = "```rust\nlet v = 1;\n```\n";
    let (view, visual) = setup_with_focus(cx, doc, false);
    visual.simulate_resize(size(px(1000.), px(700.)));
    for dark in ALL_THEMES {
        for scale in ALL_SCALES {
            view.update(visual, |v, cx| v.set_appearance(dark, scale, cx));
            settle(&view, visual);
            let shown = displayed(&view, visual);
            assert!(
                shown.contains("let v = 1;") && !shown.contains("rust"),
                "code panel must render code body without a language header row (dark={dark}, scale={scale:?}): {shown:?}"
            );
            let theme = MarkdownTheme::resolve(dark, scale);
            let block_h = view.read_with(visual, |v, _| {
                f32::from(v.layout().unwrap().blocks[0].bounds.size.height)
            });
            let panel_h = (theme.code_block.padding.top
                + theme.code_block.line_height
                + theme.code_block.padding.bottom)
                .max(44.0);
            let expected = theme.code_block.gap_before + panel_h + theme.code_block.gap_after;
            assert!(
                (block_h - expected).abs() <= 1.0,
                "code panel height ({block_h}) must not reserve a metadata row (expected {expected})"
            );
        }
    }
}

/// `markdownEditorLayout.test.ts` #23: `reveals the HTML source control only for
/// hover, keyboard focus, or selection`. At rest, the `26x24` HTML source toggle
/// is invisible (`hidden`) and ignores clicks; hovering the HTML block or
/// selecting across it reveals the control (`visible`) and enables clicking it
/// to enter source view.
#[gpui::test]
fn t3_23_html_source_toggle_hidden_unclickable_at_rest_and_revealed_on_hover_or_selection(
    cx: &mut TestAppContext,
) {
    assert_eq!(toggle_left(724.0), 724.0 - 32.0);
    assert_eq!(toggle_left(20.0), 0.0);

    let doc = "Before\n\n<div>\n<p>HTML body</p>\n</div>\n\nAfter\n";
    let (view, visual) = setup_with_focus(cx, doc, false);
    visual.simulate_resize(size(px(1000.), px(700.)));
    settle(&view, visual);

    let toggle = visual
        .debug_bounds("md-html-widget")
        .expect("HTML block must mount its source toggle slot");
    assert!(
        (f32::from(toggle.size.width) - 26.0).abs() <= 0.5
            && (f32::from(toggle.size.height) - 24.0).abs() <= 0.5,
        "HTML source toggle must be 26x24 (got {:?})",
        toggle.size
    );
    let html_start = doc.find("<div>").unwrap();
    let html_block = view.read_with(visual, |v, _| {
        v.layout()
            .unwrap()
            .blocks
            .iter()
            .find(|b| b.source.start == html_start)
            .expect("html block")
            .bounds
    });
    assert!(
        (f32::from(html_block.right() - toggle.right()) - 6.0).abs() <= 1.0
            && (f32::from(toggle.top() - html_block.top()) - 6.0).abs() <= 1.0,
        "source toggle must sit 6px inside top-right corner of HTML block"
    );

    // At rest: hidden and unclickable.
    assert!(
        visual
            .debug_bounds("md-html-widget-toggle:hidden")
            .is_some()
            && visual
                .debug_bounds("md-html-widget-toggle:visible")
                .is_none(),
        "HTML source toggle must be hidden at rest"
    );
    visual.simulate_click(toggle.center(), Modifiers::none());
    settle(&view, visual);
    view.read_with(visual, |v, _| {
        assert_eq!(
            v.extension::<MarkdownExtension>()
                .unwrap()
                .preview
                .revealed_source,
            None,
            "clicking hidden HTML source toggle at rest must not reveal source"
        );
    });

    // Move pointer away and return caret outside HTML block so hover, focus_within,
    // and selection are all false before testing individual reveal triggers.
    view.update(visual, |v, cx| {
        v.set_selection(Selection::cursor(0), cx);
    });
    visual.simulate_mouse_move(gpui::point(px(2.), px(2.)), None, Modifiers::none());
    settle(&view, visual);
    assert!(
        visual
            .debug_bounds("md-html-widget-toggle:hidden")
            .is_some(),
        "moving pointer and caret outside HTML block leaves toggle hidden"
    );

    // Positive control 1: selecting across the HTML block reveals the toggle without hover.
    view.update(visual, |v, cx| {
        v.set_selection(Selection::range(0, doc.len()), cx);
    });
    settle(&view, visual);
    assert!(
        visual
            .debug_bounds("md-html-widget-toggle:visible")
            .is_some(),
        "positive control: selecting across HTML block must reveal source toggle"
    );

    // Collapse selection back outside the HTML block -> hidden again.
    view.update(visual, |v, cx| {
        v.set_selection(Selection::cursor(0), cx);
    });
    settle(&view, visual);
    assert!(
        visual
            .debug_bounds("md-html-widget-toggle:hidden")
            .is_some(),
        "clearing selection returns source toggle to hidden state"
    );

    // Positive control 2: hovering the HTML block reveals the toggle and makes it clickable.
    visual.simulate_mouse_move(toggle.center(), None, Modifiers::none());
    settle(&view, visual);
    assert!(
        visual
            .debug_bounds("md-html-widget-toggle:visible")
            .is_some(),
        "positive control: hovering HTML block must reveal source toggle"
    );
    visual.simulate_click(toggle.center(), Modifiers::none());
    settle(&view, visual);
    view.read_with(visual, |v, _| {
        assert!(
            v.extension::<MarkdownExtension>()
                .unwrap()
                .preview
                .revealed_source
                .is_some(),
            "positive control: clicking hover-revealed HTML source toggle must reveal source"
        );
    });
}

/// `markdownEditorLayout.test.ts` #24: `uses Markdown colors for prose dividers
/// and shared tokens for table lines`. Horizontal rules resolve `--po-md-rule-color`
/// (`37px` tall, `1px` stroke), while table outer and inner borders bind the
/// shared `EditableTableStyle` tokens identical to CSV tables.
#[test]
fn t3_24_prose_dividers_use_markdown_rule_and_tables_use_shared_tokens() {
    for (dark, scale, theme) in all_variants() {
        let t = Tokens::get(dark, scale);
        let csv_tokens = Tokens::csv(dark, scale);
        let csv_size = csv_tokens.len("--po-editable-table-font-size", theme.body.text.size);
        let csv = EditableTableStyle::resolve(csv_tokens, csv_size);

        assert_eq!(theme.rule.color, t.color("--po-md-rule-color"));
        assert_eq!(theme.rule.thickness, 1.0);
        assert_eq!(theme.rule.height, 37.0);
        assert_eq!(
            theme.table.border, theme.table.editable.border,
            "Markdown table outer border must use shared editable-table token (dark={dark}, scale={scale:?})"
        );
        assert_eq!(
            theme.table.cell_border, theme.table.editable.cell_border,
            "Markdown table cell border must use shared editable-table token (dark={dark}, scale={scale:?})"
        );
        assert_eq!(
            theme.table.border, csv.border,
            "Markdown and CSV tables must share the same outer border token"
        );
        assert_eq!(
            theme.table.cell_border, csv.cell_border,
            "Markdown and CSV tables must share the same cell border token"
        );
    }
}

/// `markdownEditorLayout.test.ts` #26: `uses one shared, pixel-centered
/// structure control for Markdown and CSV`. Both Markdown tables and CSV tables
/// share `file_bench::engines::table::controls::rails`, with `7×1` and `1×7` centered plus
/// strokes, a `13px` visible rail, and a hit area equal to `action_gutter`. A
/// rendered Markdown table and a rendered CSV table draw the same rails: each
/// rail fills the gutter, its 13px bar sits centred in it, and its plus is
/// centred on the bar.
#[gpui::test]
fn t3_26_markdown_and_csv_share_pixel_centered_structure_rail_controls(cx: &mut TestAppContext) {
    assert_eq!(RAIL, 13.0, "visible structure rail must be 13px");
    assert_eq!(PLUS_HORIZONTAL_STROKE, (7.0, 1.0));
    assert_eq!(PLUS_VERTICAL_STROKE, (1.0, 7.0));

    for (dark, scale, theme) in all_variants() {
        let md = &theme.table.editable;
        let csv_tokens = Tokens::csv(dark, scale);
        let csv_size = csv_tokens.len("--po-editable-table-font-size", theme.body.text.size);
        let csv = EditableTableStyle::resolve(csv_tokens, csv_size);

        assert_eq!(
            theme.table.action_gutter, md.action_gutter,
            "Markdown table action gutter must bind shared editable-table action gutter"
        );
        assert!(
            md.action_gutter >= RAIL && csv.action_gutter >= RAIL,
            "both Markdown ({}) and CSV ({}) action gutters must house the {RAIL}px structure rail (dark={dark}, scale={scale:?})",
            md.action_gutter,
            csv.action_gutter
        );
        assert_eq!(
            md.action_gutter, csv.action_gutter,
            "Markdown and CSV must share the exact same structure action gutter hit width"
        );
    }

    let gutter = MarkdownTheme::resolve(true, Scale::Medium)
        .table
        .action_gutter;
    let markdown = {
        let (view, visual) = setup(cx, "| A | B |\n| --- | --- |\n| 1 | 2 |\n");
        visual.simulate_resize(size(px(1000.), px(700.)));
        settle(&view, visual);
        visual.update(|w, cx| w.draw(cx).clear(cx));
        rendered_rails(visual, "md-table-0")
    };
    let csv = {
        let (_view, visual) = cx.add_window_view(|_, cx| {
            crate::file_bench::viewers::csv::CsvEditor::new(
                "",
                "t.csv",
                "a,b\n1,2\n",
                true,
                Scale::Medium,
                cx,
            )
        });
        visual.simulate_resize(size(px(1000.), px(700.)));
        for _ in 0..3 {
            visual.run_until_parked();
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        rendered_rails(visual, "csv")
    };
    for (format, rails) in [("Markdown", &markdown), ("CSV", &csv)] {
        let [
            (row, row_bar, row_h, row_v),
            (column, column_bar, column_h, column_v),
        ] = rails;
        // The rail is the gutter's whole depth; its bar is 13px, centred.
        assert_eq!(row.size.height, px(gutter), "{format} add-row hit depth");
        assert_eq!(
            column.size.width,
            px(gutter),
            "{format} add-column hit depth"
        );
        assert_eq!(row_bar.size.height, px(RAIL), "{format} add-row bar");
        assert_eq!(column_bar.size.width, px(RAIL), "{format} add-column bar");
        let inset = px((gutter - RAIL) / 2.);
        assert_eq!(
            row_bar.top() - row.top(),
            inset,
            "{format} add-row bar centred"
        );
        assert_eq!(
            column_bar.left() - column.left(),
            inset,
            "{format} add-column bar centred"
        );
        for (bar, h, v) in [(row_bar, row_h, row_v), (column_bar, column_h, column_v)] {
            assert_eq!(
                (h.size.width, h.size.height),
                (px(7.), px(1.)),
                "{format} plus, horizontal stroke"
            );
            assert_eq!(
                (v.size.width, v.size.height),
                (px(1.), px(7.)),
                "{format} plus, vertical stroke"
            );
            for stroke in [h, v] {
                let (a, b) = (stroke.center(), bar.center());
                assert!(
                    (a.x - b.x).abs() <= px(0.5) && (a.y - b.y).abs() <= px(0.5),
                    "{format} plus centred on its bar: {a:?} vs {b:?}"
                );
            }
        }
    }
    // One control: the same rail and plus geometry in both formats.
    let shape = |rails: &[Rail; 2]| {
        rails.map(|(rail, bar, h, v)| {
            (
                rail.size.height.min(rail.size.width),
                bar.size.height.min(bar.size.width),
                h.size,
                v.size,
            )
        })
    };
    assert_eq!(shape(&markdown), shape(&csv));
}

/// A drawn rail: its hit area, its bar, and its plus strokes.
type Rail = (
    Bounds<Pixels>,
    Bounds<Pixels>,
    Bounds<Pixels>,
    Bounds<Pixels>,
);

/// The add-row and add-column rails of the table `id`: each rail's hit
/// area, its bar, and its plus strokes, as drawn.
fn rendered_rails(cx: &mut VisualTestContext, id: &str) -> [Rail; 2] {
    ["add-row", "add-column"].map(|rail| {
        let mut part = |suffix: &str| {
            let selector: &'static str = Box::leak(format!("{id}-{rail}{suffix}").into_boxed_str());
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is drawn"))
        };
        (
            part(""),
            part("-bar"),
            part("-plus-horizontal"),
            part("-plus-vertical"),
        )
    })
}

/// `markdownEditorLayout.test.ts` #27: `keeps compact drag grips inside larger
/// pointer targets`. Column handles expose a `32x24` hit target around the `22x14`
/// grip visual, and row handles expose a `24x32` hit target around the `14x22`
/// grip visual, shared by Markdown and CSV tables. Hovering a body cell of a
/// rendered Markdown table and of a rendered CSV table draws both grips at
/// exactly those sizes, each face centred in its target.
#[gpui::test]
fn t3_27_table_drag_grips_keep_compact_visuals_inside_larger_hit_targets(cx: &mut TestAppContext) {
    let (col_w, col_h) = grip_size(Axis::Column);
    let (row_w, row_h) = grip_size(Axis::Row);
    let (col_vis_w, col_vis_h) = grip_visual_size(Axis::Column);
    let (row_vis_w, row_vis_h) = grip_visual_size(Axis::Row);

    assert_eq!((col_w, col_h), (32.0, 24.0));
    assert_eq!((row_w, row_h), (24.0, 32.0));
    assert_eq!((col_vis_w, col_vis_h), (22.0, 14.0));
    assert_eq!((row_vis_w, row_vis_h), (14.0, 22.0));
    assert!(col_w - col_vis_w >= 10.0 && col_h - col_vis_h >= 10.0);
    assert!(row_w - row_vis_w >= 10.0 && row_h - row_vis_h >= 10.0);

    for (dark, scale, theme) in all_variants() {
        assert!(
            theme.table.handle_gutter >= col_h / 2.0,
            "table handle gutter ({}) must accommodate straddling {}px drag grip target (dark={dark}, scale={scale:?})",
            theme.table.handle_gutter,
            col_h
        );
    }

    let markdown = {
        let (view, visual) = setup(cx, "| A | B |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |\n");
        visual.simulate_resize(size(px(1000.), px(700.)));
        settle(&view, visual);
        visual.update(|w, cx| {
            w.activate_window();
            w.draw(cx).clear(cx);
        });
        let surface = visual.debug_bounds("md-table-surface").expect("the table");
        let cell = point(
            surface.left() + px(12.),
            surface.top() + surface.size.height * 0.75,
        );
        // The first move hovers the table; a move over it shows the grips.
        for at in [cell, point(cell.x + px(4.), cell.y)] {
            visual.simulate_mouse_move(at, None, Modifiers::none());
            settle(&view, visual);
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        rendered_grips(visual, ["md-table-0-column-grip", "md-table-0-row-grip"])
    };
    let csv = {
        let (view, visual) = cx.add_window_view(|_, cx| {
            crate::file_bench::viewers::csv::CsvEditor::new(
                "",
                "t.csv",
                "h1,h2\na,b\nc,d\n",
                true,
                Scale::Medium,
                cx,
            )
        });
        visual.simulate_resize(size(px(1000.), px(700.)));
        for _ in 0..3 {
            visual.run_until_parked();
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        let cell = view.read_with(visual, |v, _| v.cell_point_for_tests(1, 1));
        visual.simulate_mouse_move(cell, None, Modifiers::none());
        for _ in 0..3 {
            visual.run_until_parked();
            visual.update(|w, cx| w.draw(cx).clear(cx));
        }
        rendered_grips(visual, ["csv-column-handle", "csv-row-handle"])
    };
    for (format, [(column, column_face), (row, row_face)]) in [("Markdown", markdown), ("CSV", csv)]
    {
        assert_eq!(
            (column.size.width, column.size.height),
            (px(col_w), px(col_h)),
            "{format} column grip target"
        );
        assert_eq!(
            (column_face.size.width, column_face.size.height),
            (px(col_vis_w), px(col_vis_h)),
            "{format} column grip face"
        );
        assert_eq!(
            (row.size.width, row.size.height),
            (px(row_w), px(row_h)),
            "{format} row grip target"
        );
        assert_eq!(
            (row_face.size.width, row_face.size.height),
            (px(row_vis_w), px(row_vis_h)),
            "{format} row grip face"
        );
        for (target, face) in [(column, column_face), (row, row_face)] {
            assert_eq!(target.center(), face.center(), "{format} face centred");
        }
    }
}

/// The column and row grips `ids`: each grip's target and face, as drawn.
fn rendered_grips(
    cx: &mut VisualTestContext,
    ids: [&str; 2],
) -> [(Bounds<Pixels>, Bounds<Pixels>); 2] {
    ids.map(|id| {
        let mut part = |suffix: &str| {
            let selector: &'static str = Box::leak(format!("{id}{suffix}").into_boxed_str());
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is drawn"))
        };
        (part(""), part("-face"))
    })
}
