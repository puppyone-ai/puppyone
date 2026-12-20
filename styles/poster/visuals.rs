use po_ui_templates::visuals::Visuals;

pub fn visuals(dark: bool) -> Visuals {
    Visuals {
        conversation: None,
        ..Visuals::for_mode(dark)
    }
}
