use po_ui_templates::surface::*;

pub fn view() -> Widget {
    file_card().child(file_item_body())
}
