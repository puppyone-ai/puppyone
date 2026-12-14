use super::*;
use core::prelude::v1::test;

#[test]
fn every_inline_part_svg_is_valid_self_contained_48x48_vector() {
    for (name, bytes) in ALL_PART_SVGS {
        let text = std::str::from_utf8(bytes).expect("valid UTF-8");
        assert!(
            text.starts_with("<svg ") && text.contains(r#"viewBox="0 0 48 48""#),
            "part `{name}` must declare canonical 48x48 viewBox"
        );
        assert!(
            !text.contains("<text") && !text.contains("var(") && !text.contains("rgba("),
            "part `{name}` must be self-contained monochrome SVG"
        );
    }
}

#[test]
fn every_inline_part_svg_rasterizes_alpha_mask_cleanly() {
    let renderer = gpui_kit::SvgRenderer::new(Arc::new(crate::assets::Assets));
    let expected = gpui_kit::size(96u32.into(), 96u32.into());
    for (name, bytes) in ALL_PART_SVGS {
        let parsed = renderer
            .parse_svg(bytes)
            .unwrap_or_else(|e| panic!("part `{name}` failed to parse: {e}"));
        let image = renderer
            .render_parsed(&parsed, gpui_kit::SvgSize::ExactSize(expected))
            .unwrap_or_else(|e| panic!("part `{name}` failed to rasterize: {e}"));
        assert_eq!(image.size(0), expected);
        assert!(
            image
                .as_bytes(0)
                .unwrap()
                .chunks_exact(4)
                .any(|px| px[3] != 0),
            "part `{name}` rasterized completely transparent"
        );
    }
}
