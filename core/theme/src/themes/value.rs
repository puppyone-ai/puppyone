//! Values of the document sections (`markdown`, `table`) besides colours:
//! lengths, padding edges, numbers and text. A theme file writes a length
//! as a number of px or as a string with its unit (`"0.25em"`), padding
//! like CSS (`"12px 14px"`), and `"inherit"` where a value may follow the
//! surrounding text.
use crate::color::Color;
use serde_json::{Value as Json, json};

/// The reading text scale a document is shown at (Settings › Text size).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scale {
    Small,
    #[default]
    Medium,
    Large,
}

/// A length in px, or in em of the font size where it is used.
#[derive(Clone, Copy, Debug, PartialEq)]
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

    /// `"12px"`, `"0.25em"`, `".25em"`, `"0"` or a bare number of px.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let number = |n: &str| n.trim().parse::<f32>().ok().filter(|v| v.is_finite());
        if let Some(em) = text.strip_suffix("em").filter(|n| !n.ends_with('r')) {
            return number(em).map(Self::Em);
        }
        number(text.strip_suffix("px").unwrap_or(text)).map(Self::Px)
    }

    fn read(json: &Json) -> Option<Self> {
        match json {
            Json::Number(n) => n.as_f64().map(|v| Self::Px(v as f32)),
            Json::String(s) => Self::parse(s),
            _ => None,
        }
    }

    fn write(self) -> Json {
        match self {
            Self::Px(px) => number(px),
            Self::Em(em) => json!(format!("{}em", short(em))),
        }
    }

    fn css(self) -> String {
        match self {
            Self::Px(px) => format!("{}px", short(px)),
            Self::Em(em) => format!("{}em", short(em)),
        }
    }
}

/// Padding: top, right, bottom, left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edges(pub [Length; 4]);

impl Edges {
    /// In px, `em` against `font_size`: `[top, right, bottom, left]`.
    pub fn at(self, font_size: f32) -> [f32; 4] {
        self.0.map(|l| l.at(font_size))
    }

    /// One to four lengths, the way CSS `padding` reads them.
    pub fn parse(text: &str) -> Option<Self> {
        let parts: Vec<Length> = text
            .split_whitespace()
            .map(Length::parse)
            .collect::<Option<_>>()?;
        Some(Self(match parts[..] {
            [a] => [a, a, a, a],
            [v, h] => [v, h, v, h],
            [t, h, b] => [t, h, b, h],
            [t, r, b, l] => [t, r, b, l],
            _ => return None,
        }))
    }

    fn read(json: &Json) -> Option<Self> {
        match json {
            Json::String(s) => Self::parse(s),
            other => Length::read(other).map(|l| Self([l; 4])),
        }
    }

    fn write(self) -> Json {
        let [t, r, b, l] = self.0;
        if t == r && t == b && t == l {
            return t.write();
        }
        let parts: Vec<Length> = if t == b && r == l {
            vec![t, r]
        } else if r == l {
            vec![t, r, b]
        } else {
            vec![t, r, b, l]
        };
        json!(parts.iter().map(|l| l.css()).collect::<Vec<_>>().join(" "))
    }
}

/// One value of a document section.
#[derive(Clone, Debug, PartialEq)]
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

impl Kind {
    /// `json` as a value of this kind; a colour may name a palette entry.
    pub fn read(self, json: &Json, palette: &[(String, Color)]) -> Option<Value> {
        let inherit = json.as_str().is_some_and(|s| s.trim() == "inherit");
        match self {
            Self::Color => color(json, palette).map(Value::Color),
            Self::ColorOrInherit if inherit => Some(Value::Inherit),
            Self::ColorOrInherit => color(json, palette).map(Value::Color),
            Self::Length => Length::read(json).map(Value::Length),
            Self::LengthOrInherit if inherit => Some(Value::Inherit),
            Self::LengthOrInherit => Length::read(json).map(Value::Length),
            Self::Number => json.as_f64().map(|n| Value::Number(n as f32)),
            Self::Edges => Edges::read(json).map(Value::Edges),
            Self::Text => json.as_str().map(|s| Value::Text(s.to_owned())),
        }
    }

