//! A CSS theme's Application colours resolved the way the product's cascade
//! did: Neutral's declarations (`neutral.css`) underneath, the theme's over
//! them, every `var()` substituted and the result read as an sRGB colour.
use super::{css, value};
use std::{collections::HashMap, sync::OnceLock};

/// The colours the product projected onto its palette.
#[cfg(test)]
pub const PALETTE_TOKENS: [&str; 75] = [
    "surface-canvas",
    "surface-chrome",
    "surface-panel",
    "surface-panel-raised",
    "surface-overlay",
    "surface-inset",
    "surface-editor",
    "canvas",
    "header",
    "sidebar",
    "text",
    "text-muted",
    "text-subtle",
    "text-disabled",
    "text-inverse",
    "border",
    "border-subtle",
    "border-strong",
    "divider",
    "hover",
    "active",
    "selected",
    "control",
    "control-hover",
    "focus-ring",
    "shadow",
    "backdrop",
    "backdrop-strong",
    "accent",
    "accent-text",
    "text-selection-bg",
    "success",
    "warning",
    "danger",
    "info",
    "purple",
    "notification",
    "tree-guide",
    "file-icon-body",
    "file-accent-default",
    "file-accent-markdown",
    "file-accent-json",
    "file-accent-html",
    "file-accent-pdf",
    "file-accent-image",
    "file-accent-audio",
    "file-accent-video",
    "file-accent-code",
    "file-accent-word",
    "file-accent-sheet",
    "file-accent-presentation",
    "diff-added-bg",
    "diff-added-text",
    "diff-removed-bg",
    "diff-removed-text",
    "terminal-cursor",
    "terminal-black",
    "terminal-red",
    "terminal-green",
    "terminal-yellow",
    "terminal-blue",
    "terminal-magenta",
    "terminal-cyan",
    "terminal-white",
    "terminal-bright-black",
    "terminal-bright-red",
    "terminal-bright-green",
    "terminal-bright-yellow",
    "terminal-bright-blue",
    "terminal-bright-magenta",
    "terminal-bright-cyan",
    "terminal-bright-white",
    "scrollbar-thumb",
    "scrollbar-thumb-hover",
    "skeleton-base",
];

/// tokens.css semantic aliases feature CSS reads instead of primitives.
const SEMANTIC_ALIASES: [(&str, &str); 6] = [
    ("--po-panel", "var(--po-surface-panel)"),
    ("--po-panel-raised", "var(--po-surface-panel-raised)"),
    ("--po-overlay", "var(--po-surface-overlay)"),
    ("--po-inset", "var(--po-surface-inset)"),
    ("--po-chrome", "var(--po-surface-chrome)"),
    ("--po-type-ui-micro", "11px"),
];

/// [`SEMANTIC_ALIASES`] and `--po-font-sans`, the sans face of
/// `assets/typography/fonts.json`.
pub(super) fn semantic_aliases() -> impl Iterator<Item = (&'static str, String)> {
    let sans = &crate::platform::fonts::faces().sans;
    SEMANTIC_ALIASES
        .iter()
        .map(|(alias, value)| (*alias, (*value).to_owned()))
        .chain(std::iter::once((
            "--po-font-sans",
            format!("{}, sans-serif", crate::platform::fonts::css(&sans.stack)),
        )))
}

pub const NEUTRAL_CSS: &str = include_str!("neutral.css");

pub type Declarations = Vec<(String, String)>;

/// The `:root` and `.dark .theme-root` blocks of a theme's
/// `@puppyone application`.
pub fn application_blocks(text: &str) -> (Declarations, Declarations) {
    let Ok(root) = css::parse(text, "theme.css") else {
        return Default::default();
    };
    let application = root.iter().find_map(|node| match node {
        css::Node::AtRule(rule)
            if rule.name == "puppyone" && rule.params.trim() == "application" =>
        {
            rule.nodes.as_deref()
        }
        _ => None,
    });
    let block = |selector: &str| -> Declarations {
        application
            .and_then(|nodes| {
                nodes.iter().find_map(|node| match node {
                    css::Node::Rule(rule) if rule.selector == selector => Some(
                        rule.nodes
                            .iter()
                            .filter_map(|n| match n {
                                css::Node::Decl(d) => Some((d.prop.clone(), d.value.clone())),
                                _ => None,
                            })
                            .collect(),
                    ),
                    _ => None,
                })
            })
            .unwrap_or_default()
    };
    (block(":root"), block(".dark .theme-root"))
}

pub(super) fn neutral() -> &'static (Declarations, Declarations) {
    static BLOCKS: OnceLock<(Declarations, Declarations)> = OnceLock::new();
    BLOCKS.get_or_init(|| application_blocks(NEUTRAL_CSS))
}

pub(super) fn resolve(vars: &HashMap<&str, &str>, name: &str, dark: bool) -> Option<String> {
    let lookup = |var: &str| {
        vars.get(var).map(|v| (*v).to_owned()).or_else(|| {
            semantic_aliases()
                .find(|(alias, _)| *alias == var)
                .map(|(_, v)| v)
        })
    };
    let reference = value::tokenize(&format!("var(--po-{name})"))?;
    let substituted = value::substitute(&reference, &lookup, 0)?;
    value::color(&substituted, dark).map(value::format)
}

/// The palette tokens (`name` without `--po-`, formatted colour) of
/// `declared` (in cascade order) over the Neutral fallback. A token whose
/// value the native palette cannot evaluate keeps the Neutral value.
#[cfg(test)]
pub fn project(declared: &[(String, String)], dark: bool) -> HashMap<String, String> {
    let (light, dark_blocks) = neutral();
    let mut base: HashMap<&str, &str> = HashMap::new();
    for (k, v) in light
        .iter()
        .chain(if dark { &dark_blocks[..] } else { &[] })
    {
        base.insert(k.as_str(), v.as_str());
    }
    let mut vars: HashMap<&str, &str> = base.clone();
    for (k, v) in declared {
        vars.insert(k.as_str(), v.as_str());
    }
    PALETTE_TOKENS
        .iter()
        .map(|name| {
            let value = resolve(&vars, name, dark)
                .or_else(|| resolve(&base, name, dark))
                .unwrap_or_else(|| "#000000".into());
            ((*name).to_owned(), value)
        })
        .collect()
}
