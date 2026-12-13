//! CSS themes of earlier versions, for one release: `reader` reads one the
//! way the product did, and [`family`] turns it into a po-theme family —
//! what the theme states, resolved to values under its own cascade. A
//! Markdown or table value written as a formula over other values (`var()`)
//! is left to po-theme's rules, which carry the product's own. Everything
//! here, `neutral.css` and `markdown-contract.json` included, goes away
//! with the conversion.
mod compiler;
pub mod contract;
mod css;
mod named_colors;
mod palette;
pub mod reader;
mod value;

use compiler::APPLICATION_COLOR_TOKENS;
use contract::Mode;
use po_theme::{
    Appearance, Color, Edges, Family, Kind, Length, Markdown, Table, Value as Typed,
    file::ThemeEntry, tokens::style_index,
};
use std::collections::HashMap;

/// The table section's keys under their CSS names (`csvTokenMap`).
const TABLE_NAMES: [(&str, &str); 12] = [
    ("--po-csv-surface-background", "surface.background"),
    ("--po-csv-surface-color", "surface.color"),
    ("--po-csv-selection-bg", "selection.bg"),
    ("--po-csv-selection-inactive-bg", "selection.inactive.bg"),
    ("--po-editable-table-background", "background"),
    ("--po-editable-table-border", "border"),
    ("--po-editable-table-cell-border", "cell.border"),
    ("--po-editable-table-header-background", "header.background"),
    (
        "--po-editable-table-sticky-header-background",
        "sticky.header.background",
    ),
    (
        "--csv-table-record-index-background",
        "record.index.background",
    ),
    ("--po-editable-table-cell-focus-ring", "cell.focus.ring"),
    ("--po-editable-table-radius", "radius"),
];

/// `theme` as a family: one theme per mode it supports.
pub fn family(theme: &reader::Theme) -> Family {
    let themes = [(Mode::Light, false), (Mode::Dark, true)]
        .into_iter()
        .filter(|(mode, _)| theme.modes.contains(mode))
        .map(|(_, dark)| entry(theme, dark))
        .collect();
    Family {
        id: theme.id.clone(),
        name: theme.name.clone(),
        author: theme.author.clone(),
        themes,
    }
}

fn entry(theme: &reader::Theme, dark: bool) -> ThemeEntry {
    let mode = usize::from(dark);
    let block = |target: &Option<[Vec<(String, String)>; 2]>| {
        target.as_ref().map(|t| t[mode].clone()).unwrap_or_default()
    };
    ThemeEntry {
        appearance: Appearance::from_dark(dark),
        inherits: None,
        style: style(&block(&theme.application), dark),
        markdown: section(&block(&theme.markdown), Markdown::KEYS, dark, |name| {
            name.strip_prefix("--po-md-").map(|k| k.replace('-', "."))
        }),
        table: section(&block(&theme.csv), Table::KEYS, dark, |name| {
            TABLE_NAMES
                .iter()
                .find(|(css, _)| *css == name)
                .map(|(_, key)| (*key).to_owned())
        }),
    }
}

/// Every application colour the theme states, resolved over Neutral the
/// way the CSS cascade did.
fn style(declared: &[(String, String)], dark: bool) -> Vec<(usize, Color)> {
    let (neutral_light, neutral_dark) = palette::neutral();
    let mut vars: HashMap<&str, &str> = HashMap::new();
    for (k, v) in neutral_light
        .iter()
        .chain(if dark { &neutral_dark[..] } else { &[] })
        .chain(declared)
    {
        vars.insert(k, v);
    }
    let mut out: Vec<(usize, Color)> = Vec::new();
    for (name, _) in declared {
        if !APPLICATION_COLOR_TOKENS.contains(&name.as_str()) {
            continue;
        }
        let short = name.trim_start_matches("--po-");
        let Some(index) = style_index(&short.replace('-', ".")) else {
            continue;
        };
        let Some(color) = palette::resolve(&vars, short, dark).and_then(|css| color(&css, dark))
        else {
            continue;
        };
        out.retain(|(i, _)| *i != index);
        out.push((index, color));
    }
    out
}

