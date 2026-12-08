mod integration_tests {
    use gpui_kit::{AssetSource, SvgRenderer, SvgSize, size};
    use po_contracts::{file_kind, formats};
    use std::sync::Arc;

    /// Exercise the actual asset-source and GPUI SVG decoder, rather than accepting
    /// a nonempty template string as evidence that a user can see the icon.
    #[test]
    fn every_semantic_icon_decodes_and_rasterizes_at_row_and_preview_sizes() {
        let assets = Arc::new(po_ui::assets::Assets);
        let renderer = SvgRenderer::new(assets.clone());
        for theme in file_kind::themes() {
            for kind in formats::SEMANTIC_KINDS {
                for logical in [14., 18., 24., 56.] {
                    let physical = (logical * 2.) as u32;
                    let icon = file_kind::resolve(
                        theme,
                        file_kind::RenderContext {
                            name: "unknown.unregistered",
                            node_type: Some(kind),
                            mime: None,
                            size: logical,
                        },
                    );
                    assert_eq!(icon.kind, *kind);
                    let colors = vec![[12, 96, 192, 255]; icon.glyph().bindings.len()];
                    let path = icon.asset_path(physical, &colors);
                    let bytes = assets.load(&path).unwrap().unwrap();
                    let parsed = renderer.parse_svg(&bytes).unwrap_or_else(|e| {
                        panic!("{theme}/{kind}/{logical} cannot be decoded: {e}")
                    });
                    let expected = size(physical.into(), physical.into());
                    let image = renderer
                        .render_parsed(&parsed, SvgSize::ExactSize(expected))
                        .unwrap();
                    assert_eq!(image.frame_count(), 1);
                    assert_eq!(image.size(0), expected);
                    assert!(
                        image
                            .as_bytes(0)
                            .unwrap()
                            .chunks_exact(4)
                            .any(|p| p[3] != 0),
                        "{theme}/{kind}/{logical} is transparent"
                    );
                }
            }
        }
    }

    /// Exercise `resvg` decoding & rasterization on every v1.2.3 static composite
    /// (`file-tiles/*`) and shadow-less body layer (`file-tiles-body/*`) across all
    /// 24 kinds (including `folder-empty`), light/dark modes, and 18px/48px sizes.
    #[test]
    fn every_v1_2_3_file_tile_static_and_body_svg_rasterizes_cleanly() {
        let assets = Arc::new(po_ui::assets::Assets);
        let renderer = SvgRenderer::new(assets.clone());
        let mut kinds: Vec<&str> = formats::SEMANTIC_KINDS.to_vec();
        kinds.push("folder-empty");
        assert_eq!(kinds.len(), 24);

        for kind in kinds {
            for mode in ["light", "dark"] {
                for physical in [36u32, 96u32] {
                    for prefix in ["file-tiles", "file-tiles-body"] {
                        let path = format!("{prefix}/{kind}/{mode}/{physical}");
                        let bytes = assets
                            .load(&path)
                            .unwrap()
                            .unwrap_or_else(|| panic!("missing `{path}`"));
                        let parsed = renderer
                            .parse_svg(&bytes)
                            .unwrap_or_else(|e| panic!("`{path}` failed to parse: {e}"));
                        let expected = size(physical.into(), physical.into());
                        let image = renderer
                            .render_parsed(&parsed, SvgSize::ExactSize(expected))
                            .unwrap_or_else(|e| panic!("`{path}` failed to rasterize: {e}"));
                        assert_eq!(image.size(0), expected);
                        assert!(
                            image
                                .as_bytes(0)
                                .unwrap()
                                .chunks_exact(4)
                                .any(|p| p[3] != 0),
                            "`{path}` rasterized completely transparent"
                        );
                    }
                }
            }
        }
    }
}
