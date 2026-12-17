use super::*;
use core::prelude::v1::test;

/// CIELAB lightness of `c` laid over `ground`.
fn lightness_over(c: Rgba, ground: Rgba) -> f32 {
    let a = c.a;
    let channel = |x: f32, y: f32| {
        let v = x * a + y * (1. - a);
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let y = 0.2126 * channel(c.r, ground.r)
        + 0.7152 * channel(c.g, ground.g)
        + 0.0722 * channel(c.b, ground.b);
    if y > 0.008856 {
        116. * y.cbrt() - 16.
    } else {
        903.3 * y
    }
}

/// Text, then the secondary, tertiary and faint inks step steadily away
/// from it toward the ground, never two within a hair of each other (at
/// least 10 L*; the greys this ladder replaced sat 1-3 L* apart), in
/// every theme, light and dark, on the canvas and on the sidebar.
#[test]
fn the_quiet_inks_are_four_clearly_separate_steps() {
    for pack in [
        "default.neutral",
        "default.warm",
        "default.graphite",
        "default.github",
        "default.newspaper",
    ] {
        for dark in [false, true] {
            let t = pack_theme(pack, dark).with_agent_stage(true);
            for ground in [t.canvas, t.sidebar] {
                let ladder = [
                    lightness_over(t.text, ground),
                    lightness_over(t.ink_secondary(), ground),
                    lightness_over(t.ink_tertiary(), ground),
                    lightness_over(t.ink_faint(), ground),
                    lightness_over(ground, ground),
                ];
                for step in ladder.windows(2) {
                    let gap = if dark {
                        step[0] - step[1]
                    } else {
                        step[1] - step[0]
                    };
                    assert!(
                        gap >= 10.,
                        "{pack} dark={dark}: inks {ladder:?} step by only {gap:.1} L*"
                    );
                }
            }
        }
    }
}
/// OKLCH lands where CSS puts it, and each Space's tint keeps one hue:
/// a light, clearly coloured canvas that differs between Spaces.
#[test]
fn oklch_and_space_tints_are_clean_and_distinct() {
    let close = |a: f32, b: f32| (a - b).abs() < 0.01;
    let white = oklch(1., 0., 0., 1.);
    assert!(close(white.r, 1.) && close(white.g, 1.) && close(white.b, 1.));
    let black = oklch(0., 0., 0., 1.);
    assert!(close(black.r, 0.) && close(black.g, 0.) && close(black.b, 0.));
    let neutral = oklch(0.985, 0., 0., 1.);
    assert!(close(neutral.r, neutral.g) && close(neutral.g, neutral.b));
    for dark in [false, true] {
        let base = Theme::new(dark);
        let amber = space_tint(base, 3);
        let violet = space_tint(base, 1);
        assert_ne!(amber.canvas, violet.canvas);
        assert_ne!(amber.canvas, base.canvas);
        // Amber is warm (red over blue); violet leans blue.
        assert!(amber.canvas.r > amber.canvas.b);
        assert!(violet.canvas.b > violet.canvas.g);
        // Text keeps its contrast against the tinted canvas.
        let lum = |c: Rgba| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        assert!((lum(amber.text) - lum(amber.canvas)).abs() > 0.6);
    }
}
#[test]
fn every_file_icon_binding_uses_the_active_palette_and_inherited_ink() {
    for (pack, _) in pack_choices() {
        for dark in [false, true] {
            let palette = pack_theme(pack, dark);
            for id in crate::file_kind::themes() {
                for token in crate::file_kind::theme(id).ink_tokens() {
                    let ink = palette.file_ink(token, palette.muted);
                    assert!(ink.r.is_finite() && ink.g.is_finite() && ink.b.is_finite());
                    if token == "currentColor" {
                        assert_eq!(ink, palette.muted);
                    }
                }
            }
        }
    }
}
#[test]
fn explicit_colours_survive_both_native_and_agent_projection() {
    for dark in [false, true] {
        let mode = po_theme::Appearance::from_dark(dark);
        let neutral = po_theme::Registry::builtin()
            .family(po_theme::NEUTRAL)
            .unwrap()
            .theme(mode)
            .unwrap();
        let mut own = po_theme::Overrides::default();
        let ink = po_theme::Color::from_packed(0xab682855);
        let accent = po_theme::Color::from_packed(0x26897bff);
        own.style.sidebar_divider = Some(ink);
        own.style.shell_divider = Some(accent);
        own.style.scrollbar_thumb = Some(ink);
        own.style.scrollbar_thumb_hover = Some(accent);
        own.style.panel = Some(ink);
        own.style.surface_terminal = Some(accent);
        own.style.hover = Some(ink);
        let entry = own.into_entry(mode, std::convert::identity);
        let (s, missing) = po_theme::resolve::resolve(&[neutral, &entry], mode);
        assert!(missing.is_empty());
        for agent in [false, true] {
            let view = Theme::from_style(&s, dark).with_agent_stage(agent);
            assert_eq!(view.sidebar_divider, rgba(ink.packed()));
            assert_eq!(view.shell_divider, rgba(accent.packed()));
            assert_eq!(view.scrollbar_thumb, rgba(ink.packed()));
            assert_eq!(view.scrollbar_thumb_hover, rgba(accent.packed()));
            assert_eq!(view.panel, rgba(ink.packed()));
            if agent {
                assert_eq!(view.terminal_bg, rgba(accent.packed()));
            }
            assert_eq!(view.hover, rgba(ink.packed()));
        }
    }
}

/// `readTerminalTheme`: a terminal selects with the product's pair, the
/// text selection and the same at 55% while inactive, unless the theme
/// names an inactive text selection or a terminal pair of its own.
#[test]
fn a_terminal_selects_with_the_product_pair_unless_the_theme_names_its_own() {
    // A light theme stating `pairs` (`--po-<name>` values) over Neutral.
    let theme = |pairs: &[(&str, &str)]| {
        let appearance = po_theme::Appearance::Light;
        let neutral = po_theme::Registry::builtin()
            .family(po_theme::NEUTRAL)
            .and_then(|f| f.theme(appearance))
            .unwrap();
        let style = pairs
            .iter()
            .map(|(name, value)| {
                let c = parse_color(value);
                let index = po_theme::tokens::style_index(&name.replace('-', ".")).unwrap();
                (
                    index,
                    po_theme::Color {
                        r: c.r,
                        g: c.g,
                        b: c.b,
                        a: c.a,
                    },
                )
            })
            .collect();
        let own = po_theme::file::ThemeEntry {
            appearance,
            inherits: None,
            style,
            markdown: Vec::new(),
            table: Vec::new(),
        };
        Theme::from_style(
            &po_theme::resolve::resolve(&[neutral, &own], appearance).0,
            false,
        )
    };
    let near = |a: Rgba, b: Rgba| {
        [(a.r, b.r), (a.g, b.g), (a.b, b.b), (a.a, b.a)]
            .iter()
            .all(|(x, y)| (x - y).abs() < 1e-5)
    };
    let product = theme(&[("text-selection-bg", "rgba(30, 120, 80, 0.3)")]);
    assert_eq!(product.terminal_selection, product.selection);
    assert!(near(
        product.terminal_selection_inactive,
        Rgba {
            a: product.selection.a * 0.55,
            ..product.selection
        }
    ));
    let text = theme(&[
        ("text-selection-bg", "rgba(30, 120, 80, 0.3)"),
        ("text-selection-inactive-bg", "rgba(30, 120, 80, 0.15)"),
    ]);
    assert_eq!(text.terminal_selection, text.selection);
    assert_eq!(
        text.terminal_selection_inactive,
        parse_color("rgba(30, 120, 80, 0.15)")
    );
    let own = theme(&[
        ("text-selection-bg", "rgba(30, 120, 80, 0.3)"),
        ("text-selection-inactive-bg", "rgba(30, 120, 80, 0.15)"),
        ("terminal-selection", "rgba(10, 20, 30, 0.4)"),
        ("terminal-selection-inactive", "rgba(140, 90, 200, 0.2)"),
    ]);
    assert_eq!(own.terminal_selection, parse_color("rgba(10, 20, 30, 0.4)"));
    assert_eq!(
        own.terminal_selection_inactive,
        parse_color("rgba(140, 90, 200, 0.2)")
    );
    for (pack, _) in pack_choices() {
        for dark in [false, true] {
            let t = pack_theme(pack, dark);
            assert!(
                t.terminal_selection_inactive.a < t.terminal_selection.a,
                "{pack}"
            );
        }
    }
}
/// `semanticNavigationCursor`: actions keep the arrow; links and
/// navigation destinations take the hand only while Pointer cursors is on.
#[test]
fn the_hand_is_only_for_destinations_and_only_when_asked_for() {
    use gpui::CursorStyle::{Arrow, PointingHand};
    set_pointer_cursors(false);
    assert_eq!((clickable_cursor(), navigation_cursor()), (Arrow, Arrow));
    set_pointer_cursors(true);
    assert_eq!(
        (clickable_cursor(), navigation_cursor()),
        (Arrow, PointingHand)
    );
    set_pointer_cursors(false);
}

#[test]
fn the_product_scrollbar_reveals_on_hover_and_for_900ms_after_a_scroll() {
    let scrollbar = product_scrollbar(&Theme::new(false));
    assert_eq!(scrollbar.mode(), gpui_kit::base::ScrollbarMode::Hover);
    assert_eq!(
        scrollbar.motion().idle(),
        std::time::Duration::from_millis(900)
    );
}

#[test]
fn semantic_tokens_follow_the_web_formulas() {
    let dark = Theme::new(true);
    // --desktop-sidebar-text-color = mix(muted 84%, text) = #afafb7.
    let c = dark.sidebar_text;
    assert_eq!(
        (
            (c.r * 255.).round(),
            (c.g * 255.).round(),
            (c.b * 255.).round()
        ),
        (175., 175., 183.)
    );
    assert_eq!(pack_choices().next().unwrap().0, "default.neutral");
    set_pack("default.github");
    assert_eq!(pack_id(), "default.github");
    set_pack("missing");
    assert_eq!(pack_id(), "default.neutral");
    // --desktop-sidebar-utility-icon-color = mix(muted 80%, sidebar).
    assert_eq!(dark.sidebar_utility, mix(dark.muted, dark.sidebar, 0.8));
    assert!(dark.sidebar_utility != dark.muted);
    // color-mix with transparent only scales alpha.
    assert!((dark.shell_divider.a - 0.10).abs() < 1e-6);
    let half = mix(rgba(0xffffff80), rgba(0x00000000), 0.5);
    assert!((half.a - 0.251).abs() < 0.01 && (half.r - 1.).abs() < 1e-6);
}

#[test]
fn computer_banner_surface_keeps_chroma_and_readable_contrast() {
    let luminance = |c: Rgba| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    for dark in [false, true] {
        let t = Theme::new(dark);
        for color in [
            0x5D7D9C, 0x8C71A8, 0x618F78, 0x9C7C57, 0x9C616E, 0x7A8C5C, 0x5C8A8A,
        ] {
            let s = computer_banner_surface(color, t.canvas, t.text, dark);
            let spread = s.bg.r.max(s.bg.g).max(s.bg.b) - s.bg.r.min(s.bg.g).min(s.bg.b);
            assert!(
                spread > 0.04,
                "banner bg for #{color:06x} (dark={dark}) must stay visibly colored (spread={spread})"
            );
            let contrast = (luminance(s.bg) - luminance(s.ink)).abs();
            assert!(
                contrast > 0.45,
                "banner ink contrast too low for #{color:06x} (dark={dark}, diff={contrast})"
            );
        }
    }
}
