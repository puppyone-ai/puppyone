//! One-time move of the built-in themes from CSS to JSON
//! (`assets/themes/builtin/<id>.json`, read by po-theme), kept until the CSS
//! pipeline is deleted. `PUPPYONE_UPDATE_THEME_JSON=1` writes the files;
//! otherwise this checks that po-theme resolves every colour of every
//! built-in theme the way this pipeline does, and every Markdown and table
//! value the way the golden sample recorded it (the `markdown` / `table`
//! sections were written by a one-off converter from that sample).
//!
//! What a file holds: every application colour the theme's CSS states for
//! that appearance, resolved here to a literal. Neutral's own formulas are
//! not written: po-theme's rules (`derive.rs`) carry them, so a theme that
//! does not state such a colour still derives it from its own colours.
use super::super::{compiler::APPLICATION_COLOR_TOKENS, palette, value};
use po_theme::{Appearance, Color, Length, Registry, STYLE_KEYS, Scale, Value as Typed};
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
            for (key, color) in new.style.entries() {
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

/// The CSV viewer's name for a `table` field.
fn table_name(field: &str) -> &'static str {
    match field {
        "surface_background" => "--po-csv-surface-background",
        "surface_color" => "--po-csv-surface-color",
        "selection_bg" => "--po-selection-background",
        "selection_inactive_bg" => "--po-selection-inactive-background",
        "background" => "--po-editable-table-background",
        "border" => "--po-editable-table-border",
        "cell_border" => "--po-editable-table-cell-border",
        "header_background" => "--po-editable-table-header-background",
        "sticky_header_background" => "--po-editable-table-sticky-header-background",
        "record_index_background" => "--csv-table-record-index-background",
        "cell_focus_ring" => "--po-editable-table-cell-focus-ring",
        "radius" => "--po-editable-table-radius",
        other => panic!("table field {other} has no CSV name"),
    }
}

/// Whether `got` is what the golden sample's `want` recorded.
fn paints_like(got: &Typed, want: &Value) -> bool {
    let raw = want.get("raw").and_then(Value::as_str).unwrap_or_default().trim();
    let number = |field: &str| want.get(field).and_then(Value::as_f64);
    let near = |a: f32, b: Option<f64>| b.is_some_and(|b| (f64::from(a) - b).abs() <= 0.01);
    match got {
        Typed::Color(c) => want
            .get("color")
            .and_then(Value::as_str)
            .map(|text| {
                let v: Vec<f32> = text.split_whitespace().map(|x| x.parse().unwrap()).collect();
                close(*c, Color { r: v[0], g: v[1], b: v[2], a: v[3] })
            })
            .unwrap_or(false),
        Typed::Inherit => raw.is_empty() || raw == "currentColor" || raw == "inherit",
        Typed::Length(Length::Em(em)) => raw
            .strip_suffix("em")
            .and_then(|n| n.parse::<f32>().ok())
            .is_some_and(|n| (n - em).abs() < 1e-4),
        Typed::Length(Length::Px(px)) | Typed::Number(px) => {
            !raw.ends_with("em") && (near(*px, number("px")) || near(*px, number("number")))
        }
        Typed::Edges(edges) => match want.get("edges").and_then(Value::as_str) {
            Some(text) => {
                let v: Vec<f32> = text.split_whitespace().map(|x| x.parse().unwrap()).collect();
                edges.at(16.).iter().zip(&v).all(|(a, b)| (a - b).abs() <= 0.01)
            }
            None => edges.at(16.).iter().all(|a| near(*a, number("px"))),
        },
        Typed::Text(text) => {
            let words = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
            words(text) == words(raw)
        }
    }
}

/// Where the old cascade could not read a value (`initial`, an undefined
/// host variable, an unregistered ratio) and silently kept Neutral's.
/// po-theme follows the theme there, as the TypeScript app did.
const FELL_BACK: [&str; 7] = [
    "--po-md-selection-inactive-bg",
    "--po-selection-background",
    "--po-selection-inactive-background",
    "--po-editable-table-border",
    "--po-editable-table-cell-border",
    "--po-editable-table-header-background",
    "--po-editable-table-sticky-header-background",
];

#[test]
fn document_sections_resolve_as_the_golden_sample() {
    let golden_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/themes/golden/documents");
    let registry = Registry::builtin();
    let read = |id: &str| -> Value {
        serde_json::from_str(&std::fs::read_to_string(golden_dir.join(format!("{id}.json"))).unwrap()).unwrap()
    };
    let neutral = read(po_theme::NEUTRAL);
    let mut differences = Vec::new();
    let mut fixed = 0;
    for (id, _, _) in SOURCES {
        let golden = read(id);
        for dark in [false, true] {
            let resolved = registry.resolve(id, Appearance::from_dark(dark)).0;
            let mode = if dark { "dark" } else { "light" };
            for (scale, name) in [(Scale::Small, "small"), (Scale::Medium, "medium"), (Scale::Large, "large")] {
                let variant = format!("{mode}/{name}");
                let markdown = resolved.markdown.clone().at(scale).fields();
                let markdown = markdown
                    .into_iter()
                    .map(|(field, value)| ("markdown", format!("--po-md-{}", field.replace('_', "-")), value));
                let table = resolved
                    .table
                    .fields()
                    .into_iter()
                    .map(|(field, value)| ("csv", table_name(field).to_owned(), value));
                for (host, token, value) in markdown.chain(table) {
                    let want = &golden[host][&variant][&token];
                    if paints_like(&value, want) {
                        continue;
                    }
                    if FELL_BACK.contains(&token.as_str()) && *want == neutral[host][&variant][&token] {
                        fixed += 1;
                        continue;
                    }
                    differences.push(format!("{id} {variant} {token}: want {want} got {value:?}"));
                }
            }
        }
    }
    assert!(differences.is_empty(), "{} differences:\n{}", differences.len(), differences.join("\n"));
    assert_eq!(fixed, 96, "values that now follow their theme");
}