/// A document section's literal values; formulas follow po-theme's rules.
fn section(
    declared: &[(String, String)],
    keys: &[(&str, Kind)],
    dark: bool,
    key: impl Fn(&str) -> Option<String>,
) -> Vec<(usize, Typed)> {
    let mut out: Vec<(usize, Typed)> = Vec::new();
    for (name, css) in declared {
        let Some(index) = key(name).and_then(|k| keys.iter().position(|(n, _)| *n == k)) else {
            continue;
        };
        let Some(value) = literal(keys[index].1, css, dark) else {
            continue;
        };
        out.retain(|(i, _)| *i != index);
        out.push((index, value));
    }
    out
}

/// `css` as a value of `kind`, if it is a literal.
fn literal(kind: Kind, css: &str, dark: bool) -> Option<Typed> {
    let css = css.trim();
    if css.contains("var(") {
        return None;
    }
    let inherit = matches!(css, "inherit" | "currentColor" | "currentcolor");
    match kind {
        Kind::Color => color(css, dark).map(Typed::Color),
        Kind::ColorOrInherit if inherit => Some(Typed::Inherit),
        Kind::ColorOrInherit => color(css, dark).map(Typed::Color),
        Kind::Length => Length::parse(css).map(Typed::Length),
        Kind::LengthOrInherit if inherit => Some(Typed::Inherit),
        Kind::LengthOrInherit => Length::parse(css).map(Typed::Length),
        Kind::Number => css.parse().ok().map(Typed::Number),
        Kind::Edges => Edges::parse(css).map(Typed::Edges),
        Kind::Text => Some(Typed::Text(css.to_owned())),
    }
}

/// A CSS colour (hex, `rgb()`, a keyword, `color-mix()` of literals).
fn color(css: &str, dark: bool) -> Option<Color> {
    let [r, g, b, a] = value::color(&value::tokenize(css)?, dark)?;
    Some(Color {
        r: (r / 255.) as f32,
        g: (g / 255.) as f32,
        b: (b / 255.) as f32,
        a: a as f32,
    })
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn theme(
        application: &[(&str, &str)],
        markdown: &[(&str, &str)],
        csv: &[(&str, &str)],
    ) -> reader::Theme {
        let block = |decls: &[(&str, &str)]| {
            let list: Vec<(String, String)> = decls
                .iter()
                .map(|(k, v)| ((*k).into(), (*v).into()))
                .collect();
            Some([list.clone(), list])
        };
        reader::Theme {
            id: "user.paper".into(),
            name: "Paper".into(),
            version: "1.0.0".into(),
            author: None,
            modes: vec![Mode::Light],
            targets: Vec::new(),
            compatible_root_theme_ids: Vec::new(),
            source: reader::Source::LocalCss,
            application: block(application),
            markdown: block(markdown),
            csv: block(csv),
        }
    }

    #[test]
    fn an_installed_css_theme_reads_as_a_family_of_literals() {
        let family = family(&theme(
            &[("--po-accent", "rgb(10, 120, 200)"), ("--po-text", "#222")],
            &[
                ("--po-md-h1-size-medium", "28px"),
                ("--po-md-list-inset", ".5em"),
                ("--po-md-link-color", "var(--po-accent)"),
                ("--po-md-inline-code-color", "currentColor"),
            ],
            &[("--po-csv-surface-background", "#fffdf7")],
        ));
        assert_eq!(family.themes.len(), 1, "light only");
        let light = &family.themes[0];
        let accent = style_index("accent").unwrap();
        assert!(
            light
                .style
                .iter()
                .any(|(i, c)| *i == accent && (c.b - 200. / 255.).abs() < 1e-6)
        );
        let md = |key: &str| {
            let index = Markdown::KEYS.iter().position(|(k, _)| *k == key).unwrap();
            light
                .markdown
                .iter()
                .find(|(i, _)| *i == index)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(md("h1.size.medium"), Some(Typed::Length(Length::Px(28.))));
        assert_eq!(md("list.inset"), Some(Typed::Length(Length::Em(0.5))));
        assert_eq!(md("link.color"), None, "a formula follows po-theme's rule");
        assert_eq!(md("inline.code.color"), Some(Typed::Inherit));
        assert_eq!(light.table.len(), 1);
    }
}
