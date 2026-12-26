//! What the document viewers paint with: the active theme's colours and its
//! `markdown` and `table` sections at the reading text scale (po-theme;
//! `shared/rust/theme/src/themes/builtin/*.rs`), plus what each viewer binds on its
//! editable tables. Colours are GPUI's; lengths keep their unit
//! (`po_theme::Length`), so an `em` resolves against the font size of the
//! element that uses it.
use super::engines::view::style::Edges;
use crate::typography::Scale;
use gpui::Rgba;
use po_theme::{Color, Length};
use std::{cell::RefCell, collections::HashMap};

/// One viewer's values for one theme, appearance and text scale.
pub struct Tokens {
    /// The theme's colours.
    pub style: po_theme::Style<Rgba>,
    /// The Markdown section at this text scale.
    pub md: po_theme::Markdown<Rgba>,
    /// The table (CSV) section.
    pub table: po_theme::Table<Rgba>,
    /// The editable table as this viewer binds it.
    pub editable: EditableTable,
    /// The Markdown editor's block outlines: pointer over, selected.
    pub block_hover_ring: Rgba,
    pub block_selected_ring: Rgba,
    /// The reading column and the least side gutter around it (Markdown).
    pub text_width: f32,
    pub gutter_min: f32,
    /// The scrollbar the viewer reserves on both edges.
    pub scrollbar_gutter: f32,
    /// The text scale's content size and tight control height.
    pub text_size_content: f32,
    pub control_size_tight: f32,
}

/// An editable table's values (`editable-table.css`), bound by the viewer
/// that shows it: a Markdown table follows the `markdown` section, a CSV
/// sheet the `table` section.
#[derive(Clone, Debug, PartialEq)]
pub struct EditableTable {
    pub border: Rgba,
    pub cell_border: Rgba,
    pub radius: Length,
    pub row_min_height: f32,
    pub cell_padding: po_theme::Edges,
    pub handle_gutter: f32,
    pub action_gutter: f32,
    pub structure_background: Rgba,
    pub structure_hover_background: Rgba,
    pub structure_hover_border: Rgba,
    pub structure_hover_color: Rgba,
    pub focus_ring: Rgba,
    pub selection_border: Rgba,
    pub selection_stroke: f32,
    pub handle_border: Rgba,
    pub handle_color: Rgba,
    pub header_color: Rgba,
    pub body_color: Rgba,
    pub header_font_weight: f32,
    pub line_height: f32,
    pub font_size: Length,
    pub sticky_header_background: Rgba,
}

/// The product's own (`editable-table.css`): not a theme's to change.
const ROW_MIN_HEIGHT: f32 = 31.;
const HANDLE_GUTTER: f32 = 14.;
const ACTION_GUTTER: f32 = 18.;
const SELECTION_STROKE: f32 = 2.;
const SELECTION_BORDER: u32 = 0x2e87deff;
/// The Markdown editor's reading column and least side gutter.
const TEXT_WIDTH: f32 = 724.;
const GUTTER_MIN: f32 = 48.;
/// The Markdown viewer's scrollbar, reserved on both edges.
const MARKDOWN_SCROLLBAR_GUTTER: f32 = 15.;

/// `color` in GPUI's type.
pub fn rgba(color: Color) -> Rgba {
    Rgba {
        r: color.r,
        g: color.g,
        b: color.b,
        a: color.a,
    }
}

/// Padding edges in px, `em` against `font_size`.
pub fn edges(edges: po_theme::Edges, font_size: f32) -> Edges {
    let [t, r, b, l] = edges.at(font_size);
    Edges::new(t, r, b, l)
}

/// The text scale in po-theme's terms.
fn theme_scale(scale: Scale) -> po_theme::Scale {
    match scale {
        Scale::Small => po_theme::Scale::Small,
        Scale::Medium => po_theme::Scale::Medium,
        Scale::Large => po_theme::Scale::Large,
    }
}

/// Which viewer binds the editable table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Host {
    Markdown,
    Csv,
}

