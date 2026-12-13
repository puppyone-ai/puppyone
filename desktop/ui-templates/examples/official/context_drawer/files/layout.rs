use po_ui_templates::surface::*;

pub fn view() -> Widget {
    files_page().child(files_toolbar()).child(file_viewport())
}
