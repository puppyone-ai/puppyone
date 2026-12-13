use po_ui_templates::surface::*;

pub fn view() -> Widget {
    context_drawer()
        .child(drawer_header())
        .child(active_surface())
}