impl EditableTable {
    fn of(host: Host, theme: &po_theme::Resolved, scale: Scale) -> Self {
        let s = &theme.style;
        let mix = |parts: &[(Color, f32)]| rgba(Color::mix_all(parts));
        let shared = |border: Color| EditableTable {
            border: rgba(border),
            cell_border: rgba(border),
            radius: Length::Px(0.),
            row_min_height: ROW_MIN_HEIGHT,
            cell_padding: po_theme::Edges([
                Length::Px(6.),
                Length::Px(10.),
                Length::Px(6.),
                Length::Px(10.),
            ]),
            handle_gutter: HANDLE_GUTTER,
            action_gutter: ACTION_GUTTER,
            structure_background: mix(&[(s.control, 0.42)]),
            structure_hover_background: mix(&[(s.accent, 0.10), (s.panel, 0.90)]),
            structure_hover_border: rgba(Color::TRANSPARENT),
            structure_hover_color: mix(&[(s.accent, 0.78), (s.text, 0.22)]),
            focus_ring: gpui::rgba(SELECTION_BORDER),
            selection_border: gpui::rgba(SELECTION_BORDER),
            selection_stroke: SELECTION_STROKE,
            handle_border: rgba(border),
            handle_color: rgba(s.text_muted),
            header_color: rgba(s.text),
            body_color: rgba(s.text),
            header_font_weight: 650.,
            line_height: 1.45,
            font_size: Length::Px(scale.metrics().editor.data),
            sticky_header_background: rgba(Color::TRANSPARENT),
        };
        match host {
            Host::Markdown => {
                let md = theme.markdown.clone().at(theme_scale(scale));
                EditableTable {
                    cell_border: rgba(md.table_cell_border),
                    radius: md.block_radius,
                    cell_padding: md.table_cell_padding,
                    header_color: rgba(md.table_header_color),
                    body_color: rgba(md.table_body_color),
                    header_font_weight: md.table_header_weight,
                    line_height: md.table_line_height,
                    font_size: md.table_font_size,
                    sticky_header_background: rgba(md.table_header_background),
                    ..shared(md.table_border)
                }
            }
            Host::Csv => {
                let table = &theme.table;
                EditableTable {
                    cell_border: rgba(table.cell_border),
                    radius: table.radius,
                    focus_ring: rgba(table.cell_focus_ring),
                    sticky_header_background: rgba(table.sticky_header_background),
                    ..shared(table.border)
                }
            }
        }
    }
}

impl Tokens {
    fn of(host: Host, theme: &po_theme::Resolved, scale: Scale) -> Self {
        let s = &theme.style;
        let metrics = scale.metrics();
        Tokens {
            editable: EditableTable::of(host, theme, scale),
            block_hover_ring: rgba(Color::mix_all(&[(s.text_muted, 0.18)])),
            block_selected_ring: rgba(Color::mix_all(&[(s.accent, 0.30)])),
            text_width: TEXT_WIDTH,
            gutter_min: GUTTER_MIN,
            scrollbar_gutter: match host {
                Host::Markdown => MARKDOWN_SCROLLBAR_GUTTER,
                Host::Csv => 0.,
            },
            text_size_content: metrics.editor.content,
            control_size_tight: metrics.control_size - 8.,
            style: s.map(rgba),
            md: theme
                .markdown
                .clone()
                .at(theme_scale(scale))
                .map_colors(rgba),
            table: theme.table.clone().map_colors(rgba),
        }
    }

    /// The Markdown viewer's values.
    pub fn get(dark: bool, scale: Scale) -> &'static Tokens {
        cached(Host::Markdown, dark, scale)
    }

    /// The CSV viewer's values.
    pub fn csv(dark: bool, scale: Scale) -> &'static Tokens {
        cached(Host::Csv, dark, scale)
    }
}

/// A resolved viewer's identity: theme, installed revision, viewer,
/// appearance, scale.
type Key = (String, u64, Host, bool, po_theme::Scale);

thread_local! {
    /// A handful of entries per theme switch, kept for the session.
    static CACHE: RefCell<HashMap<Key, &'static Tokens>> = RefCell::new(HashMap::new());
}

fn cached(host: Host, dark: bool, scale: Scale) -> &'static Tokens {
    let key = (
        crate::theme::pack_id(),
        crate::theme::installed_revision(),
        host,
        dark,
        theme_scale(scale),
    );
    if let Some(tokens) = CACHE.with(|c| c.borrow().get(&key).copied()) {
        return tokens;
    }
    let theme = crate::theme::resolved(dark);
    let tokens: &'static Tokens = Box::leak(Box::new(Tokens::of(host, &theme, scale)));
    CACHE.with(|c| c.borrow_mut().insert(key, tokens));
    tokens
}

/// What the tokens follow besides the appearance and scale: the active
/// theme and the installed ones. Editors resolve their styles again when it
/// changes.
pub fn theme_key() -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (crate::theme::pack_id(), crate::theme::installed_revision()).hash(&mut h);
    h.finish()
}

/// `top` painted over an opaque `bottom` (source-over), e.g. a translucent
/// tint over `var(--po-editor-bg)` in a layered `background`.
pub fn over(top: Rgba, bottom: Rgba) -> Rgba {
    let k = |t: f32, b: f32| t * top.a + b * (1. - top.a);
    Rgba {
        r: k(top.r, bottom.r),
        g: k(top.g, bottom.g),
        b: k(top.b, bottom.b),
        a: 1.,
    }
}

