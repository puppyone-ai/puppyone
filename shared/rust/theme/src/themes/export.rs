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
        "/* Generated from shared/rust/theme/src/themes/builtin/neutral.rs by po-theme \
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
#[path = "../../../../../tests/regression/ui/integration/po_theme/themes/export.rs"]
mod integration_tests;
