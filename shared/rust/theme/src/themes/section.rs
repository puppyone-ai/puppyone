//! Document sections (`markdown`, `table`): typed values besides colours.
//! One [`section!`] declares a section's keys once; the theme file's keys,
//! the resolved struct and the JSON Schema come from it. A key no theme in
//! the chain sets follows the section's [`Rule`], over the theme's resolved
//! colours and the section's own values.
use crate::{
    color::Color,
    tokens::Style,
    value::{Kind, Value},
};

/// What a rule reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ref {
    /// A colour of the theme's `style`.
    Style(&'static str),
    /// Another key of the same section.
    Own(&'static str),
}

/// How one value follows others.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rule {
    /// The same as another key.
    Same(Ref),
    /// Colours mixed in sRGB with premultiplied alpha; weights that sum
    /// below 1 leave the rest transparent.
    Mix(&'static [(Ref, f32)]),
}

/// One section's values: `set` (what the theme chain states, by key
/// index), the rest by `rule`. Also returns the keys left without a value.
pub(crate) fn resolve(
    keys: &[(&'static str, Kind)],
    set: Vec<Option<Value>>,
    rule: &dyn Fn(&str) -> Option<Rule>,
    style: &Style,
) -> (Vec<Value>, Vec<&'static str>) {
    let mut resolver = Resolver {
        keys,
        rule,
        style,
        visiting: vec![false; keys.len()],
        done: set,
    };
    let mut values = Vec::with_capacity(keys.len());
    let mut missing = Vec::new();
    for (index, (key, kind)) in keys.iter().enumerate() {
        match resolver.value(index) {
            Some(value) => values.push(value),
            None => {
                missing.push(*key);
                values.push(match kind {
                    Kind::Color => Value::Color(Color::TRANSPARENT),
                    _ => Value::Inherit,
                });
            }
        }
    }
    (values, missing)
}

struct Resolver<'a> {
    keys: &'a [(&'static str, Kind)],
    rule: &'a dyn Fn(&str) -> Option<Rule>,
    style: &'a Style,
    done: Vec<Option<Value>>,
    visiting: Vec<bool>,
}

impl Resolver<'_> {
    fn value(&mut self, index: usize) -> Option<Value> {
        if let Some(value) = &self.done[index] {
            return Some(value.clone());
        }
        if self.visiting[index] {
            return None;
        }
        let rule = (self.rule)(self.keys[index].0)?;
        self.visiting[index] = true;
        let value = match rule {
            Rule::Same(from) => self.read(from),
            Rule::Mix(parts) => {
                let colors: Option<Vec<(Color, f32)>> = parts
                    .iter()
                    .map(|(from, weight)| match self.read(*from) {
                        Some(Value::Color(c)) => Some((c, *weight)),
                        _ => None,
                    })
                    .collect();
                colors.map(|c| Value::Color(Color::mix_all(&c)))
            }
        };
        self.visiting[index] = false;
        self.done[index] = value.clone();
        value
    }

    fn read(&mut self, from: Ref) -> Option<Value> {
        match from {
            Ref::Style(key) => self.style.get(key).map(Value::Color),
            Ref::Own(key) => {
                let index = self.keys.iter().position(|(k, _)| *k == key)?;
                self.value(index)
            }
        }
    }
}

