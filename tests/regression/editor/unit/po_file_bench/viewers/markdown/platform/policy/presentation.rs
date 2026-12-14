use super::*;
use core::prelude::v1::test;

/// `markdownConvergence.test.ts` #9: CSS variables and unbounded geometry
/// cannot bypass the presentation policy.
#[test]
fn css_variables_and_unbounded_geometry_cannot_bypass_the_policy() {
    assert!(is_safe_style_value("color", "var(--text-accent, red)"));
    assert!(is_safe_style_value(
        "border-color",
        "var(--border-color, red)"
    ));
    assert!(!is_safe_style_value("border", "var(--host-border)"));
    assert!(!is_safe_style_value(
        "border-width",
        "var(--host-border-width)"
    ));
    assert!(!is_safe_style_value("display", "var(--hide-content)"));
    assert!(!is_safe_style_value(
        "background",
        "var(--remote-background)"
    ));
    assert!(!is_safe_style_value("width", "999999px"));
    assert!(is_safe_style_value("width", "100%"));
    assert!(!is_safe_style_value("margin-left", "-100px"));
    assert!(!is_safe_style_value("overflow", "visible"));
    assert_eq!(color_fallback("var(--text-accent, red)"), Some("red"));
    assert_eq!(color_fallback("var(--text-accent)"), None);
    assert_eq!(color_fallback("#fff"), Some("#fff"));
}

/// `markdownInlineHtml.test.ts` #13: inline surfaces get a narrower
/// style capability than sandboxed blocks.
#[test]
fn inline_surfaces_style_less_than_blocks() {
    assert!(is_allowed_style_property("color", true));
    assert!(!is_allowed_style_property("display", true));
    assert!(is_allowed_style_property("display", false));
    assert!(is_allowed_style_property("font-weight", true));
}
