use super::*;
#[test]
fn product_registry_is_exhaustive_and_preserves_geometry() {
    assert_eq!(
        ProductIcon::ALL.len(),
        data()["icons"].as_object().unwrap().len()
    );
    for icon in ProductIcon::ALL {
        assert!(icon_svg(&format!("icons/product-{}.svg", icon.id())).is_some());
    }
    let home = String::from_utf8(icon_svg("icons/house@1.65.svg").unwrap()).unwrap();
    assert!(home.contains("stroke-width=\"1.815\""));
    let cloud = String::from_utf8(icon_svg("icons/cloud-off@1.7.svg").unwrap()).unwrap();
    assert!(cloud.contains("stroke-width=\"5.100\""));
    assert!(cloud.contains("stroke-width=\"1.700\""));
    assert!(icon_svg("icons/house@NaN.svg").is_none());
    assert!(icon_svg("icons/not-a-product-meaning.svg").is_none());
    assert_eq!(
        icon_svg("icons/folder.svg"),
        icon_svg("icons/folder-closed.svg")
    );
}
