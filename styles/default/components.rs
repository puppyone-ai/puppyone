use po_ui_templates::visuals::*;

// Sparse styles start with ComponentStyles::for_mode(v, dark).
pub fn components(v: &Visuals, _dark: bool) -> ComponentStyles {
    ComponentStyles {
        pane_header: PaneHeader {
            height: v.drawer.controls.header,
            leading: v.spacing.group,
            trailing: v.spacing.group,
            mark: 17.,
            title_gap: v.spacing.tight,
            secondary: true,
            location: Location::Pane,
        },
        sidebar: SidebarStyle {
            compact_account: true,
            machine_details: true,
            width: None,
            divider: v.spacing.group,
            customization: v.spacing.group,
        },
        computer_tile: ComputerTileStyle {
            badges: false,
            center: 30.,
            size: v.sidebar.tile_size,
            mark: v.sidebar.mark_size,
        },
        composer: ComposerStyle {
            attachment_padding: v.spacing.group,
            prompt_padding: v.spacing.group,
            model_menu_gap: v.spacing.group,
        },
        launcher: LauncherStyle {
            inset: v.spacing.group,
            new_machine_gap: v.spacing.group,
        },
        dialog: DialogStyle {
            padding: v.spacing.group,
        },
        history: HistoryStyle {
            padding: v.spacing.group,
        },
        markdown: MarkdownStyle {
            code_padding: v.spacing.group,
        },
        path_heading: PathHeading {
            height: 32.,
            margin_top: v.spacing.normal,
            inset: v.spacing.normal,
            padding: v.sidebar.row_inset,
        },
        drawer: DrawerStyle {
            divider: DrawerDivider::Inset(v.spacing.group),
            header_secondary: false,
            reading: Some(DrawerReading::balanced()),
        },
    }
}
