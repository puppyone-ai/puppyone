//! Static raster decoding (`ImageIO` in-process first, `image` crate fallback,
//! `/usr/bin/sips` last-resort fallback), PNG transcoding, and unified preview
//! decoding (`decode_for_preview`).
use super::{
    DecodeError, DecodedFrame, DecodedImage, ImageInput, MAX_DECODE_BYTES,
    animated_stream::decode_animated_bounded, clamp_decode_max_px, precheck_size, read_regular,
    rgba_to_straight_bgra,
    sniff::{SniffedMediaFormat, sniff_format},
    svg::decode_svg_for_viewer,
};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_OUTPUT_BYTES: usize = 128 * 1024 * 1024;
const CANCELLED: &str = "Image decoding was cancelled";

/// Whether GPUI's built-in byte decoder lacks support for `name` (e.g. AVIF).
pub fn needs_transcode(name: &str) -> bool {
    name.rsplit('.')
        .next()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("avif"))
}

/// Decodes `input` at display resolution (`target_max_px`) after checking
/// `max_source_bytes`. Uses macOS `ImageIO` in-process first (`VW-01`, `VW-03`),
/// then falls back to `image` crate or `/usr/bin/sips`.
pub fn decode(
    input: ImageInput<'_>,
    max_source_bytes: u64,
    target_max_px: u32,
) -> Result<DecodedImage, DecodeError> {
    precheck_size(input, max_source_bytes)?;

    #[cfg(target_os = "macos")]
    if let Ok(decoded) = super::imageio_mac::decode_imageio(input, target_max_px) {
        return Ok(decoded);
    }

    #[cfg(target_os = "windows")]
    if let Ok(decoded) = super::wic_win::decode_wic(input, target_max_px) {
        return Ok(decoded);
    }

    if let Ok(decoded) = decode_with_image_crate(input, max_source_bytes, target_max_px) {
        return Ok(decoded);
    }

    if let ImageInput::File(path) = input
        && let Ok(png) = sips_to_png(path)
        && let Ok(decoded) = decode_with_image_crate(
            ImageInput::Bytes {
                mime: Some("image/png"),
                bytes: &png,
            },
            u64::MAX,
            target_max_px,
        )
    {
        return Ok(decoded);
    }

    Err(DecodeError::Failed("unsupported or corrupt image".into()))
}

/// Unified bounded preview decoder for Markdown `AssetBroker` and Agent Chat
/// inline media: handles restricted SVG, composited multi-frame animations
/// (GIF / Animated WebP / APNG) within `(max_frames, max_bytes)`, and static
/// rasters (PNG / JPEG / WebP / AVIF / HEIC / BMP / ICO / TIFF) in Straight BGRA.
pub fn decode_for_preview(
    bytes: Arc<[u8]>,
    hint: Option<&str>,
    max_source_bytes: u64,
    target_max_px: u32,
    max_frames: usize,
    max_bytes: usize,
) -> Result<DecodedImage, DecodeError> {
    if bytes.is_empty() {
        return Err(DecodeError::Failed("empty media payload".into()));
    }
    if bytes.len() as u64 > max_source_bytes {
        return Err(DecodeError::BudgetExceeded {
            size: bytes.len() as u64,
            limit: max_source_bytes,
        });
    }
    let format = sniff_format(&bytes);
    if format == Some(SniffedMediaFormat::Svg)
        || (format.is_none()
            && hint.is_some_and(|h| {
                let l = h.trim().to_ascii_lowercase();
                l == "image/svg+xml" || l.ends_with(".svg")
            }))
    {
        return decode_svg_for_viewer(&bytes, target_max_px);
    }

    if format.is_some_and(SniffedMediaFormat::is_potentially_animated)
        && let Some(animated) =
            decode_animated_bounded(Arc::clone(&bytes), target_max_px, max_frames, max_bytes)?
    {
        return Ok(animated);
    }

    decode(
        ImageInput::Bytes {
            mime: hint,
            bytes: &bytes,
        },
        max_source_bytes,
        target_max_px,
    )
}

/// PNG bytes of `path` (such as AVIF), decoded & encoded in-process via macOS
/// `ImageIO`, falling back to `image` crate or `/usr/bin/sips` only if needed.
pub fn to_png(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    precheck_size(ImageInput::File(path), max_bytes).map_err(|e| e.to_string())?;

    #[cfg(target_os = "macos")]
    if let Ok(png) = super::imageio_mac::transcode_to_png_in_process(path, 4096) {
        return Ok(png);
    }

    #[cfg(target_os = "windows")]
    if let Ok(png) = super::wic_win::transcode_to_png_in_process(path, 4096) {
        return Ok(png);
    }

    if let Ok(bytes) = read_regular(path, max_bytes)
        && let Ok(img) = decode_fallback_pixels(&bytes, MAX_DECODE_BYTES as u64)
    {
        let mut cursor = std::io::Cursor::new(Vec::new());
        if img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
            return Ok(cursor.into_inner());
        }
    }

    if !cfg!(target_os = "macos") {
        return Err("AVIF decoding needs the platform image codec".into());
    }
    sips_to_png(path)
}

