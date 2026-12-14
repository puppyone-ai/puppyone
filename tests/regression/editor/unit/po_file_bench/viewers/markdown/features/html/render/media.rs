use super::*;
use core::prelude::v1::test;

/// `markdownHtmlRun.test.ts`: `keeps img width pixels`; `omits an
/// invalid value for an img width expression`.
#[test]
fn pixel_dimensions_apply_and_expressions_are_left_out() {
    assert_eq!(dimension("200px"), Some(200.));
    assert_eq!(dimension(" 196 "), Some(196.));
    for invalid in ["calc(1px)", "50%", "-3", "0", "NaN", "inf"] {
        assert_eq!(dimension(invalid), None, "{invalid}");
    }
}

#[test]
fn media_sources_pick_what_a_browser_shows() {
    assert_eq!(
        best_candidate("a.png 1x, b.png 2x, c.png 3x").as_deref(),
        Some("b.png")
    );
    assert_eq!(best_candidate("only.png").as_deref(), Some("only.png"));
    let svg = Element {
        tag: "svg".into(),
        attributes: vec![("width".into(), "10".into())],
        children: vec![],
    };
    assert_eq!(
        serialize(&svg),
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\"></svg>"
    );
}
