use super::*;
#[test]
fn document_units_resolve_in_the_current_font() {
    let padding = Edges([
        Length::Px(12.),
        Length::Em(0.5),
        Length::Px(12.),
        Length::Em(0.5),
    ]);
    assert_eq!(padding.at(28.), [12., 14., 12., 14.]);
}
