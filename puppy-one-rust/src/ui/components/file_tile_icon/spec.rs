//! Asset registry, layered body extractor, and HiDPI dark/light SVG resolver
//! for the v1.2.3 tactile skeuomorphic file & folder icon library
//! (`assets/library/file-tiles/*.svg`).
//!
//! Architecture:
//! - Every canonical semantic kind in [`po_contracts::formats::SEMANTIC_KINDS`]
//!   plus `"folder-empty"` (24 visual kinds total) maps 1:1 to a standalone,
//!   inspectable `48×48` SVG file under `assets/library/file-tiles/<kind>.svg`
//!   (zero `<text>` elements, zero font dependencies, true `evenodd` cutouts).
//! - [`file_tile_svg`] resolves two immutable asset namespaces for GPUI:
//!   - `file-tiles/<kind>/<dark|light>/<physical>`: full static composite icon
//!     (used at 16–18px in List/Search views and when Reduce Motion is active).
//!   - `file-tiles-body/<kind>/<dark|light>/<physical>`: static body layer with
//!     the contact shadow and animated moving part removed, so the interactive
//!     48px Grid painter can animate shadow, body, and moving flap/curl/lid/cap/
//!     reels on the GPU with zero per-frame SVG re-rasterization.
use crate::assets;
use po_contracts::formats;

/// Dedicated asset kind for an empty folder (v1.2.3 `folder0`: no peeking paper).
pub const EMPTY_FOLDER_KIND: &str = "folder-empty";

/// All 24 visual tile kinds (23 canonical semantic kinds + empty folder).
#[cfg(test)]
pub const ALL_TILE_KINDS: &[&str] = &[
    "folder",
    EMPTY_FOLDER_KIND,
    "app",
    "context-map",
    "workflow",
    "whiteboard",
    "markdown",
    "json",
    "html",
    "pdf",
    "word",
    "excel",
    "spreadsheet",
    "presentation",
    "database",
    "code",
    "image",
    "audio",
    "video",
    "archive",
    "document",
    "text",
    "binary",
    "file",
];

const LIGHT_SHADOW_ATTRS: &str = r##"fill="#463214" fill-opacity="0.17""##;
const DARK_SHADOW_ATTRS: &str = r##"fill="#000000" fill-opacity="0.65""##;
const LIGHT_CODE_SHEET: &str = r##"data-role="code-sheet" x="10" y="5" width="28" height="38.5" rx="0.9" fill="#2b2a27" stroke="#2b2a27""##;
const DARK_CODE_SHEET: &str = r##"data-role="code-sheet" x="10" y="5" width="28" height="38.5" rx="0.9" fill="#2b2a27" stroke="#4a4844""##;

/// Static body-only SVG templates for kinds whose animated moving part sits on
/// top of a multi-color body. Shadow and moving part are painted separately in
/// [`super::paint`].
const FOLDER_BODY_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><path d="M6 13.5a2 2 0 0 1 2-2h9.5l2.6 2.8H40a2 2 0 0 1 2 2V42H6z" fill="#CFA95A"/><defs><linearGradient id="fi" x1="0" y1="19" x2="0" y2="27" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#C6A052"/><stop offset="1" stop-color="#7E5F22"/></linearGradient></defs><rect x="6.6" y="18.4" width="34.8" height="9" rx="1" fill="url(#fi)"/></svg>"##;

const ARCHIVE_BODY_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><path d="M6 19.5l4.2-7.5h27.6l4.2 7.5z" fill="#6b4a2a"/><rect x="6" y="19.5" width="36" height="24" fill="#C89A62"/><rect x="6" y="19.5" width="36" height="1.4" fill="#b4864f"/><rect x="20.9" y="19.5" width="6.2" height="10" fill="#EFDCB4"/><rect x="9.5" y="33" width="10" height="7" rx="0.5" fill="#F7F1E3"/><path d="M11 35.6h7M11 37.8h4.5" stroke="#b8b0a1" stroke-width="0.8" stroke-linecap="round"/></svg>"##;

const DATABASE_BODY_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><path d="M12 10.5v25c0 2.2 5.4 4 12 4s12-1.8 12-4v-25" fill="#397c8f"/><path d="M12 19c0 2.2 5.4 4 12 4s12-1.8 12-4M12 27.3c0 2.2 5.4 4 12 4s12-1.8 12-4" stroke="#2a5f6d" stroke-width="1.2" fill="none"/><ellipse cx="24" cy="10.5" rx="12" ry="4" fill="#1f4c58"/></svg>"##;

