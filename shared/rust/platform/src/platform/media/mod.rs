//! Unified pure media decoding layer (`po-platform::media`):
//!
//! Single source of truth for format sniffing, Straight-BGRA static decoding
//! (`ImageIO` / `image` crate / `sips`), constant-memory animated streaming
//! (`GIF`, `Animated WebP`, `APNG`), restricted `resvg` SVG rasterization, and
//! timeout-bounded macOS Quick Look thumbnails.
//!
//! All decoded frames use **Straight-Alpha BGRA8888** pixel layout to match
//! GPUI's native sprite pipeline (`SourceAlpha` / `OneMinusSourceAlpha`) without
//! double-premultiplication fringes.
pub mod animated_stream;
#[cfg(target_os = "macos")]
pub(crate) mod imageio_mac;
#[cfg(target_os = "windows")]
pub(crate) mod wic_win;
pub mod quicklook;
pub mod sniff;
pub mod static_decode;
pub mod svg;

use std::{io::Read, path::Path, time::Duration};

/// Maximum resident BGRA byte budget for a decoded image (including animated frames).
pub const MAX_DECODE_BYTES: usize = 64 * 1024 * 1024;
/// Maximum number of frames decoded for bounded multi-frame snapshots (`VW-02`).
pub const MAX_ANIMATION_FRAMES: usize = 120;
/// Default display decode dimension when the viewport has not been measured yet.
pub const DEFAULT_DISPLAY_MAX_PX: u32 = 2048;
/// Strict upper bound on Quick Look / system thumbnail generation (`VW-30`).
pub const QUICK_LOOK_TIMEOUT: Duration = Duration::from_millis(350);
/// Minimum per-frame animation delay enforced to prevent 120fps strobing.
pub const MIN_FRAME_DELAY_MS: u32 = 20;
/// Browser-standard fallback delay when animated metadata specifies `<= 10ms`.
pub const DEFAULT_FRAME_DELAY_MS: u32 = 100;
/// Upper bound on a single frame's animation delay.
pub const MAX_FRAME_DELAY_MS: u32 = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// Input exceeds the viewer's `maxSourceBytes` admission budget (`VW-01`).
    BudgetExceeded { size: u64, limit: u64 },
    /// Input could not be read or decoded.
    Failed(String),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BudgetExceeded { size, limit } => {
                write!(f, "image size ({size} B) exceeds budget ({limit} B)")
            }
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ImageInput<'a> {
    File(&'a Path),
    Bytes {
        mime: Option<&'a str>,
        bytes: &'a [u8],
    },
}

/// One decoded frame in **straight-alpha BGRA8888** byte order (native GPUI pixel format).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub delay_ms: u32,
}

