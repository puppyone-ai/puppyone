use po_ui_templates::surface::*;

// The shared tile and mark dimensions come from visuals.rs. Explicit
// square sizes here take precedence for the grid and the vertical rail.
pub fn view() -> Widget {
    computer_tile().child(computer_icon())
}
