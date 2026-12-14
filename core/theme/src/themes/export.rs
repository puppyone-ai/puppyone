//! One-way bridge for embedded web documents. The native theme never reads CSS.
use crate::tokens::{Style, css_var};

/// `(name without --po-, CSS value)` for every colour, in table order.
pub fn css_tokens(style: &Style) -> Vec<(String, String)> {
    style
        .entries()
        .iter()
        .map(|(key, color)| (css_var(key)["--po-".len()..].to_owned(), color.to_css()))
        .collect()
}

/// `--po-<name>:<value>;` for every colour: what a WebView page reads.
pub fn css_declarations(style: &Style) -> String {
    style
        .entries()
        .iter()
        .map(|(key, color)| format!("{}:{};", css_var(key), color.to_css()))
        .collect()
}

/// The lowest CSS layer of web content (`web-ui/styles/fallback-theme.generated.css`):
/// every colour of Neutral, light on `:root` and dark under the dark root,
/// for pages shown before (or without) the active theme's values.
pub fn fallback_css(light: &Style, dark: &Style) -> String {
    let block = |selector: &str, style: &Style| {
        let declarations: String = style
            .entries()
            .iter()
            .map(|(key, color)| format!("  {}: {};\n", css_var(key), color.to_css()))
            .collect();
        format!("{selector} {{\n{declarations}}}\n")
    };
    format!(
        "/* Generated from core/theme/src/themes/builtin/neutral.rs by po-theme \
         (export::fallback_css); PUPPYONE_UPDATE_THEME_FALLBACK=1 rewrites it. */\n\
         /* The lowest cascade layer only: the active theme's values override it. */\n{}\n{}",
        block(":root, :where([data-po-appearance-root])", light),
        block(
            ":root[data-initial-theme=\"dark\"], :where([data-po-appearance-root].dark)",
            dark
        ),
    )
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::STYLE_KEYS;
    use std::path::PathBuf;
    /// `web-ui/styles/fallback-theme.generated.css` is Neutral;
    /// `PUPPYONE_UPDATE_THEME_FALLBACK=1` rewrites it.
    #[test]
    fn the_web_fallback_is_neutral() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../web-ui/styles/fallback-theme.generated.css");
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
}
