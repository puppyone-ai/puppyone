//! Magic-byte and hint-based media format sniffing shared by the Image Viewer,
//! Markdown Asset Broker, and Agent Chat inline media loader.

/// Canonical image / vector formats recognized by `po-platform::media`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SniffedMediaFormat {
    Png,
    Apng,
    Jpeg,
    Gif,
    WebP,
    Avif,
    Heic,
    Bmp,
    Ico,
    Tiff,
    Svg,
}

impl SniffedMediaFormat {
    pub fn canonical_extension(self) -> &'static str {
        match self {
            Self::Png | Self::Apng => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::WebP => "webp",
            Self::Avif => "avif",
            Self::Heic => "heic",
            Self::Bmp => "bmp",
            Self::Ico => "ico",
            Self::Tiff => "tiff",
            Self::Svg => "svg",
        }
    }

    pub fn is_potentially_animated(self) -> bool {
        matches!(self, Self::Gif | Self::WebP | Self::Apng)
    }
}

/// Fast O(1) PNG chunk scanner that returns `true` when an `acTL` animation
/// control chunk appears before the first `IDAT` chunk.
pub fn is_apng(bytes: &[u8]) -> bool {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if !bytes.starts_with(PNG_SIG) {
        return false;
    }
    let mut pos = 8usize;
    let mut chunks_seen = 0usize;
    while pos + 12 <= bytes.len() && chunks_seen < 64 {
        let len = u32::from_be_bytes([
            bytes[pos],
            bytes[pos + 1],
            bytes[pos + 2],
            bytes[pos + 3],
        ]) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        if kind == b"acTL" {
            return true;
        }
        if kind == b"IDAT" || kind == b"IEND" {
            return false;
        }
        // 4-byte length + 4-byte type + payload + 4-byte CRC.
        let Some(next) = pos.checked_add(12).and_then(|n| n.checked_add(len)) else {
            return false;
        };
        pos = next;
        chunks_seen += 1;
    }
    false
}

/// Returns `true` when the leading bytes look like an SVG XML document.
pub fn looks_like_svg(bytes: &[u8]) -> bool {
    let prefix = std::str::from_utf8(&bytes[..bytes.len().min(512)]).unwrap_or("");
    let trimmed = prefix.trim_start_matches('\u{feff}').trim_start();
    trimmed.starts_with("<svg")
        || (trimmed.starts_with("<?xml") && trimmed.contains("<svg"))
        || trimmed.contains("<svg")
}

/// Sniffs format strictly from magic bytes (no filename/MIME trust).
pub fn sniff_format(bytes: &[u8]) -> Option<SniffedMediaFormat> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(if is_apng(bytes) {
            SniffedMediaFormat::Apng
        } else {
            SniffedMediaFormat::Png
        });
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(SniffedMediaFormat::Jpeg);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(SniffedMediaFormat::Gif);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(SniffedMediaFormat::WebP);
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if matches!(brand, b"avif" | b"avis") {
            return Some(SniffedMediaFormat::Avif);
        }
        if matches!(brand, b"heic" | b"heix" | b"hevc" | b"hevx" | b"mif1" | b"msf1") {
            return Some(SniffedMediaFormat::Heic);
        }
    }
    if bytes.starts_with(b"BM") {
        return Some(SniffedMediaFormat::Bmp);
    }
    if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return Some(SniffedMediaFormat::Ico);
    }
    if bytes.starts_with(b"II\x2a\x00") || bytes.starts_with(b"MM\x00\x2a") {
        return Some(SniffedMediaFormat::Tiff);
    }
    if looks_like_svg(bytes) {
        return Some(SniffedMediaFormat::Svg);
    }
    None
}

/// Sniffs from magic bytes first, falling back to a MIME type or filename hint.
pub fn sniff_format_with_hint(hint: &str, bytes: &[u8]) -> Option<SniffedMediaFormat> {
    if let Some(found) = sniff_format(bytes) {
        return Some(found);
    }
    let lower = hint.trim().to_ascii_lowercase();
    if lower == "image/svg+xml" || lower.ends_with(".svg") {
        return Some(SniffedMediaFormat::Svg);
    }
    match lower.as_str() {
        "image/png" => Some(SniffedMediaFormat::Png),
        "image/apng" => Some(SniffedMediaFormat::Apng),
        "image/jpeg" | "image/jpg" => Some(SniffedMediaFormat::Jpeg),
        "image/gif" => Some(SniffedMediaFormat::Gif),
        "image/webp" => Some(SniffedMediaFormat::WebP),
        "image/avif" => Some(SniffedMediaFormat::Avif),
        "image/heic" | "image/heif" => Some(SniffedMediaFormat::Heic),
        "image/bmp" => Some(SniffedMediaFormat::Bmp),
        "image/x-icon" | "image/vnd.microsoft.icon" => Some(SniffedMediaFormat::Ico),
        "image/tiff" => Some(SniffedMediaFormat::Tiff),
        _ => match lower.rsplit('.').next() {
            Some("png") => Some(SniffedMediaFormat::Png),
            Some("apng") => Some(SniffedMediaFormat::Apng),
            Some("jpg" | "jpeg") => Some(SniffedMediaFormat::Jpeg),
            Some("gif") => Some(SniffedMediaFormat::Gif),
            Some("webp") => Some(SniffedMediaFormat::WebP),
            Some("avif") => Some(SniffedMediaFormat::Avif),
            Some("heic" | "heif") => Some(SniffedMediaFormat::Heic),
            Some("bmp") => Some(SniffedMediaFormat::Bmp),
            Some("ico") => Some(SniffedMediaFormat::Ico),
            Some("tif" | "tiff") => Some(SniffedMediaFormat::Tiff),
            _ => None,
        },
    }
}

#[cfg(test)]
mod unit_tests {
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

        assert_eq!(sniff_format(b"\xff\xd8\xff\xe0"), Some(SniffedMediaFormat::Jpeg));
        assert_eq!(sniff_format(b"GIF89a\x01\x00"), Some(SniffedMediaFormat::Gif));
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
        assert_eq!(sniff_format(b"<svg width=\"4\"/>"), Some(SniffedMediaFormat::Svg));
        assert_eq!(sniff_format(b"not an image"), None);
    }
}
