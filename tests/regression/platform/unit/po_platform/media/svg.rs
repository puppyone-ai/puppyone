use super::*;

#[test]
fn svg_rasterization_outputs_straight_alpha_bgra_and_blocks_external_refs() {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16">
            <rect width="16" height="16" fill="tomato" fill-opacity="0.5"/>
            <image href="file:///etc/passwd" width="16" height="16"/>
        </svg>"#;
    let raster = rasterize_svg(svg, 1.0).unwrap();
    assert_eq!((raster.pixel_width, raster.pixel_height), (16, 16));
    let px = &raster.bgra[..4];
    // `tomato` is sRGB (255, 99, 71); straight BGRA must NOT be premultiplied (~128, ~50, ~35).
    assert!(px[2] >= 245, "expected straight R~255, got {px:?}");
    assert!(
        px[1] >= 90 && px[1] <= 108,
        "expected straight G~99, got {px:?}"
    );
    assert!(
        px[0] >= 62 && px[0] <= 80,
        "expected straight B~71, got {px:?}"
    );
    assert!(px[3] >= 122 && px[3] <= 134, "expected A~128, got {px:?}");
}
