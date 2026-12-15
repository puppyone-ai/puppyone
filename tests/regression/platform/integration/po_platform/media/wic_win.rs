use super::*;

fn sample_png_bytes(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut img = image::RgbaImage::new(width, height);
    for p in img.pixels_mut() {
        *p = image::Rgba(rgba);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[test]
fn wic_decodes_straight_bgra_from_bytes_and_scales_file_down() {
    // Straight-alpha pixel: R=200, G=100, B=50, A=128 -> BGRA = [50, 100, 200, 128]
    let png = sample_png_bytes(16, 8, [200, 100, 50, 128]);
    let decoded = decode_wic(
        ImageInput::Bytes {
            mime: Some("image/png"),
            bytes: &png,
        },
        128,
    )
    .expect("WIC byte decode");
    assert_eq!((decoded.natural_width, decoded.natural_height), (16, 8));
    assert_eq!(decoded.frames.len(), 1);
    let frame = &decoded.frames[0];
    assert_eq!((frame.width, frame.height), (16, 8));
    assert_eq!(&frame.bgra[..4], &[50, 100, 200, 128]);

    // Downscaling a larger file preserves aspect ratio and transcodes to PNG.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("wide.png");
    std::fs::write(&file, sample_png_bytes(400, 200, [10, 20, 30, 255])).unwrap();
    let scaled = decode_wic(ImageInput::File(&file), 100).expect("WIC scaled decode");
    assert_eq!((scaled.natural_width, scaled.natural_height), (400, 200));
    assert_eq!((scaled.frames[0].width, scaled.frames[0].height), (100, 50));

    let transcoded = transcode_to_png_in_process(&file, 100).expect("WIC to_png");
    assert!(transcoded.starts_with(b"\x89PNG\r\n\x1a\n"));

    // Corrupt bytes fail cleanly.
    assert!(
        decode_wic(
            ImageInput::Bytes {
                mime: None,
                bytes: b"not an image",
            },
            64
        )
        .is_err()
    );
}
