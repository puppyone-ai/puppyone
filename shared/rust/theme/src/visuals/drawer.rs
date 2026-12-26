//! Drawer-only defaults. Page content, actions and viewport ownership stay native.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawerVisuals {
    pub controls: DrawerControls,
    pub lines: DrawerLines,
    pub widths: DrawerWidths,
    pub files: DrawerFileControls,
    pub settings: DrawerSettings,
    pub tints: DrawerTints,
}

impl DrawerVisuals {
    pub(super) fn validate(&self) -> Result<(), String> {
        self.controls.validate()?;
        self.lines.validate()?;
        self.widths.validate()?;
        self.files.validate()?;
        self.settings.validate()?;
        self.tints.validate()?;
        let c = self.controls;
        if !(32.0..=96.).contains(&c.header)
            || c.mark > c.header
            || c.icon > c.button
            || c.small_icon > c.button
            || c.button > self.files.toolbar
            || c.button > c.browser_bar
            || self.files.screen_icon > self.files.screen_badge
            || self.settings.color_fill > self.settings.color
        {
            return Err("Inconsistent drawer control dimensions in visuals.rs".into());
        }
        Ok(())
    }
}

measurements! {
    DrawerControls, 1.0..=96.,
    header, button, mark, icon, small_icon, action_icon, secondary_icon, status, label, compact, browser_bar, browser_link
}
measurements! {
    DrawerLines, 0.0..=8.,
    icon, action, emphasis, back, empty, upload, settings, selection
}
measurements! {
    DrawerWidths, 1.0..=1024.,
    tab, name, menu, crumb_menu, crumb, file_name, preview_name, preview_hint, search_location, message, empty_menu, screen_detail, settings_value
}
measurements! {
    DrawerFileControls, 1.0..=128.,
    toolbar, search, view_button, empty_icon, tile_art, screen_badge, screen_icon
}
measurements! {
    DrawerSettings, 1.0..=128.,
    row, appearance_row, banner_width, banner_height, mark, preview, preview_mark, preview_status, preview_icon, preview_overlap, shape, shape_mark, color, color_fill, reset_icon
}
measurements! {
    DrawerTints, 0.0..=1.,
    tab_selected, hover, separator, disabled, missing, field, browser_hover, browser_back, screen_badge, settings_row, settings_banner, danger_hover, preview_separator, preview_banner
}
