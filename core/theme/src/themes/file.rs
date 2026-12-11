//! Theme files: one family per JSON file, holding a light and/or a dark
//! theme. Reading never rejects a whole file for one bad entry: each
//! problem becomes a [`Diagnostic`] and the rest of the file still counts.
//!
//! ```json
//! {
//!   "$schema": "https://puppyone.app/schema/theme/v1.json",
//!   "id": "user.peach-ranch",
//!   "name": "Peach Ranch",
//!   "themes": [{
//!     "appearance": "light",
//!     "inherits": "default.warm",
//!     "palette": { "leaf": "#4f9a40" },
//!     "style": { "text.muted": "#6b7262", "accent": "leaf" }
//!   }]
//! }
//! ```
use crate::{
    color::Color,
    markdown::Markdown,
    table::Table,
    tokens,
    value::{Kind, Value as Typed},
};
use serde_json::{Map, Value};

/// Light or dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    pub fn from_dark(dark: bool) -> Self {
        if dark { Self::Dark } else { Self::Light }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

/// One theme of a family: what it sets for one appearance.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeEntry {
    pub appearance: Appearance,
    /// A family id whose theme of the same appearance this one builds on.
    pub inherits: Option<String>,
    /// The colours it sets, by [`tokens::STYLE_KEYS`] index.
    pub style: Vec<(usize, Color)>,
    /// `(index in Markdown::KEYS, value)`.
    pub markdown: Vec<(usize, Typed)>,
    /// `(index in Table::KEYS, value)`.
    pub table: Vec<(usize, Typed)>,
}

/// A theme file.
#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub id: String,
    pub name: String,
    pub author: Option<String>,
    pub themes: Vec<ThemeEntry>,
}

impl Family {
    /// Its theme for `appearance`, if it has one.
    pub fn theme(&self, appearance: Appearance) -> Option<&ThemeEntry> {
        self.themes.iter().find(|t| t.appearance == appearance)
    }
}

/// What is wrong at one place in a theme file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Where: `themes[0].style.text.muted`.
    pub path: String,
    pub problem: Problem,
}

/// The kinds of problem a theme file can have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Not JSON, or not an object at the top.
    NotJson(String),
    /// A required field is missing or has the wrong type.
    Required(&'static str),
    /// A field the format does not have (ignored).
    UnknownField,
    /// A key not in the section's token table (ignored).
    UnknownKey,
    /// Not a value of the kind the key holds (ignored); for a colour,
    /// neither a `#hex` colour nor a palette name.
    BadValue(Kind, String),
    /// `appearance` is not `light` or `dark` (the theme is ignored).
    BadAppearance(String),
    /// A second theme for the same appearance (ignored).
    DuplicateAppearance,
    /// `inherits` names no known family, or one without this appearance.
    UnknownInherits(String),
    /// `inherits` goes round in a circle or too deep.
    InheritsLoop(String),
}

/// Read one theme file. `Err` only when nothing usable is in it.
pub fn parse(text: &str) -> Result<(Family, Vec<Diagnostic>), Diagnostic> {
    let root = match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => map,
        Ok(_) => return Err(at("", Problem::NotJson("not an object".into()))),
        Err(e) => return Err(at("", Problem::NotJson(e.to_string()))),
    };
    let mut diagnostics = Vec::new();
    let string = |key: &'static str| root.get(key).and_then(Value::as_str).map(str::to_owned);
    let Some(id) = string("id").filter(|s| !s.trim().is_empty()) else {
        return Err(at("id", Problem::Required("id")));
    };
    let name = string("name").unwrap_or_else(|| {
        diagnostics.push(at("name", Problem::Required("name")));
        id.clone()
    });
    for key in root.keys() {
        if !matches!(key.as_str(), "$schema" | "id" | "name" | "author" | "themes") {
            diagnostics.push(at(key, Problem::UnknownField));
        }
    }
    let mut themes: Vec<ThemeEntry> = Vec::new();
    match root.get("themes") {
        Some(Value::Array(list)) => {
            for (i, item) in list.iter().enumerate() {
                let path = format!("themes[{i}]");
                let Some(theme) = item.as_object() else {
                    diagnostics.push(at(&path, Problem::Required("theme object")));
                    continue;
                };
                if let Some(entry) = parse_theme(theme, &path, &mut diagnostics) {
                    if themes.iter().any(|t| t.appearance == entry.appearance) {
                        diagnostics.push(at(&format!("{path}.appearance"), Problem::DuplicateAppearance));
                    } else {
                        themes.push(entry);
                    }
                }
            }
        }
        _ => diagnostics.push(at("themes", Problem::Required("themes"))),
    }
    let family = Family {
        id,
        name,
        author: string("author"),
        themes,
    };
    Ok((family, diagnostics))
}

