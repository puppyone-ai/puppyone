use po_ui_templates::visuals::*;

pub fn components(v: &Visuals, dark: bool) -> ComponentStyles {
    let mut c = ComponentStyles::for_mode(v, dark);
    c.pane_header.height = 40.;
    c.pane_header.leading = v.spacing.normal;
    c.pane_header.trailing = v.spacing.normal;
    c.pane_header.mark = 14.;
    c.pane_header.title_gap = v.spacing.tight;
    c.pane_header.location = Location::DrawerButton;
    c.pane_header.secondary = true;
    c.sidebar.compact_account = false;
    c.sidebar.machine_details = false;
    c.computer_tile.badges = true;
    c.sidebar.width = Some(320.);
    c
}
