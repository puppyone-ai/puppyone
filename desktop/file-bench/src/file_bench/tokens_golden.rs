//! Golden sample of the Markdown and CSV viewers' tokens under every
//! built-in theme, mode and text size, taken from the CSS pipeline (the
//! Chromium-resolved Neutral snapshot plus each theme's cascade) before the
//! move to JSON themes. Whatever replaces it must reproduce these values.
//!
//! `PUPPYONE_UPDATE_THEME_GOLDEN=1` rewrites
//! `fixtures/themes/golden/documents/<theme id>.json`.
use super::*;
use serde_json::{Map, Value, json};
use std::path::PathBuf;

/// A colour channel may move this much (about half of one 8-bit step).
const COLOR_TOLERANCE: f64 = 0.002;
/// Lengths and numbers may move this much.
const LENGTH_TOLERANCE: f64 = 0.01;

const SCALES: [Scale; 3] = [Scale::Small, Scale::Medium, Scale::Large];

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/themes/golden/documents")
}

fn round(v: f32) -> f64 {
    (f64::from(v) * 10_000.).round() / 10_000.
}

/// `"a b c d"`, each rounded to four decimals.
fn numbers(values: &[f32]) -> Value {
    let parts: Vec<String> = values.iter().map(|v| round(*v).to_string()).collect();
    Value::String(parts.join(" "))
}

fn token(t: &Token) -> Value {
    let mut out = Map::new();
    out.insert("raw".into(), Value::String(t.raw.trim().to_owned()));
    if let Some(c) = t.color.as_deref().and_then(parse_color) {
        out.insert("color".into(), numbers(&[c.r, c.g, c.b, c.a]));
    }
    if let Some(px) = t.px {
        out.insert("px".into(), json!(round(px)));
    }
    if let Some(n) = t.number {
        out.insert("number".into(), json!(round(n)));
    }
    if let Some(e) = t.edges {
        out.insert("edges".into(), numbers(&e));
    }
    Value::Object(out)
}

fn tokens(t: &Tokens) -> Value {
    let mut names: Vec<&String> = t.map.keys().collect();
    names.sort();
    let mut out = Map::new();
    for name in names {
        out.insert(name.clone(), token(&t.map[name]));
    }
    out.insert("@scrollbar-gutter".into(), json!(round(t.scrollbar_gutter)));
    Value::Object(out)
}

/// One theme's sample: viewer → `<mode>/<size>` → token → value.
fn sample(id: &str) -> Value {
    crate::theme::set_pack(id);
    let mut markdown = Map::new();
    let mut csv = Map::new();
    for dark in [false, true] {
        for scale in SCALES {
            markdown.insert(key(dark, scale), tokens(Tokens::get(dark, scale)));
            csv.insert(key(dark, scale), tokens(Tokens::csv(dark, scale)));
        }
    }
    crate::theme::set_pack(crate::theme::DEFAULT_PACK);
    json!({ "markdown": markdown, "csv": csv })
}

fn numbers_close(a: &Value, b: &Value, tolerance: f64) -> bool {
    let parse = |v: &Value| -> Vec<f64> {
        match v {
            Value::String(s) => s.split_whitespace().map(|n| n.parse().unwrap_or(f64::NAN)).collect(),
            other => other.as_f64().into_iter().collect(),
        }
    };
    let (a, b) = (parse(a), parse(b));
    !a.is_empty() && a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| (x - y).abs() <= tolerance)
}

/// Whether `got` paints like `want`: typed values within tolerance; the raw
/// text matters only where nothing is typed or it carries an `em` length
/// (resolved per element against its font size).
fn same(want: &Value, got: &Value) -> bool {
    let typed = ["color", "px", "number", "edges"];
    for field in typed {
        let tolerance = if field == "color" { COLOR_TOLERANCE } else { LENGTH_TOLERANCE };
        match (want.get(field), got.get(field)) {
            (None, None) => {}
            (Some(w), Some(g)) if numbers_close(w, g, tolerance) => {}
            _ => return false,
        }
    }
    let raw = |v: &Value| v.get("raw").and_then(Value::as_str).unwrap_or_default().to_owned();
    let untyped = typed.iter().all(|f| want.get(*f).is_none());
    let em = raw(want).ends_with("em") && !raw(want).ends_with("rem");
    !(untyped || em) || raw(want) == raw(got)
}

fn differences(id: &str, want: &Value, got: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for viewer in ["markdown", "csv"] {
        let Some(variants) = want[viewer].as_object() else { continue };
        for (variant, want_tokens) in variants {
            let Some(want_tokens) = want_tokens.as_object() else { continue };
            for (name, w) in want_tokens {
                let g = &got[viewer][variant][name];
                if name.starts_with('@') {
                    if !numbers_close(w, g, LENGTH_TOLERANCE) {
                        out.push(format!("{id} {viewer} {variant} {name}: {w} -> {g}"));
                    }
                } else if g.is_null() {
                    out.push(format!("{id} {viewer} {variant} {name}: missing"));
                } else if !same(w, g) {
                    out.push(format!("{id} {viewer} {variant} {name}: {w} -> {g}"));
                }
            }
        }
    }
    out
}

#[test]
fn built_in_document_tokens_match_the_golden_sample() {
    let update = std::env::var_os("PUPPYONE_UPDATE_THEME_GOLDEN").is_some();
    let ids: Vec<String> = crate::theme::pack_choices().map(|(id, _)| id.to_owned()).collect();
    let mut diff = Vec::new();
    for id in &ids {
        let got = sample(id);
        let path = golden_dir().join(format!("{id}.json"));
        if update {
            std::fs::create_dir_all(golden_dir()).unwrap();
            std::fs::write(&path, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap();
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{}: {e} (PUPPYONE_UPDATE_THEME_GOLDEN=1 writes it)", path.display()));
        let want: Value = serde_json::from_str(&text).unwrap();
        diff.extend(differences(id, &want, &got));
    }
    assert!(diff.is_empty(), "{} differences:\n{}", diff.len(), diff.join("\n"));
}
