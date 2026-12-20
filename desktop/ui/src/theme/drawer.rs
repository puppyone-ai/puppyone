//! Project the active Rust drawer roles once for each palette. The file list
//! and a file preview share navigation colours, including disabled actions.
use super::{Theme, alpha, mix, visuals};
use gpui::Rgba;

#[derive(Clone, Copy)]
pub struct DrawerColors {
    pub selected: Rgba,
    pub selected_hover: Rgba,
    pub hover: Rgba,
    pub separator: Rgba,
    pub disabled: Rgba,
    pub missing: Rgba,
    pub field: Rgba,
    pub browser_hover: Rgba,
    pub browser_back: Rgba,
    pub screen_badge: Rgba,
    pub settings_row: Rgba,
    pub settings_banner: Rgba,
    pub danger_hover: Rgba,
    pub preview_separator: Rgba,
    pub preview_banner: Rgba,
    pub preview_tile: Rgba,
    pub preview_hover: Rgba,
    pub neutral_tile: Rgba,
}

impl Theme {
    pub fn drawer_colors(&self) -> DrawerColors {
        visuals::in_mode(self.dark, |v| {
            let d = v.drawer.tints;
            let shared = v.tints;
            let canvas = self.agent();
            DrawerColors {
                selected: if self.agent_stage {
                    alpha(self.hover, d.tab_selected)
                } else {
                    self.selected
                },
                selected_hover: if self.agent_stage {
                    self.hover
                } else {
                    self.selected
                },
                hover: if self.agent_stage {
                    alpha(self.hover, d.hover)
                } else {
                    self.hover
                },
                separator: mix(self.subtle, self.border, d.separator),
                disabled: mix(self.subtle, self.border, d.disabled),
                missing: alpha(self.subtle, d.missing),
                field: if self.dark {
                    alpha(self.hover, d.field)
                } else {
                    mix(self.hover, self.sidebar, d.field)
                },
                browser_hover: alpha(self.hover, d.browser_hover),
                browser_back: mix(self.text, self.muted, d.browser_back),
                screen_badge: alpha(
                    if self.dark { self.text } else { self.hover },
                    d.screen_badge,
                ),
                settings_row: alpha(self.hover, d.settings_row),
                settings_banner: mix(self.text, canvas, d.settings_banner),
                danger_hover: alpha(self.danger, d.danger_hover),
                preview_separator: alpha(self.muted, d.preview_separator),
                preview_banner: mix(self.text, canvas, d.preview_banner),
                preview_tile: if self.dark {
                    alpha(self.text, shared.mark_preview)
                } else {
                    mix(self.sidebar, self.canvas, shared.mark_preview_surface)
                },
                preview_hover: alpha(self.text, shared.mark_hover),
                neutral_tile: mix(self.text, canvas, shared.neutral_tile),
            }
        })
    }
}
