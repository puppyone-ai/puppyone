//! Typed document metrics shared by Rust authors and compiled packages.
use crate::color::Color;

/// The reading text scale a document is shown at (Settings › Text size).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scale {
    Small,
    #[default]
    Medium,
    Large,
}

/// A length in px, or in em of the font size where it is used.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Length {
    Px(f32),
    Em(f32),
}

impl Length {
    /// In px; `em` against `font_size`.
    pub fn at(self, font_size: f32) -> f32 {
        match self {
            Self::Px(px) => px,
            Self::Em(em) => em * font_size,
        }
    }
}

/// Padding: top, right, bottom, left.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Edges(pub [Length; 4]);

impl Edges {
    /// In px, `em` against `font_size`: `[top, right, bottom, left]`.
    pub fn at(self, font_size: f32) -> [f32; 4] {
        self.0.map(|l| l.at(font_size))
    }
}

/// One value of a document section.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Value {
    Color(Color),
    Length(Length),
    Number(f32),
    Edges(Edges),
    Text(String),
    /// Follows the surrounding text (its colour or size).
    Inherit,
}

/// What a key holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Color,
    /// A colour, or `"inherit"`: the surrounding text's.
    ColorOrInherit,
    Length,
    /// A length, or `"inherit"`: the surrounding text's size.
    LengthOrInherit,
    /// A plain number: a font weight or a line height in lines.
    Number,
    Edges,
    /// Free text: a font family list or a keyword.
    Text,
}

/// A section's typed field as a [`Value`] again.
pub(crate) trait ToValue {
    fn to_value(&self) -> Value;
}

impl ToValue for Color {
    fn to_value(&self) -> Value {
        Value::Color(*self)
    }
}

impl ToValue for Option<Color> {
    fn to_value(&self) -> Value {
        self.map_or(Value::Inherit, Value::Color)
    }
}

impl ToValue for Length {
    fn to_value(&self) -> Value {
        Value::Length(*self)
    }
}

impl ToValue for Option<Length> {
    fn to_value(&self) -> Value {
        self.map_or(Value::Inherit, Value::Length)
    }
}

impl ToValue for f32 {
    fn to_value(&self) -> Value {
        Value::Number(*self)
    }
}

impl ToValue for Edges {
    fn to_value(&self) -> Value {
        Value::Edges(*self)
    }
}

impl ToValue for String {
    fn to_value(&self) -> Value {
        Value::Text(self.clone())
    }
}

/// How a section's typed field reads its resolved value.
pub(crate) trait FromValue: Sized {
    fn from_value(value: Value) -> Self;
}

impl FromValue for Color {
    fn from_value(value: Value) -> Self {
        match value {
            Value::Color(c) => c,
            _ => Color::TRANSPARENT,
        }
    }
}

impl FromValue for Option<Color> {
    fn from_value(value: Value) -> Self {
        match value {
            Value::Color(c) => Some(c),
            _ => None,
        }
    }
}

impl FromValue for Length {
    fn from_value(value: Value) -> Self {
        match value {
            Value::Length(l) => l,
            Value::Number(n) => Length::Px(n),
            _ => Length::Px(0.),
        }
    }
}

impl FromValue for Option<Length> {
    fn from_value(value: Value) -> Self {
        match value {
            Value::Length(l) => Some(l),
            _ => None,
        }
    }
}

impl FromValue for f32 {
    fn from_value(value: Value) -> Self {
        match value {
            Value::Number(n) => n,
            Value::Length(Length::Px(n)) => n,
            _ => 0.,
        }
    }
}

impl FromValue for Edges {
    fn from_value(value: Value) -> Self {
        match value {
            Value::Edges(e) => e,
            Value::Length(l) => Edges([l; 4]),
            _ => Edges([Length::Px(0.); 4]),
        }
    }
}

impl FromValue for String {
    fn from_value(value: Value) -> Self {
        match value {
            Value::Text(t) => t,
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    #[test]
    fn document_units_resolve_in_the_current_font() {
        let padding = Edges([
            Length::Px(12.),
            Length::Em(0.5),
            Length::Px(12.),
            Length::Em(0.5),
        ]);
        assert_eq!(padding.at(28.), [12., 14., 12., 14.]);
    }
}
