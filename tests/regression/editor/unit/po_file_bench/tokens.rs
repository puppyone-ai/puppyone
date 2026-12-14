use super::*;

#[test]
fn a_theme_moves_the_viewers_values() {
    crate::theme::set_pack(crate::theme::DEFAULT_PACK);
    let neutral = Tokens::get(false, Scale::Medium);
    let surface = neutral.md.surface_background;
    crate::theme::set_pack("default.newspaper");
    let paper = Tokens::get(false, Scale::Medium);
    let cream = paper.md.surface_background;
    assert!(
        cream != surface && (cream.r - 250. / 255.).abs() < 1e-3,
        "{cream:?}"
    );
    assert_eq!(paper.md.block_gap.at(15.), 20.);
    use crate::file_bench::engines::view::style::Face;
    assert_eq!(Face::of(&paper.md.content_font), Face::Serif);
    assert_eq!(Face::of(&neutral.md.content_font), Face::Sans);
    // What the theme leaves alone stays Neutral's.
    assert_eq!(paper.md.h1_weight, neutral.md.h1_weight);
    let csv = Tokens::csv(true, Scale::Medium).table.surface_background;
    assert!((csv.r - 41. / 255.).abs() < 1e-3, "{csv:?}");
    crate::theme::set_pack(crate::theme::DEFAULT_PACK);
}
/// `nativeSelectionPaint`: the opaque selection paint is the tint
/// painted source-over the canvas for every tint alpha, so a second
/// coat over an overlap changes nothing.
#[test]
fn a_tint_over_the_canvas_is_source_over_for_every_alpha() {
    let canvas = Rgba {
        r: 0.086,
        g: 0.086,
        b: 0.086,
        a: 1.,
    };
    for alpha in [0., 0.05, 0.132, 0.22, 0.24, 0.28, 0.5, 0.7, 0.999, 1.] {
        let tint = Rgba {
            r: 0.376,
            g: 0.647,
            b: 0.98,
            a: alpha,
        };
        let paint = over(tint, canvas);
        assert_eq!(paint.a, 1., "{alpha}");
        for (painted, top, bottom) in [
            (paint.r, tint.r, canvas.r),
            (paint.g, tint.g, canvas.g),
            (paint.b, tint.b, canvas.b),
        ] {
            let source_over = top * alpha + bottom * (1. - alpha);
            assert!((painted - source_over).abs() * 255. < 0.5, "{alpha}");
        }
        assert_eq!(over(paint, paint), paint, "{alpha}: overlap is inert");
    }
}
#[test]
fn tokens_resolve_units_and_colours() {
    let t = Tokens::get(true, Scale::Medium);
    assert_eq!(t.md.content_size.at(15.), 15.);
    assert!((t.md.source_line_gap.at(15.) - 3.75).abs() < 1e-4);
    assert_eq!(t.md.h2_gap_after.at(19.), 2.);
    assert_eq!(t.md.h1_weight, 600.);
    assert_eq!(t.md.inline_code_color, None, "follows the text");
    let c = t.md.code_block_background;
    assert!((c.r - 32. / 255.).abs() < 1e-4 && c.a == 1.);
    assert!((t.md.selection_bg.a - 0.28).abs() < 1e-4);
    assert_eq!(
        edges(t.md.code_block_padding, 15.),
        Edges::new(12., 14., 12., 14.)
    );
    assert_eq!(
        Tokens::get(false, Scale::Large).md.content_size.at(16.),
        16.
    );
}
