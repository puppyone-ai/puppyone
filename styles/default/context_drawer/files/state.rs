use po_ui_templates::surface::*;

pub fn view() -> Widget {
    files_state().child(native_body())
}