    /// This kind in the JSON Schema (`$defs` of `export::schema`).
    pub fn schema(self) -> Json {
        let def = |name: &str| json!({ "$ref": format!("#/$defs/{name}") });
        let inherit = || json!({ "const": "inherit" });
        match self {
            Self::Color => def("color"),
            Self::ColorOrInherit => json!({ "anyOf": [def("color"), inherit()] }),
            Self::Length => def("length"),
            Self::LengthOrInherit => json!({ "anyOf": [def("length"), inherit()] }),
            Self::Number => json!({ "type": "number" }),
            Self::Edges => def("edges"),
            Self::Text => json!({ "type": "string" }),
        }
    }
}

impl Value {
    /// As a theme file writes it.
    pub fn write(&self) -> Json {
        match self {
            Self::Color(c) => json!(c.to_hex()),
            Self::Length(l) => l.write(),
            Self::Number(n) => number(*n),
            Self::Edges(e) => e.write(),
            Self::Text(t) => json!(t),
            Self::Inherit => json!("inherit"),
        }
    }
}

fn color(json: &Json, palette: &[(String, Color)]) -> Option<Color> {
    let text = json.as_str()?;
    Color::parse_hex(text).or_else(|| palette.iter().find(|(n, _)| n == text).map(|(_, c)| *c))
}

/// `v` without float noise (`0.375`, not `0.375000006`).
fn short(v: f32) -> String {
    let rounded = (f64::from(v) * 10_000.).round() / 10_000.;
    let text = format!("{rounded}");
    text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
}

fn number(v: f32) -> Json {
    let rounded = (f64::from(v) * 10_000.).round() / 10_000.;
    if rounded.fract() == 0. && rounded.abs() < 1e9 {
        json!(rounded as i64)
    } else {
        json!(rounded)
    }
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
    fn lengths_and_edges_read_like_css_and_write_back_short() {
        assert_eq!(Length::parse(".25em"), Some(Length::Em(0.25)));
        assert_eq!(Length::parse("12px"), Some(Length::Px(12.)));
        assert_eq!(Length::parse("0"), Some(Length::Px(0.)));
        assert_eq!(Length::parse("1rem"), None);
        assert_eq!(Length::Em(0.25).at(16.), 4.);
        let padding = Edges::parse("12px 14px").unwrap();
        assert_eq!(padding.at(15.), [12., 14., 12., 14.]);
        assert_eq!(padding.write(), json!("12px 14px"));
        assert_eq!(Edges([Length::Px(0.); 4]).write(), json!(0));
        assert_eq!(Value::Length(Length::Em(0.375)).write(), json!("0.375em"));
        assert_eq!(Value::Number(1.75).write(), json!(1.75));
    }

    #[test]
    fn a_kind_reads_only_its_own_values() {
        let palette = vec![("ink".to_owned(), Color::parse_hex("#112233").unwrap())];
        assert_eq!(
            Kind::Color.read(&json!("ink"), &palette),
            Some(Value::Color(palette[0].1))
        );
        assert_eq!(Kind::Color.read(&json!(3), &palette), None);
        assert_eq!(
            Kind::ColorOrInherit.read(&json!("inherit"), &palette),
            Some(Value::Inherit)
        );
        assert_eq!(
            Kind::Length.read(&json!(16), &palette),
            Some(Value::Length(Length::Px(16.)))
        );
        assert_eq!(
            Kind::LengthOrInherit.read(&json!("inherit"), &palette),
            Some(Value::Inherit)
        );
        assert_eq!(Kind::Number.read(&json!("600"), &palette), None);
        assert_eq!(
            Kind::Text.read(&json!("serif"), &palette),
            Some(Value::Text("serif".into()))
        );
    }
}