const AUDIO_BODY_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><rect x="4" y="12" width="40" height="27" rx="2.5" fill="#2f2d2a"/><rect x="7.5" y="14.5" width="33" height="15" rx="1.3" fill="#F3EEE2"/><path d="M7.5 15.8a1.3 1.3 0 0 1 1.3-1.3h30.4a1.3 1.3 0 0 1 1.3 1.3V18h-33z" fill="#8465a5"/><rect x="14" y="20.5" width="20" height="7" rx="3.5" fill="#2f2d2a"/><path d="M12.5 39l1.8-6h19.4l1.8 6z" fill="#46433f"/></svg>"##;

const VIDEO_BODY_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><rect x="21" y="36.4" width="24" height="7" fill="#2a2926"/><rect x="23.5" y="37.2" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="23.5" y="41.5" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="26.1" y="37.2" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="26.1" y="41.5" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="28.7" y="37.2" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="28.7" y="41.5" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="31.3" y="37.2" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="31.3" y="41.5" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="33.9" y="37.2" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="33.9" y="41.5" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="36.5" y="37.2" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="36.5" y="41.5" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="39.1" y="37.2" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="39.1" y="41.5" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="41.7" y="37.2" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="41.7" y="41.5" width="1.3" height="1.1" rx="0.2" fill="#d9d3c6"/><rect x="30" y="38.9" width="5" height="2" fill="#6fa3b2"/><rect x="36.5" y="38.9" width="5" height="2" fill="#6fa3b2"/></svg>"##;

const APP_BODY_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48" fill="none"><rect x="8" y="8" width="32" height="32" rx="8.5" fill="#bd5d34"/></svg>"##;

/// Contact-shadow geometry `(cx, cy, rx)` in canonical `48×48` SVG units.
/// Every shadow shares `ry = 1.8`.
pub(super) fn shadow_spec(kind: &str) -> (f32, f32, f32) {
    match kind {
        "folder" | EMPTY_FOLDER_KIND => (24.0, 44.4, 18.0),
        "word" | "document" | "pdf" => (24.0, 44.5, 15.0),
        "presentation" => (24.0, 40.8, 19.0),
        "image" => (24.0, 43.6, 15.0),
        "audio" => (24.0, 40.4, 19.0),
        "video" => (26.0, 43.8, 19.0),
        "archive" => (24.0, 44.2, 19.0),
        "database" | "app" => (24.0, 43.4, 14.0),
        "whiteboard" => (24.0, 42.6, 17.0),
        _ => (24.0, 44.4, 14.0),
    }
}

/// Specification for the shared v1.2.3 bottom-right corner curl on all 15 paper
/// types (`markdown`, `text`, `document`, `word`, `pdf`, `excel`, `spreadsheet`,
/// `html`, `code`, `json`, `context-map`, `workflow`, `binary`, `file`,
/// `whiteboard`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CurlSpec {
    pub x: f32,
    pub y: f32,
    pub rot_deg: f32,
    pub ox: f32,
    pub oy: f32,
    pub flap_hex: u32,
    /// `None` means use the active surface's `canvas` background color.
    pub hide_hex: Option<u32>,
}

pub(super) fn curl_spec(kind: &str) -> Option<CurlSpec> {
    match kind {
        "markdown" => Some(CurlSpec {
            x: 39.0,
            y: 44.0,
            rot_deg: 0.0,
            ox: 24.0,
            oy: 24.0,
            flap_hex: 0xE7E1D4,
            hide_hex: None,
        }),
        "word" | "document" => Some(CurlSpec {
            x: 36.0,
            y: 44.0,
            rot_deg: 0.0,
            ox: 24.0,
            oy: 24.0,
            flap_hex: 0xE7E1D4,
            hide_hex: Some(0xF7F4EC),
        }),
        "pdf" => Some(CurlSpec {
            x: 37.0,
            y: 43.5,
            rot_deg: -3.0,
            ox: 24.0,
            oy: 24.0,
            flap_hex: 0xE7E1D4,
            hide_hex: Some(0xEEE9DE),
        }),
        "code" => Some(CurlSpec {
            x: 38.0,
            y: 43.5,
            rot_deg: 0.0,
            ox: 24.0,
            oy: 24.0,
            flap_hex: 0x4A4843,
            hide_hex: None,
        }),
        "whiteboard" => Some(CurlSpec {
            x: 32.0,
            y: 39.0,
            rot_deg: -6.0,
            ox: 19.0,
            oy: 26.0,
            flap_hex: 0xE3BC45,
            hide_hex: None,
        }),
        "text" | "excel" | "spreadsheet" | "html" | "json" | "context-map" | "workflow"
        | "binary" | "file" => Some(CurlSpec {
            x: 38.0,
            y: 43.5,
            rot_deg: 0.0,
            ox: 24.0,
            oy: 24.0,
            flap_hex: 0xE7E1D4,
            hide_hex: None,
        }),
        _ => None,
    }
}