/// A mark colour packed as `0xRRGGBBAA` (`decoration::packed`).
pub fn unpack(color: u32) -> Rgba {
    gpui::rgba(color)
}

/// Chromium's `Mark` / `MarkText` system colours, what `<mark>` shows.
pub fn mark_colors() -> (Rgba, Rgba) {
    (gpui::rgb(0xffff00), gpui::rgb(0x000000))
}

/// `--md-callout-color` per callout appearance (markdown-inline-widgets.css).
pub fn callout_color(appearance: &str) -> Rgba {
    gpui::rgb(match appearance {
        "abstract" | "tip" => 0x00bfa5,
        "success" => 0x08b94e,
        "question" | "warning" => 0xec7500,
        "caution" | "failure" | "danger" | "bug" => 0xe93147,
        "example" | "important" => 0x7852ee,
        "quote" => 0x9e9e9e,
        _ => 0x448aff,
    })
}

/// An authored CSS colour (inline HTML `style`): `#rgb`, `#rgba`,
/// `#rrggbb`, `#rrggbbaa`, `rgb()` / `rgba()` and the CSS basic colour
/// keywords (plus `orange`, `grey`). Anything else (`currentColor`,
/// functions of other spaces) is no colour.
pub fn parse_css_color(value: &str) -> Option<Rgba> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        let digits: Vec<u8> = hex
            .chars()
            .map(|c| c.to_digit(16).map(|d| d as u8))
            .collect::<Option<_>>()?;
        let channel = |hi: u8, lo: u8| f32::from(hi * 16 + lo) / 255.;
        let (r, g, b, a) = match digits[..] {
            [r, g, b] => (channel(r, r), channel(g, g), channel(b, b), 1.),
            [r, g, b, a] => (channel(r, r), channel(g, g), channel(b, b), channel(a, a)),
            [r1, r2, g1, g2, b1, b2] => (channel(r1, r2), channel(g1, g2), channel(b1, b2), 1.),
            [r1, r2, g1, g2, b1, b2, a1, a2] => (
                channel(r1, r2),
                channel(g1, g2),
                channel(b1, b2),
                channel(a1, a2),
            ),
            _ => return None,
        };
        return Some(Rgba { r, g, b, a });
    }
    if let Some(inner) = v
        .strip_prefix("rgba(")
        .or_else(|| v.strip_prefix("rgb("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let (rgb, alpha) = match inner.split_once('/') {
            Some((c, a)) => (c, Some(a.trim())),
            None => (inner, None),
        };
        let parts: Vec<&str> = rgb
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|p| !p.is_empty())
            .collect();
        let alpha = alpha.or_else(|| parts.get(3).copied());
        let number = |p: &str| match p.strip_suffix('%') {
            Some(pct) => pct.parse::<f32>().ok().map(|n| n / 100.),
            None => p.parse::<f32>().ok().map(|n| n / 255.),
        };
        let a = match alpha {
            Some(a) => match a.strip_suffix('%') {
                Some(pct) => pct.parse::<f32>().ok()? / 100.,
                None => a.parse::<f32>().ok()?,
            },
            None => 1.,
        };
        return Some(Rgba {
            r: number(parts.first()?)?.clamp(0., 1.),
            g: number(parts.get(1)?)?.clamp(0., 1.),
            b: number(parts.get(2)?)?.clamp(0., 1.),
            a: a.clamp(0., 1.),
        });
    }
    let hex = match v.as_str() {
        "black" => 0x000000,
        "silver" => 0xc0c0c0,
        "gray" | "grey" => 0x808080,
        "white" => 0xffffff,
        "maroon" => 0x800000,
        "red" => 0xff0000,
        "purple" => 0x800080,
        "fuchsia" | "magenta" => 0xff00ff,
        "green" => 0x008000,
        "lime" => 0x00ff00,
        "olive" => 0x808000,
        "yellow" => 0xffff00,
        "navy" => 0x000080,
        "blue" => 0x0000ff,
        "teal" => 0x008080,
        "aqua" | "cyan" => 0x00ffff,
        "orange" => 0xffa500,
        _ => return None,
    };
    Some(gpui::rgb(hex))
}

#[cfg(test)]
#[path = "../../../../tests/regression/editor/integration/po_file_bench/tokens_golden_tests.rs"]
mod integration_tests;
#[cfg(test)]
#[path = "../../../../tests/regression/editor/unit/po_file_bench/tokens.rs"]
mod unit_tests;