fn parse_theme(theme: &Map<String, Value>, path: &str, diagnostics: &mut Vec<Diagnostic>) -> Option<ThemeEntry> {
    for key in theme.keys() {
        if !matches!(key.as_str(), "appearance" | "inherits" | "palette" | "style" | "markdown" | "table") {
            diagnostics.push(at(&format!("{path}.{key}"), Problem::UnknownField));
        }
    }
    let appearance = match theme.get("appearance").and_then(Value::as_str) {
        Some("light") => Appearance::Light,
        Some("dark") => Appearance::Dark,
        Some(other) => {
            diagnostics.push(at(&format!("{path}.appearance"), Problem::BadAppearance(other.into())));
            return None;
        }
        None => {
            diagnostics.push(at(&format!("{path}.appearance"), Problem::Required("appearance")));
            return None;
        }
    };
    let mut palette: Vec<(String, Color)> = Vec::new();
    if let Some(Value::Object(names)) = theme.get("palette") {
        for (name, value) in names {
            match value.as_str().and_then(Color::parse_hex) {
                Some(color) => palette.push((name.clone(), color)),
                None => diagnostics.push(at(
                    &format!("{path}.palette.{name}"),
                    Problem::BadValue(Kind::Color, value.to_string()),
                )),
            }
        }
    }
    let mut style = Vec::new();
    if let Some(Value::Object(keys)) = theme.get("style") {
        for (key, value) in keys {
            let here = format!("{path}.style.{key}");
            let Some(index) = tokens::style_index(key) else {
                diagnostics.push(at(&here, Problem::UnknownKey));
                continue;
            };
            let text = value.as_str().unwrap_or_default();
            let color = Color::parse_hex(text)
                .or_else(|| palette.iter().find(|(n, _)| n == text).map(|(_, c)| *c));
            match color {
                Some(color) => style.push((index, color)),
                None => diagnostics.push(at(&here, Problem::BadValue(Kind::Color, value.to_string()))),
            }
        }
    }
    let markdown = section(theme, path, "markdown", Markdown::KEYS, &palette, diagnostics);
    let table = section(theme, path, "table", Table::KEYS, &palette, diagnostics);
    Some(ThemeEntry {
        appearance,
        inherits: theme.get("inherits").and_then(Value::as_str).map(str::to_owned),
        style,
        markdown,
        table,
    })
}

/// A document section's values, by index in `keys`.
fn section(
    theme: &Map<String, Value>,
    path: &str,
    name: &str,
    keys: &[(&str, Kind)],
    palette: &[(String, Color)],
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<(usize, Typed)> {
    let Some(Value::Object(values)) = theme.get(name) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (key, value) in values {
        let here = format!("{path}.{name}.{key}");
        let Some(index) = keys.iter().position(|(k, _)| k == key) else {
            diagnostics.push(at(&here, Problem::UnknownKey));
            continue;
        };
        let kind = keys[index].1;
        match kind.read(value, palette) {
            Some(typed) => out.push((index, typed)),
            None => diagnostics.push(at(&here, Problem::BadValue(kind, value.to_string()))),
        }
    }
    out
}

fn at(path: &str, problem: Problem) -> Diagnostic {
    Diagnostic {
        path: path.to_owned(),
        problem,
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn a_family_reads_with_its_palette_and_reports_what_it_ignores() {
        let (family, diagnostics) = parse(
            r##"{
              "$schema": "https://puppyone.app/schema/theme/v1.json",
              "id": "user.peach", "name": "Peach",
              "themes": [{
                "appearance": "light", "inherits": "default.warm",
                "palette": { "leaf": "#4f9a40" },
                "style": { "accent": "leaf", "text.muted": "#6b7262", "text.mutd": "#000", "sidebar": "red" }
              }, { "appearance": "light" }],
              "colour": 1
            }"##,
        )
        .unwrap();
        assert_eq!(family.id, "user.peach");
        let light = family.theme(Appearance::Light).unwrap();
        assert_eq!(light.inherits.as_deref(), Some("default.warm"));
        let accent = tokens::style_index("accent").unwrap();
        assert!(light.style.contains(&(accent, Color::parse_hex("#4f9a40").unwrap())));
        assert_eq!(light.style.len(), 2);
        let paths: Vec<(&str, &Problem)> = diagnostics.iter().map(|d| (d.path.as_str(), &d.problem)).collect();
        assert_eq!(
            paths,
            vec![
                ("colour", &Problem::UnknownField),
                ("themes[0].style.text.mutd", &Problem::UnknownKey),
                ("themes[0].style.sidebar", &Problem::BadValue(Kind::Color, "\"red\"".into())),
                ("themes[1].appearance", &Problem::DuplicateAppearance),
            ]
        );
    }

    #[test]
    fn a_file_without_an_id_is_not_a_theme() {
        assert_eq!(parse(r#"{"themes": []}"#).unwrap_err().problem, Problem::Required("id"));
        assert!(matches!(parse("nope").unwrap_err().problem, Problem::NotJson(_)));
    }
}
