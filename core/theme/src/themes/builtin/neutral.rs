use crate::{Color, Overrides, derive::palette};

pub(super) fn theme(t: &mut Overrides<Color>, dark: bool) {
    palette::apply(t, dark, Color::from_packed);
}
