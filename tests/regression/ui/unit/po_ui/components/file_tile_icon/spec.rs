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
    let full = String::from_utf8(file_tile_svg("file-tiles/folder/light/96").unwrap()).unwrap();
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
    let code_light = String::from_utf8(file_tile_svg("file-tiles/code/light/96").unwrap()).unwrap();
    let code_dark = String::from_utf8(file_tile_svg("file-tiles/code/dark/96").unwrap()).unwrap();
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
        assert!(
            file_tile_svg(bad).is_none(),
            "expected rejection for `{bad}`"
        );
    }
}
