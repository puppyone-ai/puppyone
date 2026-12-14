use super::*;
use core::prelude::v1::test;

fn sample_png(w: u32, h: u32, r: u8, g: u8, b: u8) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([r, g, b, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[test]
fn crop_and_stitch_preserve_retina_scale() {
    let retina = sample_png(800, 600, 69, 153, 223);
    let cropped = crop_png_bytes(&retina, (50., 40., 120., 80.), (400., 300.)).unwrap();
    let decoded = image::load_from_memory(&cropped).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (240, 160));

    let top = sample_png(400, 300, 20, 30, 40);
    let bottom = sample_png(400, 300, 200, 100, 50);
    let stitched = stitch_png_slices(&[(0., top), (150., bottom)], 450., 300.).unwrap();
    let full = image::load_from_memory(&stitched).unwrap().to_rgba8();
    assert_eq!((full.width(), full.height()), (400, 450));
    assert_eq!(full.get_pixel(10, 10).0, [20, 30, 40, 255]);
    assert_eq!(full.get_pixel(10, 440).0, [200, 100, 50, 255]);
}

#[test]
fn webview2_and_wkwebview_origins_both_satisfy_protocol_and_ipc_checks() {
    use crate::platform::webview::{Ipc, is_entry_navigation_url, is_entry_url, is_protocol_url};
    assert!(is_entry_url("puppyone-preview://local/__entry__"));
    assert!(is_entry_url("http://puppyone-preview.local/__entry__"));
    assert!(!is_entry_url(
        "http://puppyone-preview.local.evil.com/__entry__"
    ));
    assert!(!is_entry_url("https://puppyone-preview.local/__entry__"));

    assert!(is_entry_navigation_url(
        "http://puppyone-preview.local/__entry__#section-1"
    ));
    assert!(is_protocol_url(
        "http://puppyone-preview.local/assets/app.js"
    ));
    assert!(!is_protocol_url("http://puppyone-preview.local.evil.com/x"));

    let (tx, rx) = async_channel::bounded(2);
    let ipc = Ipc(tx);
    assert!(ipc.accept("http://puppyone-preview.local/__entry__", "ok".into()));
    assert!(!ipc.accept("https://attacker.example/__entry__", "bad".into()));
    assert_eq!(rx.try_recv().ok().as_deref(), Some("ok"));
}
