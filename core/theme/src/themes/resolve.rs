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
    tokens::{STYLE_KEYS, Style, style_index},
};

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
