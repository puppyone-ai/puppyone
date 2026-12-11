//! Golden sample of the Markdown and CSV viewers' tokens under every
//! built-in theme, mode and text size, taken from the CSS pipeline (the
//! Chromium-resolved Neutral snapshot plus each theme's cascade) before the
//! move to JSON themes. Whatever replaces it must reproduce these values,
//! except [`FOLLOW_THE_THEME`].
//!
//! `PUPPYONE_UPDATE_THEME_GOLDEN=1` rewrites
//! `fixtures/themes/golden/documents/<theme id>.json`.
use super::*;
use po_theme::Length;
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

fn color(c: Rgba) -> Value {
    json!({ "raw": "", "color": numbers(&[c.r, c.g, c.b, c.a]) })
}

fn length(l: Length) -> Value {
    match l {
        Length::Px(px) => json!({ "raw": format!("{}px", round(px)), "px": round(px) }),
        Length::Em(em) => json!({ "raw": format!("{}em", round(em)), "px": round(em * 16.) }),
    }
}

fn number(n: f32) -> Value {
    json!({ "raw": round(n).to_string(), "number": round(n) })
}

fn text(t: &str) -> Value {
    json!({ "raw": t })
}

fn edges_value(e: po_theme::Edges) -> Value {
    json!({ "raw": "", "edges": numbers(&e.at(16.)) })
}

/// A resolved section value as the sample records it.
fn typed(value: &po_theme::Value, inherit: &str) -> Value {
    match value {
        po_theme::Value::Color(c) => color(rgba(*c)),
        po_theme::Value::Length(l) => length(*l),
        po_theme::Value::Number(n) => number(*n),
        po_theme::Value::Edges(e) => edges_value(*e),
        po_theme::Value::Text(t) => text(t),
        po_theme::Value::Inherit => text(inherit),
    }
}

/// What one viewer reads, under the names the CSS pipeline gave it.
fn tokens(t: &Tokens, host: &str, dark: bool, scale: Scale) -> Value {
    let mut out = Map::new();
    let mut put = |name: &str, value: Value| {
        out.insert(name.to_owned(), value);
    };
    let s = &t.style;
    for (name, c) in [
        ("--po-editor-bg", s.surface_editor),
        ("--po-accent", s.accent),
        ("--po-control", s.control),
        ("--po-text", s.text),
        ("--po-text-muted", s.text_muted),
    ] {
        put(name, color(c));
    }
    let e = &t.editable;
    for (name, c) in [
        ("border", e.border),
        ("cell-border", e.cell_border),
        ("structure-background", e.structure_background),
        ("structure-hover-background", e.structure_hover_background),
        ("structure-hover-border", e.structure_hover_border),
        ("structure-hover-color", e.structure_hover_color),
        ("cell-focus-ring", e.focus_ring),
        ("selection-border", e.selection_border),
        ("handle-border", e.handle_border),
        ("handle-color", e.handle_color),
        ("header-color", e.header_color),
        ("body-color", e.body_color),
        ("sticky-header-background", e.sticky_header_background),
    ] {
        put(&format!("--po-editable-table-{name}"), color(c));
    }
    put("--po-editable-table-radius", length(e.radius));
    put("--po-editable-table-font-size", length(e.font_size));
    put(
        "--po-editable-table-cell-padding",
        edges_value(e.cell_padding),
    );
    for (name, px) in [
        ("row-min-height", e.row_min_height),
        ("handle-gutter", e.handle_gutter),
        ("action-gutter", e.action_gutter),
        ("selection-stroke", e.selection_stroke),
    ] {
        put(
            &format!("--po-editable-table-{name}"),
            length(Length::Px(px)),
        );
    }
    put(
        "--po-editable-table-header-font-weight",
        number(e.header_font_weight),
    );
    put("--po-editable-table-line-height", number(e.line_height));
    if host == "markdown" {
        let theme = crate::theme::resolved(dark);
        for (field, value) in theme.markdown.clone().at(theme_scale(scale)).fields() {
            let inherit = if field.ends_with("color") {
                "currentColor"
            } else {
                ""
            };
            put(
                &format!("--po-md-{}", field.replace('_', "-")),
                typed(&value, inherit),
            );
        }
        put("--po-canvas", color(s.canvas));
        put("--cm-md-block-hover-ring", color(t.block_hover_ring));
        put("--cm-md-block-selected-ring", color(t.block_selected_ring));
        put("--po-editor-content-font", text(&t.md.content_font));
        put(
            "--po-markdown-editor-gutter-min",
            length(Length::Px(t.gutter_min)),
        );
        put(
            "--po-markdown-editor-text-width",
            length(Length::Px(t.text_width)),
        );
    } else {
        for (name, c) in [
            ("--po-border", s.border),
            ("--po-selected", s.selected),
            ("--po-shadow", s.shadow),
            ("--po-text-disabled", s.text_disabled),
            ("--po-text-subtle", s.text_subtle),
            ("--po-csv-link-color", s.accent),
            ("--po-csv-surface-background", t.table.surface_background),
            ("--po-csv-surface-color", t.table.surface_color),
            ("--po-selection-background", t.table.selection_bg),
            (
                "--po-selection-inactive-background",
                t.table.selection_inactive_bg,
            ),
            (
                "--csv-table-record-index-background",
                t.table.record_index_background,
            ),
        ] {
            put(name, color(c));
        }
        put(
            "--csv-table-record-index-width",
            length(Length::Px(e.row_min_height)),
        );
        put(
            "--po-text-size-content",
            length(Length::Px(t.text_size_content)),
        );
        put(
            "--po-control-size-tight",
            length(Length::Px(t.control_size_tight)),
        );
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
            let variant = format!(
                "{}/{}",
                if dark { "dark" } else { "light" },
                match scale {
                    Scale::Small => "small",
                    Scale::Medium => "medium",
                    Scale::Large => "large",
                }
            );
            markdown.insert(
                variant.clone(),
                tokens(Tokens::get(dark, scale), "markdown", dark, scale),
            );
            csv.insert(
                variant,
                tokens(Tokens::csv(dark, scale), "csv", dark, scale),
            );
        }
    }
    crate::theme::set_pack(crate::theme::DEFAULT_PACK);
    json!({ "markdown": markdown, "csv": csv })
}

