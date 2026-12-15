//! Golden sample of every built-in theme's native palette. Each theme and
//! mode records the `Theme` the app paints with (plain, and adapted for the
//! ADE View) and the `--po-*` values handed to web content. It was taken
//! before the Rust migration. Additional roles are recorded alongside it.
//!
//! `PUPPYONE_UPDATE_THEME_GOLDEN=1` rewrites `fixtures/themes/golden/palette.json`
//! after an intended change.
use super::*;
use serde_json::{Map, Value, json};
use std::path::PathBuf;

/// A colour channel may move this much (about half of one 8-bit step).
const TOLERANCE: f64 = 0.002;

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/themes/golden/palette.json")
}

/// `"r g b a"`, each channel rounded to four decimals.
fn channels(c: Rgba) -> Value {
    let round = |v: f32| (f64::from(v) * 10_000.).round() / 10_000.;
    Value::String(format!(
        "{} {} {} {}",
        round(c.r),
        round(c.g),
        round(c.b),
        round(c.a)
    ))
}

/// Every colour of `t` by field name. The destructuring lists each field,
/// so a field added to `Theme` breaks this until it is recorded.
fn fields(t: &Theme) -> Map<String, Value> {
    let Theme {
        dark: _,
        agent_stage: _,
        group_by_path: _,
        header,
        sidebar,
        agent_sidebar,
        user_bubble,
        ink_tertiary,
        ink_faint,
        agent_sidebar_utility,
        composer_edge,
        composer_focus,
        chat_control,
        chat_placeholder,
        chat_row_hover,
        chat_tool_active,
        chat_tool_action,
        chat_tool_subject,
        chat_tool_ok,
        chat_tool_bad,
        agent_terminal_bg,

        canvas,
        panel,
        panel_raised,
        overlay,
        inset,
        menu_bg,
        input,
        text,
        muted,
        subtle,
        text_disabled,
        text_inverse,
        sidebar_text,
        utility,
        sidebar_utility,
        border,
        border_subtle,
        border_strong,
        divider,
        shell_divider,
        skeleton,
        sidebar_divider,
        guide,
        hover,
        active,
        selected,
        control,
        control_hover,
        focus,
        focus_ring,
        selection,
        pane_resizer_hover,
        pane_resizer_active,
        pane_resizer_ring,
        update_accent,
        accent,
        accent_text,
        success,
        warning,
        danger,
        info,
        purple,
        notification,
        brand_blue,
        shadow,
        backdrop,
        scrollbar_thumb,
        scrollbar_thumb_hover,
        file,
        file_icon_body,
        terminal_bg,
        terminal_fg,
        terminal_cursor,
        terminal_selection,
        terminal_selection_inactive,
        ansi,
    } = *t;
    let FileAccents {
        default,
        markdown,
        json,
        html,
        pdf,
        image,
        audio,
        video,
        code,
        word,
        sheet,
        presentation,
    } = file;
    let mut out = Map::new();
    let named: [(&str, Rgba); 85] = [
        ("header", header),
        ("sidebar", sidebar),
        ("agent_sidebar", agent_sidebar),
        ("user_bubble", user_bubble),
        ("ink_tertiary", ink_tertiary),
        ("ink_faint", ink_faint),
        ("agent_sidebar_utility", agent_sidebar_utility),
        ("composer_edge", composer_edge),
        ("composer_focus", composer_focus),
        ("chat_control", chat_control),
        ("chat_placeholder", chat_placeholder),
        ("chat_row_hover", chat_row_hover),
        ("chat_tool_active", chat_tool_active),
        ("chat_tool_action", chat_tool_action),
        ("chat_tool_subject", chat_tool_subject),
        ("chat_tool_ok", chat_tool_ok),
        ("chat_tool_bad", chat_tool_bad),
        ("agent_terminal_bg", agent_terminal_bg),
        ("canvas", canvas),
        ("panel", panel),
        ("panel_raised", panel_raised),
        ("overlay", overlay),
        ("inset", inset),
        ("menu_bg", menu_bg),
        ("input", input),
        ("text", text),
        ("muted", muted),
        ("subtle", subtle),
        ("text_disabled", text_disabled),
        ("text_inverse", text_inverse),
        ("sidebar_text", sidebar_text),
        ("utility", utility),
        ("sidebar_utility", sidebar_utility),
        ("border", border),
        ("border_subtle", border_subtle),
        ("border_strong", border_strong),
        ("divider", divider),
        ("shell_divider", shell_divider),
        ("skeleton", skeleton),
        ("sidebar_divider", sidebar_divider),
        ("guide", guide),
        ("hover", hover),
        ("active", active),
        ("selected", selected),
        ("control", control),
        ("control_hover", control_hover),
        ("focus", focus),
        ("focus_ring", focus_ring),
        ("selection", selection),
        ("pane_resizer_hover", pane_resizer_hover),
        ("pane_resizer_active", pane_resizer_active),
        ("pane_resizer_ring", pane_resizer_ring),
        ("update_accent", update_accent),
        ("accent", accent),
        ("accent_text", accent_text),
        ("success", success),
        ("warning", warning),
        ("danger", danger),
        ("info", info),
        ("purple", purple),
        ("notification", notification),
        ("brand_blue", brand_blue),
        ("shadow", shadow),
        ("backdrop", backdrop),
        ("scrollbar_thumb", scrollbar_thumb),
        ("scrollbar_thumb_hover", scrollbar_thumb_hover),
        ("file.default", default),
        ("file.markdown", markdown),
        ("file.json", json),
        ("file.html", html),
        ("file.pdf", pdf),
        ("file.image", image),
        ("file.audio", audio),
        ("file.video", video),
        ("file.code", code),
        ("file.word", word),
        ("file.sheet", sheet),
        ("file.presentation", presentation),
        ("file_icon_body", file_icon_body),
        ("terminal_bg", terminal_bg),
        ("terminal_fg", terminal_fg),
        ("terminal_cursor", terminal_cursor),
        ("terminal_selection", terminal_selection),
        ("terminal_selection_inactive", terminal_selection_inactive),
        ("ansi.0", ansi[0]),
    ];
    for (name, color) in named {
        out.insert(name.into(), channels(color));
    }
    for (i, color) in ansi.iter().enumerate().skip(1) {
        out.insert(format!("ansi.{i}"), channels(*color));
    }
    out
}

