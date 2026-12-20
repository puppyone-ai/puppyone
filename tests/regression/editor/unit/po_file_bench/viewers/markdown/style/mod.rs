use super::*;
use crate::file_bench::engines::view::style::{Align, Edges};

#[test]
fn reading_styles_keep_accessibility_scale_and_native_block_geometry() {
    use crate::file_bench::registry::ReadingStyle;
    let light = MarkdownTheme::resolve(false, Scale::Medium);
    let accent = light.body.text.color;
    let fill = light.surface.background;
    let style = ReadingStyle {
        size: Some(18),
        line_height: Some(30),
        heading: Some(accent),
        quote: Some(accent),
        code_text: Some(accent),
        code_background: Some(fill),
        table_text: Some(accent),
        table_background: Some(fill),
        ..Default::default()
    };
    for scale in [Scale::Small, Scale::Medium, Scale::Large] {
        let mut theme = MarkdownTheme::resolve(true, scale);
        let native = theme.clone();
        let ratio = scale.metrics().editor.content / Scale::Medium.metrics().editor.content;
        theme.apply_reading_style(style);
        assert_eq!(theme.body.text.size, 18. * ratio);
        assert_eq!(theme.body.text.line_height_px(), 30. * ratio);
        assert_eq!(theme.surface.background, native.surface.background);
        for level in 1..=6 {
            assert_eq!(theme.heading.level(level).color, accent);
            assert_eq!(
                theme.heading.level(level).size,
                native.heading.level(level).size
            );
        }
        assert_eq!(theme.quote.color, accent);
        assert_eq!(theme.quote.border_color, accent);
        assert_eq!(theme.code_block.background, fill);
        assert_eq!(theme.code_block.text().color, accent);
        assert_eq!(theme.table.background, fill);
        assert_eq!(theme.table.header_background, fill);
        assert_eq!(theme.table.cell_text(true, 400.).color, accent);
        assert_eq!(theme.table.cell_text(false, 400.).color, accent);
    }
}

#[test]
fn latest_web_typography_and_selection_hold_in_every_variant() {
    use crate::file_bench::tokens::{Tokens, over};
    for dark in [false, true] {
        for scale in [Scale::Small, Scale::Medium, Scale::Large] {
            let theme = MarkdownTheme::resolve(dark, scale);
            let tokens = Tokens::get(dark, scale);
            for (index, size) in scale.metrics().editor.headings.iter().enumerate() {
                let h = theme.heading.level(index + 1);
                assert_eq!(h.size, *size);
                assert_eq!(h.weight, 600.);
                assert_eq!((h.gap_before, h.gap_after), (8., 2.));
            }
            assert_eq!(theme.inline.code_color, None, "currentColor must inherit");
            let canvas = tokens.style.canvas;
            assert_eq!(
                theme.surface.selection,
                over(tokens.md.selection_bg, canvas)
            );
            assert_eq!(
                theme.surface.selection_inactive,
                over(tokens.md.selection_inactive_bg, canvas)
            );
            assert_eq!(theme.surface.selection.a, 1.);
            assert_eq!(
                over(theme.surface.selection, theme.surface.selection),
                theme.surface.selection,
                "overlapping selected lines must not darken"
            );
        }
    }
}

#[test]
fn resolves_the_measured_reference_geometry() {
    let t = MarkdownTheme::resolve(true, Scale::Medium);
    assert_eq!(t.body.text.size, 15.);
    assert!((t.body.text.line_height_px() - 26.25).abs() < 1e-4);
    assert!((t.body.source_line_gap - 3.75).abs() < 1e-4);
    let h1 = t.heading.level(1);
    assert_eq!(
        (h1.size, h1.weight, h1.gap_before, h1.gap_after),
        (22., 600., 8., 2.)
    );
    assert_eq!(t.heading.level(2).weight, 600.);
    assert_eq!(t.heading.line_height, 1.4);
    assert_eq!(t.inline.code_color, None);
    // List rail at 15px: inset .25em + slot 1.25em + gap .375em.
    assert!((t.list.inset + t.list.marker_width + t.list.marker_gap - 28.125).abs() < 1e-4);
    assert!((t.list.indent_step - 22.5).abs() < 1e-4);
    assert_eq!(t.code_block.padding, Edges::new(12., 14., 12., 14.));
    assert_eq!(t.code_block.line_height, 20.);
    assert_eq!(t.inline.code_size, None);
    assert_eq!(t.list.ordered_align, Align::End);
    assert_eq!(t.block.selected_ring.a, 0.3);
    assert_eq!(
        MarkdownTheme::resolve(false, Scale::Large).body.text.size,
        16.
    );
}

#[test]
fn drawer_balanced_reading_scales_cleanly_for_live_and_source_markdown() {
    let reading = po_theme::visuals::DrawerReading::balanced();
    for scale in [Scale::Small, Scale::Medium, Scale::Large] {
        let d = reading.at(scale.index());
        let mut live = MarkdownTheme::resolve(false, scale);
        live.apply_drawer_reading(reading, true);
        assert_eq!(live.body.text.size, d.body);
        assert_eq!(live.body.text.line_height_px(), d.body_line_height);
        assert!(!live.body.text.mono);
        assert_eq!(
            live.surface.insets(),
            Edges::new(d.top, d.edge, d.bottom, d.edge)
        );
        for (i, expected) in d.headings.iter().enumerate() {
            let h = live.heading.level(i + 1);
            assert_eq!(h.size, *expected);
            assert_eq!(h.weight, 600.);
            assert_eq!(
                (h.gap_before, h.gap_after),
                (d.heading_gap_before, d.heading_gap_after)
            );
        }
        assert_eq!(live.code_block.size, d.code);
        assert_eq!(live.code_block.line_height, d.code_line_height);
        assert_eq!(live.code_block.weight, 400.);
        assert_eq!(live.table.size, d.table);
        assert_eq!(live.table.row_min_height, d.table_row);
        assert_eq!(live.table.header_weight, 600.);
        assert_eq!(
            live.table.cell_padding,
            Edges::new(
                d.table_cell_y,
                d.table_cell_x,
                d.table_cell_y,
                d.table_cell_x
            )
        );

        let mut source = MarkdownTheme::resolve(true, scale);
        source.apply_drawer_reading(reading, false);
        assert!(source.body.text.mono);
        assert_eq!(source.body.text.size, d.code);
        assert_eq!(source.body.text.line_height_px(), d.code_line_height);
        assert_eq!(
            source.surface.insets(),
            Edges::new(d.code_top, d.edge, d.bottom, d.edge)
        );
    }

    // Explicit template size override on top of DrawerReading keeps headings >= body.
    let mut layered = MarkdownTheme::resolve(false, Scale::Medium);
    let style = crate::file_bench::registry::ReadingStyle {
        size: Some(17),
        line_height: Some(29),
        drawer: Some(reading),
        ..Default::default()
    };
    layered.apply_drawer_reading(reading, true);
    layered.apply_reading_style(style);
    assert_eq!(layered.body.text.size, 17.);
    assert_eq!(layered.body.text.line_height_px(), 29.);
    for level in 1..=6 {
        assert!(
            layered.heading.level(level).size >= layered.body.text.size,
            "heading {level} must stay >= overridden body size"
        );
    }
}
