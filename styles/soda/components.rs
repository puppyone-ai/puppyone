use po_ui_templates::visuals::*;

pub fn components(v: &Visuals, dark: bool) -> Components {
    let mut c = Components::for_mode(v, dark);
    c.header_height = 40.;
    c.header_leading = v.spacing.normal;
    c.header_trailing = v.spacing.normal;
    c.header_mark = 14.;
    c.header_title_gap = v.spacing.tight;
    c.location = Location::DrawerButton;
    c.header_secondary = true;
    c.compact_account = false;
    c.machine_details = false;
    c.tile_badges = true;
    c.sidebar_width = Some(320.);
    c
}