fn decode_with_image_crate(
    input: ImageInput<'_>,
    max_source_bytes: u64,
    target_max_px: u32,
) -> Result<DecodedImage, DecodeError> {
    precheck_size(input, max_source_bytes)?;
    let owned;
    let bytes: &[u8] = match input {
        ImageInput::Bytes { bytes, .. } => bytes,
        ImageInput::File(path) => {
            owned = read_regular(path, max_source_bytes).map_err(DecodeError::Failed)?;
            &owned
        }
    };
    let dynamic = decode_fallback_pixels(bytes, MAX_DECODE_BYTES as u64)
        .map_err(|e| DecodeError::Failed(e.to_string()))?;
    let (nw, nh) = (dynamic.width().max(1), dynamic.height().max(1));
    let cap = clamp_decode_max_px(target_max_px, nw, nh);
    let resized = if nw.max(nh) > cap {
        dynamic.thumbnail(cap, cap)
    } else {
        dynamic
    };
    let rgba = resized.into_rgba8();
    let (w, h) = (rgba.width(), rgba.height());
    let bgra = rgba_to_straight_bgra(rgba.into_raw());
    Ok(DecodedImage {
        natural_width: nw,
        natural_height: nh,
        decoded_max_px: w.max(h),
        frames: vec![DecodedFrame {
            width: w,
            height: h,
            bgra,
            delay_ms: 100,
        }],
    })
}

/// Unlike ImageIO thumbnails, these codecs expand the original raster first.
/// Admit that raster before allocating it, including later RGBA expansion of
/// grayscale/RGB inputs and the original depth of 16-bit inputs. The codec's
/// allocation limit is best-effort: this is not a process RSS ceiling.
fn decode_fallback_pixels(
    bytes: &[u8],
    pixel_budget: u64,
) -> image::ImageResult<image::DynamicImage> {
    use image::ImageDecoder;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODE_BYTES as u64);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    let native_bytes = decoder.total_bytes();
    let rgba_bytes = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(4);
    if native_bytes.max(rgba_bytes) > pixel_budget {
        return Err(image::ImageError::Limits(
            image::error::LimitError::from_kind(image::error::LimitErrorKind::InsufficientMemory),
        ));
    }
    // Include the destination raster in the codec's own allocation accounting.
    limits.reserve(native_bytes)?;
    decoder.set_limits(limits)?;
    image::DynamicImage::from_decoder(decoder)
}

fn sips_to_png(path: &Path) -> Result<Vec<u8>, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let out = dir.path().join("preview.png");
    let mut child = crate::platform::process::command("/usr/bin/sips")
        .arg("-s")
        .arg("format")
        .arg("png")
        .arg("--resampleHeightWidthMax")
        .arg("4096")
        .arg(path)
        .arg("--out")
        .arg(&out)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if !status.success() {
                return Err(format!("image decoder exited with {status}"));
            }
            break;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("image decoding timed out".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    read_regular(&out, MAX_OUTPUT_BYTES as u64)
}

pub fn bytes_to_png(bytes: &[u8], max_bytes: u64) -> Result<Vec<u8>, String> {
    bytes_to_png_cancellable(bytes, max_bytes, &AtomicBool::new(false))
}

pub fn bytes_to_png_cancellable(
    bytes: &[u8],
    max_bytes: u64,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    if !cfg!(target_os = "macos") {
        return Err("AVIF decoding needs the platform image codec".into());
    }
    transcode_with(
        bytes,
        max_bytes,
        cancel,
        Path::new("/usr/bin/sips"),
        TIMEOUT,
        MAX_OUTPUT_BYTES,
    )
}

fn transcode_with(
    bytes: &[u8],
    max_bytes: u64,
    cancel: &AtomicBool,
    converter: &Path,
    timeout: Duration,
    max_output: usize,
) -> Result<Vec<u8>, String> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    if bytes.len() as u64 > max_bytes {
        return Err("image exceeds its preview budget".into());
    }
    let dir = tempfile::Builder::new()
        .prefix("puppyone-image-")
        .tempdir()
        .map_err(|e| e.to_string())?;
    let input = dir.path().join("source.avif");
    crate::platform::webview::write_private(&input, bytes).map_err(|e| e.to_string())?;
    // Relative, fixed names make the child independent of the provider's path.
    crate::platform::process::run_output(
        converter,
        &["-s", "format", "png", "source.avif", "--out", "preview.png"],
        dir.path(),
        None,
        timeout,
        cancel,
        crate::platform::process::OutputLimits {
            stdout: 64 * 1024,
            stderr: 64 * 1024,
        },
    )?;
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    let bytes = read_regular(&dir.path().join("preview.png"), max_output as u64)?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("Image codec returned no PNG".into());
    }
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    Ok(bytes)
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/integration/po_platform/media/static_decode.rs"]
mod integration_tests;
