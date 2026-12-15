use po_ui_templates::surface::*;

pub fn view() -> Widget {
    launcher()
        .place_button(PlaceButton {
            height_px: 28,
            left_px: 8,
            right_px: 8,
            gap_px: 7,
            radius_px: 6,
            icon_px: 16,
            fill: PlaceFill::Transparent,
            chevron_separator: true,
        })
        .child(launcher_body())
}
