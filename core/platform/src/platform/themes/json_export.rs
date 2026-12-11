//! One-time move of the built-in themes from CSS to JSON
//! (`assets/themes/builtin/<id>.json`, read by po-theme), kept until the CSS
//! pipeline is deleted. `PUPPYONE_UPDATE_THEME_JSON=1` writes the files;
//! otherwise this checks that po-theme resolves every colour of every
//! built-in theme the way this pipeline does.
//!
//! What a file holds: every application colour the theme's CSS states for
//! that appearance, resolved here to a literal. Neutral's own formulas are
//! not written: po-theme's rules (`derive.rs`) carry them, so a theme that
//! does not state such a colour still derives it from its own colours.
use super::super::{compiler::APPLICATION_COLOR_TOKENS, palette, value};
use po_theme::{Appearance, Color, Registry, STYLE_KEYS};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::PathBuf;

const SOURCES: [(&str, &str, &str); 5] = [
    ("default.neutral", "default-neutral", palette::NEUTRAL_CSS),
    (
        "default.warm",
        "default-warm",
        include_str!("../../../../../assets/themes/builtin/default-warm.css"),
    ),
    (
        "default.graphite",
        "default-graphite",
        include_str!("../../../../../assets/themes/builtin/default-graphite.css"),
    ),
    (
        "default.github",
        "default-github",
        include_str!("../../../../../assets/themes/builtin/default-github.css"),
    ),
    (
        "default.newspaper",
        "default-newspaper",
        include_str!("../../../../../assets/themes/builtin/default-newspaper.css"),
    ),
];

/// A channel may move this much (an alpha written as two hex digits).
const TOLERANCE: f32 = 0.002;

fn builtin_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes/builtin")
}

/// `name:` of the `@puppyone-theme` block.
fn theme_name(css: &str) -> String {
    let head = &css[..css.find('}').unwrap_or(css.len())];
    head.lines()
        .find_map(|l| l.trim().strip_prefix("name:"))
        .map(|n| n.trim().trim_end_matches(';').trim().to_owned())
        .unwrap_or_default()
}

fn is_formula(value: &str) -> bool {
    value.contains("var(")
}

/// The declarations in effect for one appearance, last one winning.
fn declared(css: &str, dark: bool) -> Vec<(String, String)> {
    let (light, dark_block) = palette::application_blocks(css);
    let mut out: Vec<(String, String)> = Vec::new();
    for (k, v) in light.iter().chain(if dark { &dark_block[..] } else { &[] }) {
        out.retain(|(name, _)| name != k);
        out.push((k.clone(), v.clone()));
    }
    out
}

/// This pipeline's colour for every application token it can resolve.
fn old_colors(css: &str, dark: bool) -> HashMap<&'static str, Color> {
    let (neutral_light, neutral_dark) = palette::neutral();
    let mut vars: HashMap<&str, &str> = HashMap::new();
    for (k, v) in neutral_light.iter().chain(if dark { &neutral_dark[..] } else { &[] }) {
        vars.insert(k, v);
    }
    let own = declared(css, dark);
    for (k, v) in &own {
        vars.insert(k, v);
    }
    APPLICATION_COLOR_TOKENS
        .iter()
        .filter_map(|token| {
            let name = token.trim_start_matches("--po-");
            let css_value = palette::resolve(&vars, name, dark)?;
            let tokens = value::tokenize(&css_value)?;
            let [r, g, b, a] = value::color(&tokens, dark)?;
            let color = Color {
                r: (r / 255.) as f32,
                g: (g / 255.) as f32,
                b: (b / 255.) as f32,
                a: a as f32,
            };
            Some((*token, color))
        })
        .collect()
}

/// The JSON family of one built-in theme.
fn family(id: &str, css: &str) -> Value {
    let mut themes = Vec::new();
    for dark in [false, true] {
        let colors = old_colors(css, dark);
        let mut style = Map::new();
        for (name, value) in declared(css, dark) {
            if !APPLICATION_COLOR_TOKENS.contains(&name.as_str()) {
                continue;
            }
            // Neutral's formulas are po-theme's rules, not literals.
            if id == po_theme::NEUTRAL && is_formula(&value) {
                continue;
            }
            let color = colors
                .get(name.as_str())
                .unwrap_or_else(|| panic!("{id} {name} resolves"));
            style.insert(name.trim_start_matches("--po-").replace('-', "."), json!(color.to_hex()));
        }
        // Table order reads best.
        let mut ordered = Map::new();
        for key in STYLE_KEYS {
            if let Some(v) = style.get(*key) {
                ordered.insert((*key).to_owned(), v.clone());
            }
        }
        themes.push(json!({
            "appearance": if dark { "dark" } else { "light" },
            "style": ordered,
        }));
    }
    json!({
        "$schema": "https://puppyone.app/schema/theme/v1.json",
        "id": id,
        "name": theme_name(css),
        "author": "PuppyOne",
        "themes": themes,
    })
}

fn close(a: Color, b: Color) -> bool {
    [(a.r, b.r), (a.g, b.g), (a.b, b.b), (a.a, b.a)]
        .iter()
        .all(|(x, y)| (x - y).abs() <= TOLERANCE)
}

#[test]
fn built_in_themes_resolve_the_same_from_json() {
    if std::env::var_os("PUPPYONE_UPDATE_THEME_JSON").is_some() {
        for (id, file, css) in SOURCES {
            let text = serde_json::to_string_pretty(&family(id, css)).unwrap() + "\n";
            std::fs::write(builtin_dir().join(format!("{file}.json")), text).unwrap();
        }
        return;
    }
    let registry = Registry::builtin();
    let mut differences = Vec::new();
    for (id, _, css) in SOURCES {
        for dark in [false, true] {
            let old = old_colors(css, dark);
            let (new, diagnostics) = registry.resolve(id, Appearance::from_dark(dark));
            assert!(diagnostics.is_empty(), "{id}: {diagnostics:?}");
            for (key, color) in new.entries() {
                let token = format!("--po-{}", key.replace('.', "-"));
                if let Some(want) = old.get(token.as_str())
                    && !close(*want, color)
                {
                    differences.push(format!(
                        "{id} {} {key}: {} -> {}",
                        if dark { "dark" } else { "light" },
                        want.to_css(),
                        color.to_css()
                    ));
                }
            }
        }
    }
    assert!(differences.is_empty(), "{} differences:\n{}", differences.len(), differences.join("\n"));
}