/// Today's sample: built-in themes in built-in order, each mode.
fn sample() -> Value {
    let mut themes = Map::new();
    let ids: Vec<&str> = pack_choices().map(|(id, _)| id).collect();
    for id in ids {
        set_pack(id);
        let mut modes = Map::new();
        for dark in [false, true] {
            let theme = pack_theme(id, dark);
            let webview: Map<String, Value> = po_theme::export::css_tokens(&resolved(dark).style)
                .into_iter()
                .map(|(name, value)| (name, Value::String(value)))
                .collect();
            modes.insert(
                (if dark { "dark" } else { "light" }).into(),
                json!({
                    "palette": fields(&theme),
                    "ade": fields(&theme.with_agent_stage(true)),
                    "webview": webview,
                }),
            );
        }
        themes.insert(id.into(), Value::Object(modes));
    }
    set_pack(DEFAULT_PACK);
    Value::Object(themes)
}

fn close(a: &Value, b: &Value) -> bool {
    let numbers = |v: &Value| -> Vec<f64> {
        v.as_str()
            .unwrap_or_default()
            .split_whitespace()
            .map(|n| n.parse().unwrap_or(f64::NAN))
            .collect()
    };
    let (a, b) = (numbers(a), numbers(b));
    a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| (x - y).abs() <= TOLERANCE)
}

/// A web content value as `"r g b a"` (0–1): `#hex`, `rgb[a](r, g, b[, a])`
/// or `rgb(r g b / a%)`, the forms the themes have used.
fn css_channels(text: &str) -> Value {
    let text = text.trim();
    if text.starts_with('#') {
        return channels(parse_color(text));
    }
    let Some(body) = text
        .strip_prefix("rgba(")
        .or_else(|| text.strip_prefix("rgb("))
        .and_then(|b| b.strip_suffix(')'))
    else {
        return Value::String(format!("unreadable {text}"));
    };
    let parts: Vec<&str> = body
        .split(|c: char| c == ',' || c == '/' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    let number = |p: &str, scale: f32| match p.strip_suffix('%') {
        Some(pct) => pct.parse::<f32>().unwrap_or(f32::NAN) / 100.,
        None => p.parse::<f32>().unwrap_or(f32::NAN) / scale,
    };
    let at = |i: usize| parts.get(i).copied().unwrap_or("nan");
    channels(Rgba {
        r: number(at(0), 255.),
        g: number(at(1), 255.),
        b: number(at(2), 255.),
        a: parts.get(3).map_or(1., |p| number(p, 1.)),
    })
}

/// Differences between two samples, one line each.
fn differences(want: &Value, got: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let empty = Map::new();
    let objects = |v: &Value| v.as_object().cloned().unwrap_or_default();
    for (id, modes) in objects(want) {
        let got_modes = got.get(&id).and_then(Value::as_object).unwrap_or(&empty);
        if got_modes.is_empty() {
            out.push(format!("{id}: theme missing"));
            continue;
        }
        for (mode, sections) in objects(&modes) {
            for section in ["palette", "ade"] {
                let want_s = objects(&sections[section]);
                let got_s = got_modes
                    .get(&mode)
                    .map(|m| objects(&m[section]))
                    .unwrap_or_default();
                for name in got_s.keys().filter(|key| !want_s.contains_key(*key)) {
                    out.push(format!("{id} {mode} {section}.{name}: missing from sample"));
                }
                for (name, color) in &want_s {
                    match got_s.get(name) {
                        Some(g) if close(color, g) => {}
                        Some(g) => {
                            out.push(format!("{id} {mode} {section}.{name}: {color} -> {g}"))
                        }
                        None => out.push(format!("{id} {mode} {section}.{name}: missing")),
                    }
                }
            }
            let want_w = objects(&sections["webview"]);
            let got_w = got_modes
                .get(&mode)
                .map(|m| objects(&m["webview"]))
                .unwrap_or_default();
            for name in got_w.keys().filter(|key| !want_w.contains_key(*key)) {
                out.push(format!("{id} {mode} webview.{name}: missing from sample"));
            }
            for (name, value) in &want_w {
                let as_color = |v: &Value| css_channels(v.as_str().unwrap_or_default());
                match got_w.get(name) {
                    Some(g) if close(&as_color(value), &as_color(g)) => {}
                    Some(g) => out.push(format!("{id} {mode} webview.{name}: {value} -> {g}")),
                    None => out.push(format!("{id} {mode} webview.{name}: missing")),
                }
            }
        }
    }
    out
}

#[test]
fn built_in_palettes_match_the_golden_sample() {
    let got = sample();
    let path = golden_path();
    if std::env::var_os("PUPPYONE_UPDATE_THEME_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap();
        return;
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e} (PUPPYONE_UPDATE_THEME_GOLDEN=1 writes it)",
            path.display()
        )
    });
    let want: Value = serde_json::from_str(&text).unwrap();
    let diff = differences(&want, &got);
    assert!(
        diff.is_empty(),
        "{} differences:\n{}",
        diff.len(),
        diff.join("\n")
    );
}
