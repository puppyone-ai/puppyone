use po_ui_templates::visuals::*;

// Independent roles share the same initial rhythm. A style may change
// just one of them after calling Components::for_mode(v, dark).
pub fn components(v: &Visuals, _dark: bool) -> Components {
    Components {
        header_height: 52.,
        header_leading: v.spacing.panel,
        header_trailing: v.spacing.group,
        header_mark: 16.,
        header_title_gap: v.spacing.control,
        location: Location::Pane,
        header_secondary: false,
        compact_account: true,
        machine_details: true,
        tile_badges: false,
        sidebar_width: None,
        tile_center: 30.,
        sidebar_divider: v.spacing.group,
        sidebar_customization: v.spacing.group,
        attachment_padding: v.spacing.group,
        launcher_inset: v.spacing.group,
        new_machine_gap: v.spacing.group,
        dialog_padding: v.spacing.group,
        prompt_padding: v.spacing.group,
        history_padding: v.spacing.group,
        model_menu_gap: v.spacing.group,
        code_padding: v.spacing.group,
    }
}
