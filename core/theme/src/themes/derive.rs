//! Derived colours: what a colour is when no theme in the chain sets it.
//! These are the product's own rules (formerly the semantic CSS layer and
//! the formulas in the Neutral theme), evaluated over the resolved colours,
//! so a theme that changes `surface.panel` also moves `panel`.
use crate::{color::Color, file::Appearance};

/// How one colour follows others.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rule {
    /// The same as another key.
    Same(&'static str),
    /// `a` and `b` (`None` = transparent) mixed in sRGB with these weights.
    Mix(&'static str, f32, Option<&'static str>, f32),
}

use Rule::{Mix, Same};

/// Rules in both appearances.
const SHARED: &[(&str, Rule)] = &[
    ("surface.terminal", Same("surface.editor")),
    ("chrome", Same("surface.chrome")),
    ("panel", Same("surface.panel")),
    ("panel.raised", Same("surface.panel.raised")),
    ("overlay", Same("surface.overlay")),
    ("inset", Same("surface.inset")),
    ("shell.divider", Mix("text", 0.10, None, 0.90)),
    ("sidebar.divider", Mix("text", 0.075, None, 0.925)),
    ("header.divider", Same("shell.divider")),
    (
        "text.selection.inactive.bg",
        Mix("text.selection.bg", 0.55, None, 0.45),
    ),
    ("terminal.selection", Same("text.selection.bg")),
    (
        "terminal.selection.inactive",
        Same("text.selection.inactive.bg"),
    ),
];

const LIGHT: &[(&str, Rule)] = &[
    ("agent.sidebar", Mix("sidebar", 0.4, Some("canvas"), 0.6)),
    ("user.bubble", Mix("text", 0.085, None, 0.915)),
    ("project.card.tab", Mix("inset", 0.52, Some("panel"), 0.48)),
    ("project.card.hover.bg", Same("overlay")),
    ("text.selection.bg", Mix("accent", 0.22, None, 0.78)),
    ("tree.guide", Mix("sidebar", 0.94, Some("text"), 0.06)),
];

const DARK: &[(&str, Rule)] = &[
    ("agent.sidebar", Same("sidebar")),
    ("user.bubble", Mix("text", 0.10, None, 0.9)),
    ("header", Same("surface.chrome")),
    ("sidebar", Same("surface.chrome")),
    (
        "project.card.tab",
        Mix("panel.raised", 0.84, Some("canvas"), 0.16),
    ),
    (
        "project.card.hover.bg",
        Mix("panel", 0.94, Some("text"), 0.06),
    ),
    ("text.selection.bg", Mix("accent", 0.28, None, 0.72)),
    ("tree.guide", Mix("sidebar", 0.90, Some("text"), 0.10)),
];

/// The rule for `key` in `appearance`, if it is a derived colour.
pub fn rule(key: &str, appearance: Appearance) -> Option<Rule> {
    let own = match appearance {
        Appearance::Light => LIGHT,
        Appearance::Dark => DARK,
    };
    own.iter()
        .chain(SHARED)
        .find(|(k, _)| *k == key)
        .map(|(_, r)| *r)
}

/// Every key some rule reads or writes, for the table's self-check.
pub fn keys() -> impl Iterator<Item = &'static str> {
    SHARED
        .iter()
        .chain(LIGHT)
        .chain(DARK)
        .flat_map(|(key, rule)| {
            let read: [Option<&'static str>; 2] = match rule {
                Same(k) => [Some(k), None],
                Mix(a, _, b, _) => [Some(a), *b],
            };
            std::iter::once(*key).chain(read.into_iter().flatten())
        })
}

/// Evaluate `rule` with `get` reading other colours.
pub fn apply(rule: Rule, get: &mut dyn FnMut(&str) -> Option<Color>) -> Option<Color> {
    match rule {
        Same(key) => get(key),
        Mix(a, wa, b, wb) => {
            let a = get(a)?;
            let b = match b {
                Some(key) => get(key)?,
                None => Color::TRANSPARENT,
            };
            Some(Color::mix(a, wa, b, wb))
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn every_rule_names_keys_of_the_table() {
        for key in keys() {
            assert!(crate::tokens::style_index(key).is_some(), "{key}");
        }
    }
}
