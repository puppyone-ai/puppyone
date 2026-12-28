//! Resolved RRGGBBAA colours, drawn from the same role list as theme.rs.
use serde::{Deserialize, Serialize};

macro_rules! style_tokens {
    ($($field:ident: $key:literal,)*) => {
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct Colors {
            $(pub $field: u32,)*
        }
        impl Colors {
            pub const KEYS: &'static [&'static str] = &[$($key,)*];
            pub fn from_fn(mut read: impl FnMut(&'static str) -> u32) -> Self {
                Self { $($field: read($key),)* }
            }
        }
    }
}
include!("../../../shared/rust/theme/src/themes/roles.rs");
