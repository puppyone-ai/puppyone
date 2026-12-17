//! Author API for theme.rs. The host never links a user's source.
pub use crate::is_dark;
pub use gpui_kit::{Rgba, rgb, rgba};
use po_theme::{Appearance, Color, Kind, Markdown, STYLE_KEYS, Table, Value, file::ThemeEntry};
pub use po_theme::{Edges, Length, Overrides, Style};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Unset fields use the defaults. A colour is a native GPUI Rgba.
pub type Theme = po_theme::Overrides<Rgba>;

/// Optional Rust palette overrides from the Creative Mode colour picker.
/// Canvas, sidebar, text, accent, user bubble, highlight. Entries are RRGGBBAA.
pub type Swatches = [Option<u32>; 6];

pub fn swatches(values: Swatches) -> Theme {
    let [canvas, sidebar, text, accent, bubble, highlight] = values.map(|c| c.map(rgba));
    let mut t = Theme::default();
    t.style.canvas = canvas;
    t.style.surface_canvas = canvas;
    t.style.agent_sidebar = sidebar;
    t.style.sidebar = sidebar;
    t.style.text = text;
    t.style.sidebar_text = text;
    t.style.accent = accent;
    t.style.composer_focus = accent;
    t.style.user_bubble = bubble;
    t.style.success = highlight;
    t
}

/// Wire data inside one appearance of a package. Stable field names, never
/// unchecked array positions, file references, or executable expressions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    style: BTreeMap<String, u32>,
    markdown: BTreeMap<String, Value>,
    table: BTreeMap<String, Value>,
}

fn color(c: Rgba) -> Color {
    Color {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}
/// Mix two colours with the same premultiplied weights as the native palette.
pub fn mix(a: Rgba, wa: f32, b: Rgba, wb: f32) -> Rgba {
    let Color { r, g, b, a } = Color::mix(color(a), wa, color(b), wb);
    Rgba { r, g, b, a }
}

fn valid_color(c: Color) -> bool {
    [c.r, c.g, c.b, c.a].iter().all(|v| (0.0..=1.0).contains(v))
}
fn valid_length(l: Length) -> bool {
    match l {
        Length::Px(px) => (0.0..=4096.0).contains(&px),
        Length::Em(em) => (0.0..=32.0).contains(&em),
    }
}
fn valid(key: &str, kind: Kind, v: &Value) -> bool {
    match (kind, v) {
        // The editor divides by line metrics. Padding may be zero, glyphs and
        // line heights must be positive and bounded in either unit.
        (Kind::Length | Kind::LengthOrInherit, Value::Length(l))
            if key.contains(".size.") || key.ends_with(".line.height") =>
        {
            match l {
                Length::Px(px) => (1.0..=512.0).contains(px),
                Length::Em(em) => (0.1..=8.0).contains(em),
            }
        }
        (Kind::Length | Kind::LengthOrInherit, Value::Length(l)) => valid_length(*l),
        (Kind::Edges, Value::Edges(Edges(ls))) => ls.iter().copied().all(valid_length),
        (Kind::Color | Kind::ColorOrInherit, Value::Color(c)) => valid_color(*c),
        (Kind::ColorOrInherit | Kind::LengthOrInherit, Value::Inherit) => true,
        (Kind::Number, Value::Number(n)) if key.ends_with(".line.height") => {
            (0.5..=8.0).contains(n)
        }
        (Kind::Number, Value::Number(n)) => (1.0..=1000.0).contains(n),
        (Kind::Text, Value::Text(s)) => {
            !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control)
        }
        _ => false,
    }
}

impl Snapshot {
    #[doc(hidden)]
    pub fn apply_swatches(&mut self, values: Swatches) -> Result<(), String> {
        let dark = is_dark();
        let entry = swatches(values).into_entry(Appearance::from_dark(dark), color);
        self.style.extend(Self::from_entry(entry, dark)?.style);
        Ok(())
    }

    #[doc(hidden)]
    pub fn capture(apply: fn(&mut Theme)) -> Result<Self, String> {
        let mut t = Theme::default();
        apply(&mut t);
        let entry = t.into_entry(Appearance::from_dark(is_dark()), color);
        Self::from_entry(entry, is_dark())
    }

    /// An exact copy of the shipped palette leaves colour variants selectable.
    /// A change to either appearance makes the whole pair the author's.
    pub fn is_neutral(&self, dark: bool) -> bool {
        let Some(entry) = po_theme::Registry::builtin()
            .family(po_theme::NEUTRAL)
            .and_then(|f| f.theme(Appearance::from_dark(dark)))
        else {
            return false;
        };
        let mut reference = entry.clone();
        // Support both earlier copies containing the base values and current
        // copies that also include the editable derived roles.
        if self.style.len() == STYLE_KEYS.len() {
            let resolved = po_theme::resolve::resolve(&[entry], Appearance::from_dark(dark)).0;
            reference.style = resolved
                .entries()
                .into_iter()
                .enumerate()
                .map(|(i, (_, c))| (i, c))
                .collect();
        }
        Self::from_entry(reference, dark).is_ok_and(|v| v == *self)
    }

    fn from_entry(entry: ThemeEntry, dark: bool) -> Result<Self, String> {
        let mut style = BTreeMap::new();
        for (i, c) in entry.style {
            if !valid_color(c) {
                return Err(format!("invalid colour for {}", STYLE_KEYS[i]));
            }
            style.insert(STYLE_KEYS[i].to_owned(), c.packed());
        }
        let pack = |keys: &[(&str, Kind)], values: Vec<(usize, Value)>| {
            values
                .into_iter()
                .map(|(i, v)| (keys[i].0.to_owned(), v))
                .collect()
        };
        let snapshot = Self {
            style,
            markdown: pack(Markdown::KEYS, entry.markdown),
            table: pack(Table::KEYS, entry.table),
        };
        snapshot.entry(dark)?;
        Ok(snapshot)
    }

    pub fn entry(&self, dark: bool) -> Result<ThemeEntry, String> {
        let style = self
            .style
            .iter()
            .map(|(key, c)| {
                po_theme::tokens::style_index(key)
                    .map(|i| (i, Color::from_packed(*c)))
                    .ok_or_else(|| format!("unknown theme colour {key}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let unpack = |keys: &[(&str, Kind)], values: &BTreeMap<String, Value>| {
            values
                .iter()
                .map(|(name, v)| {
                    let i = keys
                        .iter()
                        .position(|(key, kind)| key == name && valid(key, *kind, v))
                        .ok_or_else(|| format!("invalid theme field {name}"))?;
                    Ok((i, v.clone()))
                })
                .collect::<Result<Vec<_>, String>>()
        };
        Ok(ThemeEntry {
            appearance: Appearance::from_dark(dark),
            inherits: None,
            style,
            markdown: unpack(Markdown::KEYS, &self.markdown)?,
            table: unpack(Table::KEYS, &self.table)?,
        })
    }
}
