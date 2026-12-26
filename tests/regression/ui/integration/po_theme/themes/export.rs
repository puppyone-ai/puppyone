use super::*;
use crate::STYLE_KEYS;
use std::path::PathBuf;
/// `web-ui/styles/fallback-theme.generated.css` is Neutral;
/// `PUPPYONE_UPDATE_THEME_FALLBACK=1` rewrites it.
#[test]
fn the_web_fallback_is_neutral() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../web-ui/styles/fallback-theme.generated.css");
    let registry = crate::Registry::builtin();
    let neutral = |appearance| registry.resolve(crate::NEUTRAL, appearance).0.style;
    let text = fallback_css(
        &neutral(crate::Appearance::Light),
        &neutral(crate::Appearance::Dark),
    );
    if std::env::var_os("PUPPYONE_UPDATE_THEME_FALLBACK").is_some() {
        std::fs::write(&path, &text).unwrap();
    }
    let shipped = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        shipped == text,
        "stale {}: PUPPYONE_UPDATE_THEME_FALLBACK=1 rewrites it",
        path.display()
    );
}

#[test]
fn web_content_gets_every_colour_under_its_css_name() {
    let style = crate::Registry::builtin()
        .resolve(crate::NEUTRAL, crate::Appearance::Light)
        .0
        .style;
    let tokens = css_tokens(&style);
    assert_eq!(tokens.len(), STYLE_KEYS.len());
    let muted = tokens.iter().find(|(n, _)| n == "text-muted").unwrap();
    assert_eq!(muted.1, style.text_muted.to_css());
}
