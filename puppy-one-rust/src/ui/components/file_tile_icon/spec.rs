//! Asset registry and HiDPI dark/light SVG resolver for the v1.2.1 tactile
//! skeuomorphic file & folder icon library (`assets/library/file-tiles/*.svg`).
//!
//! Architecture:
//! - Every canonical semantic kind in [`po_contracts::formats::SEMANTIC_KINDS`]
//!   maps 1:1 to a standalone, inspectable `48×48` SVG file under
//!   `assets/library/file-tiles/<kind>.svg` (zero `<text>` elements, zero font
//!   dependencies, true `evenodd` cutouts for transparent reel holes).
//! - [`file_tile_svg`] resolves `file-tiles/<kind>/<dark|light>/<physical>` on
//!   demand for GPUI's `img()` rasterizer, scaling `width`/`height` to exact
//!   physical HiDPI pixels and applying the dark/light contact-shadow and code
//!   sheet border tokens without mutating the source assets.
use crate::assets;
use po_contracts::formats;

const LIGHT_SHADOW_ATTRS: &str = r##"fill="#463214" fill-opacity="0.17""##;
const DARK_SHADOW_ATTRS: &str = r##"fill="#000000" fill-opacity="0.65""##;
const LIGHT_CODE_SHEET: &str = r##"data-role="code-sheet" x="10" y="5" width="28" height="38.5" rx="0.9" fill="#2b2a27" stroke="#2b2a27""##;
const DARK_CODE_SHEET: &str = r##"data-role="code-sheet" x="10" y="5" width="28" height="38.5" rx="0.9" fill="#2b2a27" stroke="#4a4844""##;

/// Returns the canonical asset kind for any classified semantic kind, falling
/// back cleanly to `"file"` for unknown kinds.
pub(super) fn canonical_kind(kind: &str) -> &'static str {
    formats::SEMANTIC_KINDS
        .iter()
        .copied()
        .find(|&known| known == kind)
        .unwrap_or("file")
}

/// Builds the immutable GPUI `Resource::Embedded` key for a v1.2.1 tile icon.
///
/// The key encodes `(kind, dark, physical)` so Light/Dark switches and Retina
/// display scale changes never reuse stale rasterized textures.
pub(super) fn tile_asset_path(kind: &str, dark: bool, physical: u32) -> String {
    let kind = canonical_kind(kind);
    let mode = if dark { "dark" } else { "light" };
    format!("file-tiles/{kind}/{mode}/{physical}")
}

/// Resolves a `file-tiles/<kind>/<dark|light>/<physical>` asset request into
/// HiDPI SVG bytes ready for GPUI's `resvg` rasterizer.
pub fn file_tile_svg(path: &str) -> Option<Vec<u8>> {
    let mut parts = path.strip_prefix("file-tiles/")?.split('/');
    let kind = parts.next()?;
    let mode = parts.next()?;
    let physical: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=4096).contains(&physical) {
        return None;
    }
    let dark = match mode {
        "dark" => true,
        "light" => false,
        _ => return None,
    };
    if !formats::SEMANTIC_KINDS.contains(&kind) {
        return None;
    }
    let raw = assets::embedded(&format!("library/file-tiles/{kind}.svg"))?;
    let template = std::str::from_utf8(raw).ok()?;
    let mut svg = template.replace(
        r#"width="48" height="48""#,
        &format!(r#"width="{physical}" height="{physical}""#),
    );
    if dark {
        svg = svg
            .replace(LIGHT_SHADOW_ATTRS, DARK_SHADOW_ATTRS)
            .replace(LIGHT_CODE_SHEET, DARK_CODE_SHEET);
    }
    Some(svg.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn every_semantic_kind_has_a_valid_embedded_v1_2_1_svg_asset() {
        for &kind in formats::SEMANTIC_KINDS {
            let embedded_path = format!("library/file-tiles/{kind}.svg");
            let bytes = assets::embedded(&embedded_path)
                .unwrap_or_else(|| panic!("missing embedded v1.2.1 tile asset `{embedded_path}`"));
            let text = std::str::from_utf8(bytes).expect("valid UTF-8 SVG");
            assert!(
                text.starts_with("<svg ") && text.contains(r#"viewBox="0 0 48 48""#),
                "{embedded_path} must declare canonical 48x48 viewBox"
            );
            assert!(
                !text.contains("<text") && !text.contains("var(") && !text.contains("rgba("),
                "{embedded_path} must be self-contained vector SVG without <text>, var(), or rgba()"
            );
            assert!(
                text.contains(LIGHT_SHADOW_ATTRS),
                "{embedded_path} must carry canonical contact shadow marker"
            );

            for (dark, size) in [(false, 48), (true, 96), (true, 36)] {
                let key = tile_asset_path(kind, dark, size);
                let rendered = String::from_utf8(
                    file_tile_svg(&key)
                        .unwrap_or_else(|| panic!("failed to resolve `{key}`")),
                )
                .unwrap();
                assert!(rendered.contains(&format!(r#"width="{size}" height="{size}""#)));
                if dark {
                    assert!(rendered.contains(DARK_SHADOW_ATTRS));
                    assert!(!rendered.contains(LIGHT_SHADOW_ATTRS));
                } else {
                    assert!(rendered.contains(LIGHT_SHADOW_ATTRS));
                }
            }
        }
    }

    #[test]
    fn code_and_video_svgs_preserve_dark_border_and_transparent_cutouts() {
        let code_light =
            String::from_utf8(file_tile_svg("file-tiles/code/light/96").unwrap()).unwrap();
        let code_dark =
            String::from_utf8(file_tile_svg("file-tiles/code/dark/96").unwrap()).unwrap();
        assert!(code_light.contains(r##"stroke="#2b2a27""##));
        assert!(code_dark.contains(r##"stroke="#4a4844""##));

        let video = String::from_utf8(file_tile_svg("file-tiles/video/dark/96").unwrap()).unwrap();
        assert!(
            video.contains(r#"fill-rule="evenodd""#),
            "video reel must use evenodd cutouts so holes stay transparent on hover and every theme"
        );
    }

    #[test]
    fn malformed_tile_requests_are_rejected() {
        for bad in [
            "file-tiles/../folder/dark/48",
            "file-tiles/unknown/dark/48",
            "file-tiles/folder/sepia/48",
            "file-tiles/folder/dark/0",
            "file-tiles/folder/dark/4097",
            "file-tiles/folder/dark/48/extra",
            "other/folder/dark/48",
        ] {
            assert!(file_tile_svg(bad).is_none(), "expected rejection for `{bad}`");
        }
    }
}
