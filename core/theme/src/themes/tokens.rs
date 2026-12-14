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

style_tokens! {
    surface_canvas: "surface.canvas",
    surface_chrome: "surface.chrome",
    surface_panel: "surface.panel",
    surface_panel_raised: "surface.panel.raised",
    surface_overlay: "surface.overlay",
    surface_inset: "surface.inset",
    surface_editor: "surface.editor",
    surface_terminal: "surface.terminal",
    canvas: "canvas",
    chrome: "chrome",
    panel: "panel",
    panel_raised: "panel.raised",
    overlay: "overlay",
    inset: "inset",
    header: "header",
    sidebar: "sidebar",
    agent_sidebar: "agent.sidebar",
    user_bubble: "user.bubble",
    sidebar_text: "sidebar.text",
    sidebar_utility: "sidebar.utility",
    agent_sidebar_utility: "agent.sidebar.utility",
    ink_tertiary: "ink.tertiary",
    ink_faint: "ink.faint",
    terminal_fg: "terminal.fg",
    composer_edge: "composer.edge",
    composer_focus: "composer.focus",
    chat_row_hover: "chat.row.hover",
    chat_tool_action: "chat.tool.action",
    chat_tool_active: "chat.tool.active",
    chat_tool_subject: "chat.tool.subject",
    chat_tool_ok: "chat.tool.ok",
    chat_tool_bad: "chat.tool.bad",
    chat_control: "chat.control",
    chat_placeholder: "chat.placeholder",
    pane_resizer: "pane.resizer",
    pane_resizer_hover: "pane.resizer.hover",
    pane_resizer_active: "pane.resizer.active",

    control: "control",
    control_hover: "control.hover",
    text: "text",
    text_muted: "text.muted",
    text_subtle: "text.subtle",
    text_disabled: "text.disabled",
    text_inverse: "text.inverse",
    border: "border",
    border_strong: "border.strong",
    border_subtle: "border.subtle",
    divider: "divider",
    shell_divider: "shell.divider",
    header_divider: "header.divider",
    sidebar_divider: "sidebar.divider",
    hover: "hover",
    selected: "selected",
    text_selection_bg: "text.selection.bg",
    text_selection_inactive_bg: "text.selection.inactive.bg",
    active: "active",
    accent: "accent",
    accent_text: "accent.text",
    focus_ring: "focus.ring",
    danger: "danger",
    info: "info",
    success: "success",
    success_contrast: "success.contrast",
    warning: "warning",
    notification: "notification",
    notification_text: "notification.text",
    backdrop: "backdrop",
    backdrop_strong: "backdrop.strong",
    shadow: "shadow",
    text_fill_hover: "text.fill.hover",
    skeleton_base: "skeleton.base",
    skeleton_shimmer: "skeleton.shimmer",
    skeleton_edge: "skeleton.edge",
    switch_border_on: "switch.border.on",
    switch_border_off: "switch.border.off",
    switch_thumb: "switch.thumb",
    switch_thumb_shadow: "switch.thumb.shadow",
    access_active_bg: "access.active.bg",
    access_active_hover: "access.active.hover",
    access_active_border: "access.active.border",
    access_active_text: "access.active.text",
    purple: "purple",
    project_card_tab: "project.card.tab",
    project_card_hover_bg: "project.card.hover.bg",
    filetree_rail: "filetree.rail",
    tree_guide: "tree.guide",
    file_icon_body: "file.icon.body",
    file_icon_fold: "file.icon.fold",
    file_icon_stroke: "file.icon.stroke",
    file_icon_shadow: "file.icon.shadow",
    file_accent_default: "file.accent.default",
    file_accent_markdown: "file.accent.markdown",
    file_accent_json: "file.accent.json",
    file_accent_html: "file.accent.html",
    file_accent_pdf: "file.accent.pdf",
    file_accent_image: "file.accent.image",
    file_accent_audio: "file.accent.audio",
    file_accent_video: "file.accent.video",
    file_accent_code: "file.accent.code",
    file_accent_word: "file.accent.word",
    file_accent_sheet: "file.accent.sheet",
    file_accent_presentation: "file.accent.presentation",
    diff_added_bg: "diff.added.bg",
    diff_added_text: "diff.added.text",
    diff_removed_bg: "diff.removed.bg",
    diff_removed_text: "diff.removed.text",
    editor_line: "editor.line",
    json_key: "json.key",
    json_string: "json.string",
    json_number: "json.number",
    json_boolean: "json.boolean",
    json_null: "json.null",
    json_icon: "json.icon",
    scrollbar_thumb: "scrollbar.thumb",
    scrollbar_thumb_hover: "scrollbar.thumb.hover",
    cloud_titlebar_bg: "cloud.titlebar.bg",
    cloud_titlebar_text: "cloud.titlebar.text",
    cloud_titlebar_text_muted: "cloud.titlebar.text.muted",
    cloud_titlebar_text_disabled: "cloud.titlebar.text.disabled",
    cloud_titlebar_hover: "cloud.titlebar.hover",
    cloud_titlebar_active: "cloud.titlebar.active",
    cloud_titlebar_focus: "cloud.titlebar.focus",
    terminal_cursor: "terminal.cursor",
    terminal_selection: "terminal.selection",
    terminal_selection_inactive: "terminal.selection.inactive",
    terminal_black: "terminal.black",
    terminal_red: "terminal.red",
    terminal_green: "terminal.green",
    terminal_yellow: "terminal.yellow",
    terminal_blue: "terminal.blue",
    terminal_magenta: "terminal.magenta",
    terminal_cyan: "terminal.cyan",
    terminal_white: "terminal.white",
    terminal_bright_black: "terminal.bright.black",
    terminal_bright_red: "terminal.bright.red",
    terminal_bright_green: "terminal.bright.green",
    terminal_bright_yellow: "terminal.bright.yellow",
    terminal_bright_blue: "terminal.bright.blue",
    terminal_bright_magenta: "terminal.bright.magenta",
    terminal_bright_cyan: "terminal.bright.cyan",
    terminal_bright_white: "terminal.bright.white",
}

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
