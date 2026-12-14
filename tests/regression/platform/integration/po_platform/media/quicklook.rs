use super::*;

#[test]
fn windows_quick_look_preview_returns_thumbnail_for_image_and_icon_for_text() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Image file -> QuickLook thumbnail via WIC fast path.
    let img_path = dir.path().join("sample.png");
    let mut img = image::RgbaImage::new(64, 32);
    for p in img.pixels_mut() {
        *p = image::Rgba([20, 120, 220, 255]);
    }
    img.save(&img_path).unwrap();
    let img_info = quick_look_preview(&img_path, 128, Duration::from_millis(400));
    assert!(img_info.byte_size.unwrap_or(0) > 0);
    let img_thumb = img_info.thumbnail.expect("image thumbnail");
    assert_eq!(img_thumb.kind, ThumbnailKind::QuickLook);
    assert_eq!((img_thumb.frame.width, img_thumb.frame.height), (64, 32));
    assert_eq!(img_thumb.frame.bgra.len(), 64 * 32 * 4);

    // 2. Plain text file -> Shell thumbnail or system icon via IShellItemImageFactory.
    let txt_path = dir.path().join("notes.txt");
    std::fs::write(&txt_path, "hello windows shell preview").unwrap();
    let txt_info = quick_look_preview(&txt_path, 128, Duration::from_millis(400));
    assert_eq!(txt_info.byte_size, Some(27));
    let txt_thumb = txt_info.thumbnail.expect("shell preview for .txt");
    assert!(txt_thumb.frame.width > 0 && txt_thumb.frame.height > 0);
    assert_eq!(
        txt_thumb.frame.bgra.len(),
        (txt_thumb.frame.width * txt_thumb.frame.height * 4) as usize
    );
    assert!(
        txt_thumb.frame.bgra.chunks_exact(4).any(|px| px[3] > 0),
        "shell thumbnail/icon must have visible non-transparent pixels"
    );
}