/// Declare a section: its settable keys (field, kind, key), then the
/// `scaled` fields that take one of three keys by text scale.
macro_rules! section {
    (
        $(#[$doc:meta])*
        $name:ident, $patch:ident {
            $($field:ident: $kind:ident = $key:literal,)*
        }
        scaled {
            $($role:ident: $role_kind:ident = [$small:ident, $medium:ident, $large:ident],)*
        }
    ) => {
        $(#[$doc])*
        pub struct $name<C = $crate::color::Color> {
            $(pub $field: section!(@ty $kind C),)*
            $(pub $role: section!(@ty $role_kind C),)*
        }

        /// Sparse Rust input. Only the fields supplied by the author override the base.
        pub struct $patch<C> {
            $(pub $field: Option<section!(@ty $kind C)>,)*
        }
        impl<C> Default for $patch<C> {
            fn default() -> Self {
                Self { $($field: None,)* }
            }
        }
        impl<C> $patch<C> {
            pub(crate) fn overrides(self, color: &impl Fn(C) -> $crate::Color) -> Vec<(usize, $crate::Value)> {
                use $crate::value::ToValue;
                [$(self.$field.map(|v| section!(@map $kind v, color).to_value()),)*]
                    .into_iter().enumerate()
                    .filter_map(|(i, v)| v.map(|value| (i, value))).collect()
            }
        }

        // By hand: `derive` does not read macro-written field types.
        impl<C: Clone> Clone for $name<C> {
            fn clone(&self) -> Self {
                Self {
                    $($field: self.$field.clone(),)*
                    $($role: self.$role.clone(),)*
                }
            }
        }

        impl<C: PartialEq> PartialEq for $name<C> {
            fn eq(&self, other: &Self) -> bool {
                true $(&& self.$field == other.$field)* $(&& self.$role == other.$role)*
            }
        }

        impl<C: std::fmt::Debug> std::fmt::Debug for $name<C> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($name))
                    $(.field(stringify!($field), &self.$field))*
                    $(.field(stringify!($role), &self.$role))*
                    .finish()
            }
        }

        impl $name {
            /// The keys a theme file may set, in table order.
            pub const KEYS: &'static [(&'static str, $crate::value::Kind)] =
                &[$(($key, $crate::value::Kind::$kind),)*];

            /// From one value per key, in table order; scaled fields at
            /// the medium scale.
            pub(crate) fn from_values(values: Vec<$crate::value::Value>) -> Self {
                let mut next = values.into_iter();
                $(
                    let $field = $crate::value::FromValue::from_value(
                        next.next().expect("one value per key"),
                    );
                )*
                Self {
                    $($role: $medium,)*
                    $($field,)*
                }
            }

            /// `(field name, value)` of every field, scaled ones last.
            pub fn fields(&self) -> Vec<(&'static str, $crate::value::Value)> {
                vec![
                    $((stringify!($field), $crate::value::ToValue::to_value(&self.$field)),)*
                    $((stringify!($role), $crate::value::ToValue::to_value(&self.$role)),)*
                ]
            }
        }

        impl<C> $name<C> {
            /// The scaled fields at text scale `scale`.
            #[allow(unused_variables, unused_mut)]
            pub fn at(mut self, scale: $crate::value::Scale) -> Self {
                $(
                    self.$role = match scale {
                        $crate::value::Scale::Small => self.$small,
                        $crate::value::Scale::Medium => self.$medium,
                        $crate::value::Scale::Large => self.$large,
                    };
                )*
                self
            }

            /// The same values with every colour through `f`.
            pub fn map_colors<D>(self, f: impl Fn(C) -> D) -> $name<D> {
                $name {
                    $($field: section!(@map $kind self.$field, f),)*
                    $($role: self.$role,)*
                }
            }
        }
    };
    (@ty Color $c:ident) => { $c };
    (@ty ColorOrInherit $c:ident) => { Option<$c> };
    (@ty Length $c:ident) => { $crate::value::Length };
    (@ty LengthOrInherit $c:ident) => { Option<$crate::value::Length> };
    (@ty Number $c:ident) => { f32 };
    (@ty Edges $c:ident) => { $crate::value::Edges };
    (@ty Text $c:ident) => { String };
    (@map Color $v:expr, $f:ident) => { $f($v) };
    (@map ColorOrInherit $v:expr, $f:ident) => { $v.map(&$f) };
    (@map $other:ident $v:expr, $f:ident) => { $v };
}

pub(crate) use section;