fn numbers_close(a: &Value, b: &Value, tolerance: f64) -> bool {
    let parse = |v: &Value| -> Vec<f64> {
        match v {
            Value::String(s) => s
                .split_whitespace()
                .map(|n| n.parse().unwrap_or(f64::NAN))
                .collect(),
            other => other.as_f64().into_iter().collect(),
        }
    };
    let (a, b) = (parse(a), parse(b));
    !a.is_empty() && a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| (x - y).abs() <= tolerance)
}

/// Whether `got` paints like `want`: a colour within tolerance; a length or
/// number by value (`0` may be either); padding edge by edge (one length
/// for all four); an `em` length by its factor; text by its words.
fn same(want: &Value, got: &Value) -> bool {
    let raw = |v: &Value| {
        v.get("raw")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let em = |v: &Value| {
        let r = raw(v);
        r.strip_suffix("em")
            .filter(|n| !n.ends_with('r'))
            .and_then(|n| n.parse::<f64>().ok())
    };
    if let Some(w) = want.get("color") {
        return got
            .get("color")
            .is_some_and(|g| numbers_close(w, g, COLOR_TOLERANCE));
    }
    if let Some(w) = want.get("edges") {
        return match got.get("edges") {
            Some(g) => numbers_close(w, g, LENGTH_TOLERANCE),
            None => false,
        };
    }
    if let Some(factor) = em(want) {
        return em(got).is_some_and(|g| (g - factor).abs() < 1e-4);
    }
    let scalar = |v: &Value| v.get("px").or_else(|| v.get("number")).cloned();
    if let Some(w) = scalar(want) {
        if let Some(e) = got.get("edges") {
            // One length written for all four edges.
            return numbers_close(&json!(format!("{w} {w} {w} {w}")), e, LENGTH_TOLERANCE);
        }
        return scalar(got).is_some_and(|g| numbers_close(&w, &g, LENGTH_TOLERANCE));
    }
    let words = |t: String| t.split_whitespace().collect::<Vec<_>>().join(" ");
    words(raw(want)) == words(raw(got))
}

/// Values the CSS pipeline left at Neutral's (its cascade dropped a value
/// it could not parse) and that now follow the theme, as TS painted them.
const FOLLOW_THE_THEME: [&str; 7] = [
    "--po-md-selection-inactive-bg",
    "--po-selection-background",
    "--po-selection-inactive-background",
    "--po-editable-table-border",
    "--po-editable-table-cell-border",
    "--po-editable-table-handle-border",
    "--po-editable-table-sticky-header-background",
];

fn differences(id: &str, want: &Value, got: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for viewer in ["markdown", "csv"] {
        let Some(variants) = want[viewer].as_object() else {
            continue;
        };
        for (variant, want_tokens) in variants {
            let Some(want_tokens) = want_tokens.as_object() else {
                continue;
            };
            for (name, w) in want_tokens {
                let g = &got[viewer][variant][name];
                if name.starts_with('@') {
                    if !numbers_close(w, g, LENGTH_TOLERANCE) {
                        out.push(format!("{id} {viewer} {variant} {name}: {w} -> {g}"));
                    }
                } else if g.is_null() {
                    // Nothing reads it any more (the CSS pipeline's own
                    // variables, `--po-editable-table-format-*` and the like).
                    continue;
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
    let ids: Vec<String> = crate::theme::pack_choices()
        .map(|(id, _)| id.to_owned())
        .collect();
    let mut diff = Vec::new();
    for id in &ids {
        let got = sample(id);
        let path = golden_dir().join(format!("{id}.json"));
        if update {
            std::fs::create_dir_all(golden_dir()).unwrap();
            std::fs::write(&path, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap();
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            panic!(
                "{}: {e} (PUPPYONE_UPDATE_THEME_GOLDEN=1 writes it)",
                path.display()
            )
        });
        let want: Value = serde_json::from_str(&text).unwrap();
        diff.extend(differences(id, &want, &got));
    }
    let (fixed, diff): (Vec<String>, Vec<String>) = diff.into_iter().partition(|line| {
        FOLLOW_THE_THEME
            .iter()
            .any(|name| line.contains(&format!(" {name}:")))
    });
    assert!(
        diff.is_empty(),
        "{} differences:\n{}",
        diff.len(),
        diff.join("\n")
    );
    if !update {
        assert_eq!(
            fixed.len(),
            99,
            "values that now follow the theme:\n{}",
            fixed.join("\n")
        );
    }
}
