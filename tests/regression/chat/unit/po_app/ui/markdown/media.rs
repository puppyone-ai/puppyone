use super::*;
use std::path::PathBuf;

pub(super) fn sample_png_bytes() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([0x24, 0x88, 0xEE, 0xFF]));
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .expect("encode png");
    out
}

fn sample_svg_bytes() -> Vec<u8> {
    br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="black"/></svg>"#
            .to_vec()
}

#[test]
fn normalize_workspace_media_path_handles_local_relative_cloud_and_rejects_unsafe() {
    let root = PathBuf::from("/Users/dev/project");

    assert_eq!(
        normalize_workspace_media_path("assets/chart.png", Some(&root)),
        Some("assets/chart.png".into())
    );
    assert_eq!(
        normalize_workspace_media_path("./assets/logo.svg", Some(&root)),
        Some("assets/logo.svg".into())
    );
    assert_eq!(
        normalize_workspace_media_path("/Users/dev/project/docs/arch.webp", Some(&root)),
        Some("docs/arch.webp".into())
    );
    assert_eq!(
        normalize_workspace_media_path("file:///Users/dev/project/shot.png", Some(&root)),
        Some("shot.png".into())
    );
    // Cloud sandbox mount paths normalize cleanly even without a local root.
    assert_eq!(
        normalize_workspace_media_path("/workspace/repo/out/preview.jpg", None),
        Some("out/preview.jpg".into())
    );
    assert_eq!(
        normalize_workspace_media_path("/workspace/screens/home.png", None),
        Some("screens/home.png".into())
    );

    // Unsafe / remote / traversal / non-image paths must be rejected.
    assert_eq!(
        normalize_workspace_media_path("https://example.com/pixel.png", Some(&root)),
        None
    );
    assert_eq!(
        normalize_workspace_media_path("http://localhost:3000/img.png", Some(&root)),
        None
    );
    assert_eq!(
        normalize_workspace_media_path("data:image/png;base64,AAAA", Some(&root)),
        None
    );
    assert_eq!(
        normalize_workspace_media_path("../secret.png", Some(&root)),
        None
    );
    assert_eq!(
        normalize_workspace_media_path("/etc/passwd.png", Some(&root)),
        None
    );
    assert_eq!(
        normalize_workspace_media_path("src/main.rs", Some(&root)),
        None
    );
}

#[test]
fn decode_picture_decodes_png_and_svg_and_rejects_unknown() {
    let png = sample_png_bytes();
    assert!(decode_picture("shot.png", &png).is_some());
    assert!(decode_picture("image/png", &png).is_some());

    let svg = sample_svg_bytes();
    assert!(decode_picture("diagram.svg", &svg).is_some());
    assert!(decode_picture("image/svg+xml", &svg).is_some());

    assert!(decode_picture("empty.png", &[]).is_none());
    assert!(decode_picture("unknown.bin", b"not an image").is_none());
}

#[test]
fn activity_media_decodes_base64_and_data_uri() {
    let decode_activity_media =
        |media: &ActivityMedia| decode_picture(&media.mime_type, &activity_media_bytes(media)?);
    let b64 = base64::engine::general_purpose::STANDARD.encode(sample_png_bytes());
    let plain = ActivityMedia {
        mime_type: "image/png".into(),
        data_base64: b64.clone(),
        alt: Some("Screen".into()),
    };
    assert!(decode_activity_media(&plain).is_some());

    let prefixed = ActivityMedia {
        mime_type: "image/png".into(),
        data_base64: format!("data:image/png;base64,{b64}"),
        alt: None,
    };
    assert!(decode_activity_media(&prefixed).is_some());

    let invalid = ActivityMedia {
        mime_type: "image/png".into(),
        data_base64: "!!!not-base64!!!".into(),
        alt: None,
    };
    assert!(decode_activity_media(&invalid).is_none());
}

#[test]
fn bounded_lru_evicts_oldest_entries_beyond_capacity() {
    let mut cache = ByteBudgetLru::new(3, 1024);
    cache.insert("a".to_owned(), 1, 10);
    cache.insert("b".to_owned(), 2, 10);
    cache.insert("c".to_owned(), 3, 10);
    // Touch `a` so `b` becomes least-recently-used.
    assert_eq!(cache.get(&"a".to_owned()), Some(&1));
    cache.insert("d".to_owned(), 4, 10);

    assert_eq!(cache.len(), 3);
    assert_eq!(cache.get(&"b".to_owned()), None);
    assert_eq!(cache.get(&"a".to_owned()), Some(&1));
    assert_eq!(cache.get(&"c".to_owned()), Some(&3));
    assert_eq!(cache.get(&"d".to_owned()), Some(&4));
}

#[test]
fn decode_picture_decodes_multiframe_gif_via_unified_pipeline() {
    let mut raw = Vec::new();
    {
        let mut enc = image::codecs::gif::GifEncoder::new(&mut raw);
        let f0 = image::Frame::from_parts(
            image::RgbaImage::from_pixel(4, 4, image::Rgba([220, 40, 20, 255])),
            0,
            0,
            image::Delay::from_numer_denom_ms(40, 1),
        );
        let f1 = image::Frame::from_parts(
            image::RgbaImage::from_pixel(4, 4, image::Rgba([20, 40, 220, 255])),
            0,
            0,
            image::Delay::from_numer_denom_ms(40, 1),
        );
        enc.encode_frames([f0, f1]).unwrap();
    }
    let decoded = decode_picture("anim.gif", &raw).expect("gif decodes");
    assert_eq!(decoded.frame_count(), 2);
    let bytes: usize = (0..2)
        .filter_map(|f| decoded.as_bytes(f))
        .map(<[u8]>::len)
        .sum();
    assert_eq!(bytes, 2 * 4 * 4 * 4);
}
