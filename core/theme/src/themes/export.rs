//! What other runtimes receive: web content's `--po-*` values and the JSON
//! Schema that editors and Agents check theme files against.
use crate::{
    markdown::Markdown,
    table::Table,
    tokens::{STYLE_KEYS, Style, css_var},
    value::Kind,
};
use serde_json::{Map, Value, json};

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

/// The JSON Schema of a theme file (`assets/themes/schema/v1.json`).
pub fn schema() -> Value {
    let color = json!({ "$ref": "#/$defs/color" });
    let style: Map<String, Value> = STYLE_KEYS.iter().map(|k| ((*k).to_owned(), color.clone())).collect();
    let section = |keys: &[(&str, Kind)]| -> Value {
        Value::Object(keys.iter().map(|(k, kind)| ((*k).to_owned(), kind.schema())).collect())
    };
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "https://puppyone.app/schema/theme/v1.json",
        "title": "PuppyOne theme",
        "type": "object",
        "required": ["id", "name", "themes"],
        "additionalProperties": false,
        "properties": {
            "$schema": { "type": "string" },
            "id": { "type": "string", "minLength": 1, "description": "Unique id, e.g. user.peach-ranch" },
            "name": { "type": "string", "description": "Shown in Settings › Appearance" },
            "author": { "type": "string" },
            "themes": {
                "type": "array",
                "minItems": 1,
                "maxItems": 2,
                "items": {
                    "type": "object",
                    "required": ["appearance"],
                    "additionalProperties": false,
                    "properties": {
                        "appearance": { "enum": ["light", "dark"] },
                        "inherits": { "type": "string", "description": "Id of a theme this one builds on" },
                        "palette": {
                            "type": "object",
                            "description": "Named colours the style can use by name",
                            "additionalProperties": { "$ref": "#/$defs/hex" }
                        },
                        "style": {
                            "type": "object",
                            "description": "Colours; anything left out comes from the inherited theme",
                            "additionalProperties": false,
                            "properties": Value::Object(style)
                        },
                        "markdown": {
                            "type": "object",
                            "description": "How Markdown documents read: colours, lengths (a number of px or \"0.25em\"), weights, fonts. A key ending in .small/.medium/.large is a size at that text scale",
                            "additionalProperties": false,
                            "properties": section(Markdown::KEYS)
                        },
                        "table": {
                            "type": "object",
                            "description": "How tables (CSV) read",
                            "additionalProperties": false,
                            "properties": section(Table::KEYS)
                        }
                    }
                }
            }
        },
        "$defs": {
            "hex": {
                "type": "string",
                "pattern": "^#([0-9a-fA-F]{3}|[0-9a-fA-F]{4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$"
            },
            "color": {
                "type": "string",
                "description": "#rgb, #rgba, #rrggbb, #rrggbbaa, or a palette name"
            },
            "length": {
                "description": "A number of px, or a string with px or em (\"0.25em\" is a quarter of the text size)",
                "anyOf": [
                    { "type": "number" },
                    { "type": "string", "pattern": "^\\s*-?(\\d+\\.?\\d*|\\.\\d+)(px|em)?\\s*$" }
                ]
            },
            "edges": {
                "description": "Padding like CSS: one to four lengths, top right bottom left (\"12px 14px\")",
                "anyOf": [
                    { "type": "number" },
                    { "type": "string", "pattern": "^\\s*(-?(\\d+\\.?\\d*|\\.\\d+)(px|em)?\\s*){1,4}$" }
                ]
            }
        }
    })
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use std::path::PathBuf;

    /// `assets/themes/schema/v1.json` is this schema;
    /// `PUPPYONE_UPDATE_THEME_SCHEMA=1` rewrites it.
    #[test]
    fn the_shipped_schema_is_the_token_tables() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/themes/schema/v1.json");
        let text = serde_json::to_string_pretty(&schema()).unwrap() + "\n";
        if std::env::var_os("PUPPYONE_UPDATE_THEME_SCHEMA").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &text).unwrap();
        }
        let shipped = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(shipped == text, "stale {}: PUPPYONE_UPDATE_THEME_SCHEMA=1 rewrites it", path.display());
    }

    #[test]
    fn web_content_gets_every_colour_under_its_css_name() {
        let style = crate::Registry::builtin().resolve(crate::NEUTRAL, crate::Appearance::Light).0.style;
        let tokens = css_tokens(&style);
        assert_eq!(tokens.len(), STYLE_KEYS.len());
        let muted = tokens.iter().find(|(n, _)| n == "text-muted").unwrap();
        assert_eq!(muted.1, style.text_muted.to_css());
    }
}
