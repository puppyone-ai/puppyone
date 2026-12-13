use po_ui_templates::surface::*;

pub fn view() -> Widget {
    file_tree_row().child(native_body())
}
