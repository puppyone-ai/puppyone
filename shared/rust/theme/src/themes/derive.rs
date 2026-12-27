//! Resolve missing roles after overlaying all user and built-in colours.
//! The checked-in Default is trusted. Installed packages provide data only.
use crate::{Appearance, Color, Edges, Length, Overrides, Style};

#[path = "../../../../../styles/default/palette.rs"]
pub(super) mod palette;

pub fn fill(style: &mut Style<Option<Color>>, appearance: Appearance) {
    palette::derived(
        style,
        appearance == Appearance::Dark,
        Color::mix,
        Color::TRANSPARENT,
    );
}

#[cfg(test)]
#[path = "../../../../../tests/regression/ui/unit/po_theme/themes/derive.rs"]
mod unit_tests;