impl DecodedFrame {
    pub fn byte_len(&self) -> usize {
        self.bgra.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedImage {
    pub natural_width: u32,
    pub natural_height: u32,
    pub decoded_max_px: u32,
    pub frames: Vec<DecodedFrame>,
}

impl DecodedImage {
    pub fn total_bytes(&self) -> usize {
        self.frames.iter().map(DecodedFrame::byte_len).sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbnailKind {
    QuickLook,
    SystemIcon,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileThumbnail {
    pub frame: DecodedFrame,
    pub kind: ThumbnailKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePreviewInfo {
    pub byte_size: Option<u64>,
    pub thumbnail: Option<FileThumbnail>,
}

/// Normalizes an animated frame delay according to browser GIF/APNG/WebP rules:
/// delays `<= 10ms` (including `0ms`) normalize to `100ms`, and non-zero
/// values clamp to `[20ms, 10_000ms]` to prevent strobe flicker.
pub fn normalize_frame_delay_ms(raw_ms: u32) -> u32 {
    if raw_ms <= 10 {
        DEFAULT_FRAME_DELAY_MS
    } else {
        raw_ms.clamp(MIN_FRAME_DELAY_MS, MAX_FRAME_DELAY_MS)
    }
}

/// Converts straight-alpha RGBA8888 bytes in-place to straight-alpha BGRA8888.
pub fn rgba_to_straight_bgra(mut rgba: Vec<u8>) -> Vec<u8> {
    for px in rgba.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    rgba
}

/// Converts premultiplied BGRA8888 pixels (such as from CoreGraphics or
/// channel-swapped `tiny_skia::Pixmap`) in-place into straight-alpha BGRA8888.
pub fn unpremultiply_bgra(bgra: &mut [u8]) {
    for px in bgra.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            let au = a as u32;
            let half = au / 2;
            px[0] = (((px[0] as u32) * 255 + half) / au).min(255) as u8;
            px[1] = (((px[1] as u32) * 255 + half) / au).min(255) as u8;
            px[2] = (((px[2] as u32) * 255 + half) / au).min(255) as u8;
        }
    }
}

/// Pre-checks the byte size of `input` against `max_source_bytes` (`VW-01`).
pub fn precheck_size(input: ImageInput<'_>, max_source_bytes: u64) -> Result<u64, DecodeError> {
    let size = match input {
        ImageInput::File(path) => std::fs::metadata(path)
            .map_err(|e| DecodeError::Failed(e.to_string()))?
            .len(),
        ImageInput::Bytes { bytes, .. } => bytes.len() as u64,
    };
    if size > max_source_bytes {
        return Err(DecodeError::BudgetExceeded {
            size,
            limit: max_source_bytes,
        });
    }
    Ok(size)
}

/// Computes the safe max pixel dimension for a single frame given natural
/// dimensions so one BGRA frame never exceeds `MAX_DECODE_BYTES` (`64 MiB`).
pub fn clamp_decode_max_px(target_max_px: u32, natural_w: u32, natural_h: u32) -> u32 {
    let requested = target_max_px.clamp(64, 8192);
    let max_pixels = (MAX_DECODE_BYTES / 4) as f64;
    let (nw, nh) = (natural_w.max(1) as f64, natural_h.max(1) as f64);
    let (long, short) = if nw >= nh { (nw, nh) } else { (nh, nw) };
    let mem_cap = ((max_pixels * (long / short)).sqrt().floor() as u32).clamp(64, 8192);
    let mut out = requested.min(mem_cap);
    let natural_long = natural_w.max(natural_h);
    if natural_long > 0 {
        out = out.min(natural_long);
    }
    out.max(1)
}

pub(crate) fn read_regular(path: &Path, max_bytes: u64) -> Result<Vec<u8>, String> {
    let metadata = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > max_bytes {
        return Err("Image file is not regular or exceeds its budget".into());
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|e| e.to_string())?;
    let opened = file.metadata().map_err(|e| e.to_string())?;
    if !opened.is_file() || opened.len() > max_bytes {
        return Err("Image file changed or exceeds its budget".into());
    }
    let bytes = crate::platform::process::bounded_read(
        (&file).take(max_bytes.saturating_add(1)),
        usize::try_from(max_bytes).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let after = file.metadata().map_err(|e| e.to_string())?;
    if bytes.len() as u64 != opened.len()
        || opened.len() != after.len()
        || opened.modified().ok() != after.modified().ok()
    {
        return Err("Image file changed while reading".into());
    }
    Ok(bytes)
}

pub use animated_stream::{
    AnimatedKind, AnimatedStream, decode_animated_bounded, try_open_animated,
};
pub use quicklook::quick_look_preview;
pub use sniff::{SniffedMediaFormat, is_apng, looks_like_svg, sniff_format, sniff_format_with_hint};
pub use static_decode::{
    bytes_to_png, bytes_to_png_cancellable, decode, decode_for_preview, needs_transcode, to_png,
};
pub use svg::{MAX_SVG_RASTER_EDGE, RasterizedSvg, decode_svg_for_viewer, rasterize_svg};
