//! Resolve missing roles after overlaying all user and built-in colours.
//! The checked-in Default is trusted. Installed packages provide data only.
use crate::{Appearance, Color, Edges, Length, Overrides, Style};

#[path = "../../../../styles/default/palette.rs"]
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
mod unit_tests {
    use super::*;

    #[test]
    fn sparse_roles_follow_their_inputs_without_overwriting_explicit_values() {
        for mode in [Appearance::Light, Appearance::Dark] {
            let accent = Color::from_packed(0x234d90ff);
            let mut style = Style {
                accent: Some(accent),
                composer_focus: Some(Color::TRANSPARENT),
                text: Some(accent),
                ..Default::default()
            };
            fill(&mut style, mode);
            assert_eq!(style.pane_resizer_active, Some(accent));
            assert_eq!(style.composer_focus, Some(Color::TRANSPARENT));
            assert_eq!(style.header_divider, style.shell_divider);
            assert!(style.composer_edge.is_some());
            assert!(style.terminal_selection_inactive.is_some());
            assert_eq!(
                style.terminal_selection_inactive,
                style.text_selection_inactive_bg
            );
            assert_eq!(style.panel, None);
            let resolved = style;
            fill(&mut style, mode);
            assert_eq!(style, resolved);
        }
    }
}
