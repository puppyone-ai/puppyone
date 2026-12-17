use super::*;
use core::prelude::v1::test;

/// `.editor-mode-toggle`: `var(--po-surface-editor-mode-shadow,
/// var(--po-elevation-low))`, the shadow colour at 32% (28% dark).
#[test]
fn the_mode_toggle_casts_the_low_elevation() {
    for dark in [false, true] {
        let shadow = Tokens::csv(dark, Scale::Medium).style.shadow;
        let surface = Tokens::csv(dark, Scale::Medium).table.surface_background;
        let cast = FrameTheme::resolve(dark, Scale::Medium, surface).shadow;
        let strength = if dark { 0.28 } else { 0.32 };
        assert!((cast.a - shadow.a * strength).abs() < 1e-4, "{dark}");
        assert_eq!((cast.r, cast.g, cast.b), (shadow.r, shadow.g, shadow.b));
    }
}
