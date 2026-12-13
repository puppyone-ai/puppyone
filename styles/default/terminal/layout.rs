use po_ui_templates::surface::*;

pub fn view() -> Widget {
    terminal_page().child(terminal_grid())
}