/// Spin period in seconds for hover-spinning media kinds (`audio`: 1.6s,
/// `video`: 3.0s). All other kinds return `None`.
pub fn spin_period_secs(kind: &str) -> Option<f32> {
    match kind {
        "audio" => Some(1.6),
        "video" => Some(3.0),
        _ => None,
    }
}

/// Returns `true` when `kind` is one of the 24 valid visual tile kinds.
pub(super) fn is_valid_tile_kind(kind: &str) -> bool {
    kind == EMPTY_FOLDER_KIND || formats::SEMANTIC_KINDS.contains(&kind)
}

/// Returns the canonical visual asset kind for a classified semantic kind and
/// folder occupancy, falling back cleanly to `"file"` for unknown kinds.
pub(super) fn canonical_kind(kind: &str, folder_empty: bool) -> &'static str {
    if kind == "folder" && folder_empty {
        return EMPTY_FOLDER_KIND;
    }
    if kind == EMPTY_FOLDER_KIND {
        return EMPTY_FOLDER_KIND;
    }
    formats::SEMANTIC_KINDS
        .iter()
        .copied()
        .find(|&known| known == kind)
        .unwrap_or("file")
}

/// Builds the immutable GPUI `Resource::Embedded` key for a static composite
/// v1.2.3 tile icon.
pub(super) fn tile_asset_path(kind: &str, dark: bool, physical: u32) -> String {
    let kind = canonical_kind(kind, false);
    let mode = if dark { "dark" } else { "light" };
    format!("file-tiles/{kind}/{mode}/{physical}")
}

/// Builds the immutable GPUI `Resource::Embedded` key for the shadow-less,
/// moving-part-less body layer used by the layered animated painter.
pub(super) fn tile_body_asset_path(kind: &str, dark: bool, physical: u32) -> String {
    let kind = canonical_kind(kind, false);
    let body_kind = if kind == EMPTY_FOLDER_KIND {
        "folder"
    } else {
        kind
    };
    let mode = if dark { "dark" } else { "light" };
    format!("file-tiles-body/{body_kind}/{mode}/{physical}")
}

fn strip_shadow_ellipse(svg: &str) -> String {
    let Some(start) = svg.find(r#"<ellipse data-role="shadow""#) else {
        return svg.to_owned();
    };
    let Some(rel_end) = svg[start..].find("/>") else {
        return svg.to_owned();
    };
    let end = start + rel_end + 2;
    let mut out = String::with_capacity(svg.len() - (end - start));
    out.push_str(&svg[..start]);
    out.push_str(&svg[end..]);
    out
}

