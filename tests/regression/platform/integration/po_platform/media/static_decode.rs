#[path = "../image_fallback_tests.rs"]
mod fallback_tests;
use super::*;
use crate::platform::media::{QUICK_LOOK_TIMEOUT, quick_look_preview};

#[test]
fn avif_is_transcoded_to_png_through_imageio() {
    assert!(needs_transcode("photo.AVIF"));
    assert!(!needs_transcode("photo.png"));
    let fixture =
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../..")).join("fixtures/media/red.avif");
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
    assert!(
        px[2] >= 210 && px[2] <= 230,
        "expected straight R~220, got {px:?}"
    );
    assert!(
        px[1] >= 32 && px[1] <= 48,
        "expected straight G~40, got {px:?}"
    );
    assert!(
        px[0] >= 12 && px[0] <= 28,
        "expected straight B~20, got {px:?}"
    );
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
    let fixture =
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../..")).join("fixtures/media/red.avif");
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
    let convert =
        |input: &[u8], max, cap| transcode_with(input, max, &cancel, &codec, TIMEOUT, cap);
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
            while !marker.exists() || std::fs::read_to_string(&marker).unwrap().lines().count() < 2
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
    let avif = include_bytes!("../../../../../../fixtures/media/red.avif");
    let png = bytes_to_png(avif, avif.len() as u64).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(bytes_to_png(avif, avif.len() as u64 - 1).is_err());
    assert!(bytes_to_png(b"not an image", 1024).is_err());
}
