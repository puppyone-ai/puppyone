//! Resolution: a theme's colours over the themes it inherits from, over
//! Neutral; then every colour no theme set follows its rule.
//!
//! ```text
//! Neutral (every colour it states) ← inherited themes ← the theme
//!          ↓ a colour still unset follows its rule (derive.rs)
//! Style: every key has a colour
//! ```
use crate::{
    color::Color,
    derive,
    file::{Appearance, ThemeEntry},
    markdown::{self, Markdown},
    section,
    table::{self, Table},
    tokens::{STYLE_KEYS, Style, style_index},
    value::Value,
};

/// One theme in one appearance: its colours and its document sections.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub style: Style,
    /// At the medium text scale; [`Markdown::at`] picks another.
    pub markdown: Markdown,
    pub table: Table,
}

/// Every section of `layers` (Neutral first, the theme last), and the keys
/// left without a value (`section.key`; never the case over Neutral).
pub fn resolve_all(layers: &[&ThemeEntry], appearance: Appearance) -> (Resolved, Vec<String>) {
    let (style, missing_style) = resolve(layers, appearance);
    let set = |count: usize, pick: fn(&ThemeEntry) -> &[(usize, Value)]| {
        let mut set: Vec<Option<Value>> = vec![None; count];
        for layer in layers {
            for (index, value) in pick(layer) {
                set[*index] = Some(value.clone());
            }
        }
        set
    };
    let (md_values, missing_md) = section::resolve(
        Markdown::KEYS,
        set(Markdown::KEYS.len(), |l| &l.markdown),
        &|key| markdown::rule(key, appearance),
        &style,
    );
    let (table_values, missing_table) = section::resolve(
        Table::KEYS,
        set(Table::KEYS.len(), |l| &l.table),
        &|key| table::rule(key, appearance),
        &style,
    );
    let missing = missing_style
        .iter()
        .map(|k| format!("style.{k}"))
        .chain(missing_md.iter().map(|k| format!("markdown.{k}")))
        .chain(missing_table.iter().map(|k| format!("table.{k}")))
        .collect();
    let resolved = Resolved {
        style,
        markdown: Markdown::from_values(md_values),
        table: Table::from_values(table_values),
    };
    (resolved, missing)
}

const COUNT: usize = STYLE_KEYS.len();

/// Resolve `layers` (Neutral first, the theme last) for `appearance`. Also
/// returns the keys nothing set and no rule covers (painted transparent;
/// never the case over Neutral, which the tests hold).
pub fn resolve(layers: &[&ThemeEntry], appearance: Appearance) -> (Style, Vec<&'static str>) {
    let mut set: [Option<Color>; COUNT] = [None; COUNT];
    for layer in layers {
        for (index, color) in &layer.style {
            set[*index] = Some(*color);
        }
    }
    let mut done: [Option<Color>; COUNT] = set;
    let mut visiting = [false; COUNT];
    let mut slots = [Color::TRANSPARENT; COUNT];
    let mut missing = Vec::new();
    for (index, slot) in slots.iter_mut().enumerate() {
        match value(index, appearance, &mut done, &mut visiting) {
            Some(color) => *slot = color,
            None => missing.push(STYLE_KEYS[index]),
        }
    }
    (Style::from_slots(&slots), missing)
}

fn value(
    index: usize,
    appearance: Appearance,
    done: &mut [Option<Color>; COUNT],
    visiting: &mut [bool; COUNT],
) -> Option<Color> {
    if let Some(color) = done[index] {
        return Some(color);
    }
    if visiting[index] {
        return None;
    }
    let rule = derive::rule(STYLE_KEYS[index], appearance)?;
    visiting[index] = true;
    let color = derive::apply(rule, &mut |key| {
        style_index(key).and_then(|i| value(i, appearance, done, visiting))
    });
    visiting[index] = false;
    done[index] = color;
    color
}