/// Resolves a `file-tiles/<kind>/<dark|light>/<physical>` or
/// `file-tiles-body/<kind>/<dark|light>/<physical>` asset request into HiDPI
/// SVG bytes ready for GPUI's `resvg` rasterizer.
pub fn file_tile_svg(path: &str) -> Option<Vec<u8>> {
    let (body_only, rest) = if let Some(rest) = path.strip_prefix("file-tiles/") {
        (false, rest)
    } else if let Some(rest) = path.strip_prefix("file-tiles-body/") {
        (true, rest)
    } else {
        return None;
    };
    let mut parts = rest.split('/');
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
    if !is_valid_tile_kind(kind) {
        return None;
    }

    let template_owned: String;
    let template = if body_only {
        match kind {
            "folder" | EMPTY_FOLDER_KIND => FOLDER_BODY_SVG,
            "archive" => ARCHIVE_BODY_SVG,
            "database" => DATABASE_BODY_SVG,
            "audio" => AUDIO_BODY_SVG,
            "video" => VIDEO_BODY_SVG,
            "app" => APP_BODY_SVG,
            _ => {
                let raw = assets::embedded(&format!("library/file-tiles/{kind}.svg"))?;
                let raw_str = std::str::from_utf8(raw).ok()?;
                template_owned = strip_shadow_ellipse(raw_str);
                &template_owned
            }
        }
    } else {
        let raw = assets::embedded(&format!("library/file-tiles/{kind}.svg"))?;
        std::str::from_utf8(raw).ok()?
    };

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
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn every_v1_2_3_tile_kind_has_valid_static_and_body_svg_assets() {
        assert_eq!(ALL_TILE_KINDS.len(), 24);
        for &kind in ALL_TILE_KINDS {
            let embedded_path = format!("library/file-tiles/{kind}.svg");
            let bytes = assets::embedded(&embedded_path)
                .unwrap_or_else(|| panic!("missing embedded v1.2.3 tile asset `{embedded_path}`"));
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
                    file_tile_svg(&key).unwrap_or_else(|| panic!("failed to resolve `{key}`")),
                )
                .unwrap();
                assert!(rendered.contains(&format!(r#"width="{size}" height="{size}""#)));
                if dark {
                    assert!(rendered.contains(DARK_SHADOW_ATTRS));
                    assert!(!rendered.contains(LIGHT_SHADOW_ATTRS));
                } else {
                    assert!(rendered.contains(LIGHT_SHADOW_ATTRS));
                }

                let body_key = tile_body_asset_path(kind, dark, size);
                let body = String::from_utf8(
                    file_tile_svg(&body_key)
                        .unwrap_or_else(|| panic!("failed to resolve `{body_key}`")),
                )
                .unwrap();
                assert!(body.contains(&format!(r#"width="{size}" height="{size}""#)));
                assert!(
                    !body.contains(r#"data-role="shadow""#),
                    "{body_key} must strip shadow ellipse for independent shadow animation"
                );
            }
        }
    }

    #[test]
    fn folder_full_and_empty_svgs_match_v1_2_3_paper_distinction() {
        let full =
            String::from_utf8(file_tile_svg("file-tiles/folder/light/96").unwrap()).unwrap();
        let empty =
            String::from_utf8(file_tile_svg("file-tiles/folder-empty/light/96").unwrap()).unwrap();
        assert!(
            full.contains(r##"fill="#FFFDF7""##),
            "populated folder must show peeking white paper strip"
        );
        assert!(
            !empty.contains(r##"fill="#FFFDF7""##),
            "empty folder must omit the peeking white paper strip"
        );
        assert!(full.contains("linearGradient"));
        assert!(empty.contains("linearGradient"));
    }

    #[test]
    fn code_and_video_svgs_preserve_dark_border_and_transparent_cutouts() {
        let code_light =
            String::from_utf8(file_tile_svg("file-tiles/code/light/96").unwrap()).unwrap();
        let code_dark =
            String::from_utf8(file_tile_svg("file-tiles/code/dark/96").unwrap()).unwrap();
        assert!(code_light.contains(r##"stroke="#2b2a27""##));
        assert!(code_dark.contains(r##"stroke="#4a4844""##));

        let code_body_dark =
            String::from_utf8(file_tile_svg("file-tiles-body/code/dark/96").unwrap()).unwrap();
        assert!(code_body_dark.contains(r##"stroke="#4a4844""##));

        let video = String::from_utf8(file_tile_svg("file-tiles/video/dark/96").unwrap()).unwrap();
        assert!(
            video.contains(r#"fill-rule="evenodd""#),
            "video reel must use evenodd cutouts so holes stay transparent on hover and every theme"
        );
    }

    #[test]
    fn fifteen_paper_kinds_share_curl_and_two_media_kinds_spin() {
        let paper_count = ALL_TILE_KINDS
            .iter()
            .filter(|&&k| curl_spec(k).is_some())
            .count();
        assert_eq!(paper_count, 15);
        assert_eq!(spin_period_secs("audio"), Some(1.6));
        assert_eq!(spin_period_secs("video"), Some(3.0));
        assert_eq!(spin_period_secs("markdown"), None);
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
            "file-tiles-body/unknown/dark/48",
            "other/folder/dark/48",
        ] {
            assert!(file_tile_svg(bad).is_none(), "expected rejection for `{bad}`");
        }
    }
}
