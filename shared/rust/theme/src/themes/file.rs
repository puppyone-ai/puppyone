//! Validated theme families, constructed by Rust or by the package decoder.
use crate::{Color, Value as Typed};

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

/// A named pair of appearances.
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

/// What is wrong at one place in a theme.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Where: `themes[0].style.text.muted`.
    pub path: String,
    pub problem: Problem,
}

/// The kinds of problem a theme can have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// `inherits` names no known family, or one without this appearance.
    UnknownInherits(String),
    /// `inherits` goes round in a circle or too deep.
    InheritsLoop(String),
}
