use super::*;
use core::prelude::v1::test;

#[test]
fn every_platform_has_every_face() {
    for os in [Os::Macos, Os::Windows, Os::Linux, Os::Other] {
        let faces = parse(SOURCE, os);
        for face in [&faces.sans, &faces.serif, &faces.mono, &faces.terminal] {
            assert!(!face.family.is_empty() && !face.stack.is_empty(), "{os:?}");
        }
    }
    let mac = parse(SOURCE, Os::Macos);
    assert_eq!(mac.sans.family, ".SystemUIFont");
    assert_eq!(mac.mono.family, ".AppleSystemUIFontMonospaced");
    assert_eq!(parse(SOURCE, Os::Windows).mono.family, "Consolas");
}

#[test]
fn the_fallback_advance_takes_the_nearest_weight_and_css_quotes_spaced_names() {
    let faces = parse(SOURCE, Os::Macos);
    assert_eq!(faces.sans.zero_advance(450.), 0.606);
    assert_eq!(faces.sans.zero_advance(650.), 0.638);
    assert_eq!(faces.mono.zero_advance(700.), 0.618);
    assert_eq!(
        css(&["ui-serif", "New York", "Georgia"]),
        "ui-serif, \"New York\", Georgia"
    );
}
