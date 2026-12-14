//! The token table: every colour a theme may set, listed once. The theme
//! file's keys, the resolved [`Style`], the web content's `--po-*` names and
//! the JSON Schema all come from this one list.
//!
//! A key is the product's role name with dots between its words
//! (`text.muted`); its web name swaps the dots for dashes (`--po-text-muted`).
use crate::color::Color;

macro_rules! style_tokens {
    ($($field:ident: $key:literal,)*) => {
        /// Every colour of one theme in one appearance, resolved.
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Style<C = Color> {
            $(pub $field: C,)*
        }

        /// Theme-file keys of [`Style`], in table order.
        pub const STYLE_KEYS: &[&str] = &[$($key,)*];

        impl<C> Default for Style<Option<C>> {
            fn default() -> Self {
                Self { $($field: None,)* }
            }
        }

        impl<C> Style<Option<C>> {
            pub(crate) fn overrides(self, color: &impl Fn(C) -> Color) -> Vec<(usize, Color)> {
                [$(self.$field,)*].into_iter().enumerate()
                    .filter_map(|(i, v)| v.map(|v| (i, color(v)))).collect()
            }
        }

        impl<C: Copy> Style<C> {
            /// From one colour per key, in table order.
            pub(crate) fn from_slots(slots: &[C; STYLE_KEYS.len()]) -> Self {
                let mut next = slots.iter();
                $(let $field = *next.next().expect("one colour per key");)*
                Self { $($field,)* }
            }

            /// `(key, colour)` in table order.
            pub fn entries(&self) -> [(&'static str, C); STYLE_KEYS.len()] {
                [$(($key, self.$field),)*]
            }

            /// The colour of theme-file key `key`.
            pub fn get(&self, key: &str) -> Option<C> {
                match key {
                    $($key => Some(self.$field),)*
                    _ => None,
                }
            }
        }

        impl<C> Style<C> {
            /// The same colours through `f` (e.g. into the UI toolkit's type).
            pub fn map<D>(self, f: impl Fn(C) -> D) -> Style<D> {
                Style { $($field: f(self.$field),)* }
            }
        }
    };
}

include!("roles.rs");

/// The position of `key` in [`STYLE_KEYS`].
pub fn style_index(key: &str) -> Option<usize> {
    STYLE_KEYS.iter().position(|k| *k == key)
}

/// The CSS custom property web content reads for `key`
/// (`text.muted` → `--po-text-muted`).
pub fn css_var(key: &str) -> String {
    format!("--po-{}", key.replace('.', "-"))
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn every_key_is_unique_and_maps_back_from_its_web_name() {
        for (i, key) in STYLE_KEYS.iter().enumerate() {
            assert_eq!(style_index(key), Some(i), "{key} is listed twice");
            let web = css_var(key);
            let back = web.trim_start_matches("--po-").replace('-', ".");
            assert_eq!(&back, key);
            assert!(
                key.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.'),
                "{key}"
            );
        }
    }
}
