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
    process::Command,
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
    let mut child = Command::new("/usr/bin/sips")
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
#[path = "."]
mod integration_tests {
    #[path = "../image_fallback_tests.rs"]
    mod fallback_tests;
    use super::*;
    use crate::platform::media::{QUICK_LOOK_TIMEOUT, quick_look_preview};

    #[test]
    fn avif_is_transcoded_to_png_through_imageio() {
        assert!(needs_transcode("photo.AVIF"));
        assert!(!needs_transcode("photo.png"));
        let fixture = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("fixtures/media/red.avif");
        #[cfg(target_os = "macos")]
        {
            let png = to_png(&fixture, 1 << 20).unwrap();
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
        #[cfg(not(target_os = "macos"))]
        {
            assert!(to_png(&fixture, 1 << 20).is_err());
        }
        assert!(to_png(&fixture, 10).is_err());
    }

    #[test]
    fn display_size_decode_scales_down_and_preserves_straight_alpha_bgra() {
        let mut img = image::RgbaImage::new(1200, 800);
        for p in img.pixels_mut() {
            *p = image::Rgba([220, 40, 20, 128]);
        }
        let mut raw_png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut raw_png, image::ImageFormat::Png)
            .unwrap();
        let bytes = raw_png.into_inner();

        assert!(matches!(
            decode(
                ImageInput::Bytes {
                    mime: Some("image/png"),
                    bytes: &bytes
                },
                16,
                300,
            ),
            Err(DecodeError::BudgetExceeded { .. })
        ));

        let decoded = decode(
            ImageInput::Bytes {
                mime: Some("image/png"),
                bytes: &bytes,
            },
            128 * 1024 * 1024,
            300,
        )
        .unwrap();
        assert_eq!((decoded.natural_width, decoded.natural_height), (1200, 800));
        assert!(decoded.decoded_max_px <= 300, "{}", decoded.decoded_max_px);
        assert_eq!(decoded.frames.len(), 1);
        let frame = &decoded.frames[0];
        assert!(frame.width <= 300 && frame.height <= 200);
        // Straight-alpha BGRA: red ~220 (NOT premultiplied ~110), green ~40, blue ~20, alpha ~128.
        let px = &frame.bgra[..4];
        assert!(px[2] >= 210 && px[2] <= 230, "expected straight R~220, got {px:?}");
        assert!(px[1] >= 32 && px[1] <= 48, "expected straight G~40, got {px:?}");
        assert!(px[0] >= 12 && px[0] <= 28, "expected straight B~20, got {px:?}");
        assert!(px[3] >= 124 && px[3] <= 132, "expected A~128, got {px:?}");
        assert!(decoded.total_bytes() <= MAX_DECODE_BYTES);

        let clamped = clamp_decode_max_px(8192, 10_000, 10_000);
        assert!(
            (clamped as usize) * (clamped as usize) * 4 <= MAX_DECODE_BYTES,
            "clamped={clamped}"
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn avif_decodes_in_process_to_bgra_frames() {
        let fixture = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .join("fixtures/media/red.avif");
        let decoded = decode(ImageInput::File(&fixture), 1 << 20, 512).unwrap();
        assert!(!decoded.frames.is_empty());
        let f = &decoded.frames[0];
        assert_eq!((f.width, f.height), (4, 3));
        assert_eq!(f.bgra.len(), 4 * 3 * 4);
        if let Some(opaque) = f.bgra.chunks_exact(4).find(|px| px[3] > 0) {
            assert!(
                opaque[2] > opaque[0],
                "expected red in BGRA, got {opaque:?}"
            );
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn exif_orientation_rotates_thumbnail_dimensions_in_imageio() {
        let (w, h): (u32, u32) = (40, 20);
        let pixel_bytes = (w * h * 3) as usize;
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes());
        let entries: u16 = 9;
        tiff.extend_from_slice(&entries.to_le_bytes());
        let strip_offset = 8 + 2 + (entries as u32) * 12 + 4 + 6;
        let bps_offset = strip_offset - 6;
        let mut entry = |tag: u16, ty: u16, count: u32, val: u32| {
            tiff.extend_from_slice(&tag.to_le_bytes());
            tiff.extend_from_slice(&ty.to_le_bytes());
            tiff.extend_from_slice(&count.to_le_bytes());
            tiff.extend_from_slice(&val.to_le_bytes());
        };
        entry(256, 4, 1, w);
        entry(257, 4, 1, h);
        entry(258, 3, 3, bps_offset);
        entry(259, 3, 1, 1);
        entry(262, 3, 1, 2);
        entry(273, 4, 1, strip_offset);
        entry(274, 3, 1, 6);
        entry(277, 3, 1, 3);
        entry(279, 4, 1, pixel_bytes as u32);
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(&8u16.to_le_bytes());
        tiff.extend_from_slice(&8u16.to_le_bytes());
        tiff.extend_from_slice(&8u16.to_le_bytes());
        tiff.extend(std::iter::repeat_n(200u8, pixel_bytes));

        let decoded = decode(
            ImageInput::Bytes {
                mime: Some("image/tiff"),
                bytes: &tiff,
            },
            1 << 20,
            512,
        )
        .unwrap();
        assert_eq!((decoded.natural_width, decoded.natural_height), (20, 40));
        assert_eq!(
            (decoded.frames[0].width, decoded.frames[0].height),
            (20, 40)
        );
    }

    #[test]
    fn quick_look_preview_respects_timeout_and_returns_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("sample.glb");
        std::fs::write(&bin, b"glTF\x02\x00\x00\x00\x0c\x00\x00\x00").unwrap();
        let start = Instant::now();
        let info = quick_look_preview(&bin, 256, QUICK_LOOK_TIMEOUT);
        assert!(start.elapsed() < Duration::from_secs(1));
        assert_eq!(info.byte_size, Some(12));
    }

    #[cfg(unix)]
    fn converter(root: &Path, script: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = root.join("codec");
        std::fs::write(&path, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn conversion_admits_before_spawning_and_bounds_its_private_output() {
        let dir = tempfile::tempdir().unwrap();
        let codec = converter(
            dir.path(),
            "printf '\\211PNG\\r\\n\\032\\n' > preview.png\nprintf '0123456789' >> preview.png",
        );
        let cancel = AtomicBool::new(false);
        let convert = |input: &[u8], max, cap| {
            transcode_with(input, max, &cancel, &codec, TIMEOUT, cap)
        };
        assert_eq!(
            convert(b"input", 4, 18).unwrap_err(),
            "image exceeds its preview budget"
        );
        assert_eq!(convert(b"input", 5, 18).unwrap().len(), 18);
        assert_eq!(
            convert(b"input", 5, 17).unwrap_err(),
            "Image file is not regular or exceeds its budget"
        );
        cancel.store(true, Ordering::Release);
        let absent = dir.path().join("must-not-execute");
        assert_eq!(
            transcode_with(b"input", 5, &cancel, &absent, Duration::from_secs(2), 18).unwrap_err(),
            CANCELLED
        );
    }

    #[cfg(unix)]
    #[test]
    fn codec_output_rejects_links_missing_files_and_invalid_pngs() {
        let dir = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        for (script, expected) in [
            ("exit 0", "No such file or directory"),
            (
                "printf invalid > preview.png",
                "Image codec returned no PNG",
            ),
            (
                "ln -s source.avif preview.png",
                "Image file is not regular or exceeds its budget",
            ),
            (
                "mkdir preview.png",
                "Image file is not regular or exceeds its budget",
            ),
            ("exit 7", ""),
        ] {
            let codec = converter(dir.path(), script);
            let error =
                transcode_with(b"\x89PNG\r\n\x1a\n", 8, &cancel, &codec, TIMEOUT, 128).unwrap_err();
            if expected.is_empty() {
                assert_eq!(error, expected, "{script}");
            } else {
                assert!(error.contains(expected), "{script}: {error}");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_or_timing_out_image_conversion_reaps_the_codec_and_removes_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("started");
        let codec = converter(
            dir.path(),
            &format!(
                "printf '%s\\n%s\\n' \"$$\" \"$PWD\" > '{}'\nexec /bin/sleep 30",
                marker.display()
            ),
        );
        for timeout in [false, true] {
            let cancel = AtomicBool::new(false);
            let started = Instant::now();
            std::thread::scope(|scope| {
                let job = scope.spawn(|| {
                    transcode_with(
                        b"input",
                        5,
                        &cancel,
                        &codec,
                        if timeout {
                            Duration::from_millis(250)
                        } else {
                            Duration::from_secs(5)
                        },
                        128,
                    )
                });
                while !marker.exists()
                    || std::fs::read_to_string(&marker).unwrap().lines().count() < 2
                {
                    assert!(started.elapsed() < Duration::from_secs(3));
                    std::thread::sleep(Duration::from_millis(1));
                }
                let info = std::fs::read_to_string(&marker).unwrap();
                let mut lines = info.lines();
                let pid: i32 = lines.next().unwrap().parse().unwrap();
                let temporary = Path::new(lines.next().unwrap());
                assert!(temporary.join("source.avif").is_file());
                if !timeout {
                    cancel.store(true, Ordering::Release);
                }
                assert!(job.join().unwrap().is_err());
                assert!(!temporary.exists());
                assert_eq!(
                    unsafe { libc::kill(pid, 0) },
                    -1,
                    "codec survived its owner"
                );
            });
            assert!(started.elapsed() < Duration::from_secs(3));
            std::fs::remove_file(&marker).unwrap();
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn hosted_avif_uses_the_same_codec_and_rejects_oversized_or_invalid_bytes() {
        let avif = include_bytes!("../../../../../fixtures/media/red.avif");
        let png = bytes_to_png(avif, avif.len() as u64).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(bytes_to_png(avif, avif.len() as u64 - 1).is_err());
        assert!(bytes_to_png(b"not an image", 1024).is_err());
    }
}
