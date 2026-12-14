use super::*;

#[test]
fn sniffs_raster_animated_isobmff_and_svg_magic_bytes() {
    assert_eq!(
        sniff_format(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR"),
        Some(SniffedMediaFormat::Png)
    );
    // Synthetic PNG header with acTL chunk before IDAT -> Apng.
    let mut apng = b"\x89PNG\r\n\x1a\n".to_vec();
    apng.extend_from_slice(&13u32.to_be_bytes());
    apng.extend_from_slice(b"IHDR");
    apng.extend_from_slice(&[0u8; 13 + 4]);
    apng.extend_from_slice(&8u32.to_be_bytes());
    apng.extend_from_slice(b"acTL");
    apng.extend_from_slice(&[0u8; 8 + 4]);
    assert_eq!(sniff_format(&apng), Some(SniffedMediaFormat::Apng));

    assert_eq!(
        sniff_format(b"\xff\xd8\xff\xe0"),
        Some(SniffedMediaFormat::Jpeg)
    );
    assert_eq!(
        sniff_format(b"GIF89a\x01\x00"),
        Some(SniffedMediaFormat::Gif)
    );
    assert_eq!(
        sniff_format(b"RIFF\x24\x00\x00\x00WEBP"),
        Some(SniffedMediaFormat::WebP)
    );
    assert_eq!(
        sniff_format(b"\x00\x00\x00\x1cftypavif"),
        Some(SniffedMediaFormat::Avif)
    );
    assert_eq!(
        sniff_format(b"\x00\x00\x00\x1cftypheic"),
        Some(SniffedMediaFormat::Heic)
    );
    assert_eq!(
        sniff_format(b"<svg width=\"4\"/>"),
        Some(SniffedMediaFormat::Svg)
    );
    assert_eq!(sniff_format(b"not an image"), None);
}
