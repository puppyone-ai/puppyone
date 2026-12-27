//! Constant-memory streaming animation decoder for **GIF**, **Animated WebP**,
//! and **APNG**.
//!
//! Instead of pre-decoding all frames into RAM (which explodes memory on long
//! screen-recording GIFs/APNGs or triggers macOS `ImageIO` frame-disposal bugs),
//! [`AnimatedStream`] keeps only the compressed source bytes plus one live
//! compositing decoder, producing one Straight-BGRA [`DecodedFrame`] at a time
//! and looping seamlessly.
use super::{
    DecodeError, DecodedFrame, DecodedImage, MAX_DECODE_BYTES, clamp_decode_max_px,
    normalize_frame_delay_ms, rgba_to_straight_bgra,
    sniff::{SniffedMediaFormat, sniff_format},
};
use image::{AnimationDecoder, ImageDecoder};
use std::{io::Cursor, sync::Arc};

/// Animated container format handled by [`AnimatedStream`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimatedKind {
    Gif,
    WebP,
    Apng,
}

/// Wrapper marking concrete `image::Frames<'static>` iterators created from
/// `GifDecoder`, `WebPDecoder`, and `ApngDecoder` over `Cursor<Arc<[u8]>>` as
/// `Send`. Compile-time assertions in [`open_frames`] verify each concrete
/// decoder is strictly `Send` (pinned `image = "=0.25.10"`).
struct SendFrames(image::Frames<'static>);

// SAFETY: Every `image::Frames<'static>` constructed in this module wraps a
// concrete `Send` decoder (`GifDecoder`, `WebPDecoder`, or `ApngDecoder`) over
// `Cursor<Arc<[u8]>>`, guarded by `assert_send::<D>()` at construction time.
unsafe impl Send for SendFrames {}

fn assert_send<T: Send>() {}

fn check_canvas_budget(w: u32, h: u32) -> Result<(), DecodeError> {
    if w == 0 || h == 0 {
        return Err(DecodeError::Failed("animated image has zero dimensions".into()));
    }
    let frame_bytes = u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4);
    if frame_bytes > MAX_DECODE_BYTES as u64 {
        return Err(DecodeError::BudgetExceeded {
            size: frame_bytes,
            limit: MAX_DECODE_BYTES as u64,
        });
    }
    Ok(())
}

fn open_frames(
    kind: AnimatedKind,
    bytes: Arc<[u8]>,
) -> Result<(SendFrames, u32, u32), DecodeError> {
    match kind {
        AnimatedKind::Gif => {
            assert_send::<image::codecs::gif::GifDecoder<Cursor<Arc<[u8]>>>>();
            let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes))
                .map_err(|e| DecodeError::Failed(e.to_string()))?;
            let (w, h) = decoder.dimensions();
            check_canvas_budget(w, h)?;
            Ok((SendFrames(decoder.into_frames()), w, h))
        }
        AnimatedKind::WebP => {
            assert_send::<image::codecs::webp::WebPDecoder<Cursor<Arc<[u8]>>>>();
            let decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
                .map_err(|e| DecodeError::Failed(e.to_string()))?;
            if !decoder.has_animation() {
                return Err(DecodeError::Failed("static WebP".into()));
            }
            let (w, h) = decoder.dimensions();
            check_canvas_budget(w, h)?;
            Ok((SendFrames(decoder.into_frames()), w, h))
        }
        AnimatedKind::Apng => {
            assert_send::<image::codecs::png::ApngDecoder<Cursor<Arc<[u8]>>>>();
            let decoder = image::codecs::png::PngDecoder::new(Cursor::new(bytes))
                .map_err(|e| DecodeError::Failed(e.to_string()))?;
            let (w, h) = decoder.dimensions();
            check_canvas_budget(w, h)?;
            let is_apng = decoder
                .is_apng()
                .map_err(|e| DecodeError::Failed(e.to_string()))?;
            if !is_apng {
                return Err(DecodeError::Failed("static PNG".into()));
            }
            let apng = decoder
                .apng()
                .map_err(|e| DecodeError::Failed(e.to_string()))?;
            Ok((SendFrames(apng.into_frames()), w, h))
        }
    }
}

fn convert_frame(frame: image::Frame, cap_px: u32) -> DecodedFrame {
    let (numer, denom) = frame.delay().numer_denom_ms();
    let raw_ms = if denom == 0 {
        0
    } else {
        (u64::from(numer) / u64::from(denom)) as u32
    };
    let delay_ms = normalize_frame_delay_ms(raw_ms);
    let rgba = frame.into_buffer();
    let (w, h) = (rgba.width(), rgba.height());
    let resized = if w.max(h) > cap_px {
        image::DynamicImage::ImageRgba8(rgba)
            .thumbnail(cap_px, cap_px)
            .into_rgba8()
    } else {
        rgba
    };
    let (rw, rh) = (resized.width(), resized.height());
    let bgra = rgba_to_straight_bgra(resized.into_raw());
    DecodedFrame {
        width: rw,
        height: rh,
        bgra,
        delay_ms,
    }
}

/// Streaming decoder for multi-frame GIF, Animated WebP, and APNG assets.
pub struct AnimatedStream {
    kind: AnimatedKind,
    bytes: Arc<[u8]>,
    natural_width: u32,
    natural_height: u32,
    cap_px: u32,
    decoded_max_px: u32,
    frames: SendFrames,
    prefetched: Option<DecodedFrame>,
}

impl AnimatedStream {
    pub fn kind(&self) -> AnimatedKind {
        self.kind
    }

    pub fn natural_size(&self) -> (u32, u32) {
        (self.natural_width, self.natural_height)
    }

    pub fn decoded_max_px(&self) -> u32 {
        self.decoded_max_px
    }

    /// Updates the display target edge for subsequent decoded frames.
    pub fn set_target_max_px(&mut self, target_max_px: u32) {
        self.cap_px = clamp_decode_max_px(target_max_px, self.natural_width, self.natural_height);
    }

    /// Decodes the next composited frame, transparently looping back to frame 0
    /// once the stream reaches the end.
    pub fn next_frame(&mut self) -> Option<DecodedFrame> {
        if let Some(frame) = self.prefetched.take() {
            self.decoded_max_px = frame.width.max(frame.height);
            return Some(frame);
        }
        if let Some(Ok(frame)) = self.frames.0.next() {
            let decoded = convert_frame(frame, self.cap_px);
            self.decoded_max_px = decoded.width.max(decoded.height);
            return Some(decoded);
        }
        // End of stream (or frame error): rewind cleanly to frame 0 for seamless looping.
        let (fresh, _, _) = open_frames(self.kind, Arc::clone(&self.bytes)).ok()?;
        self.frames = fresh;
        let frame = self.frames.0.next()?.ok()?;
        let decoded = convert_frame(frame, self.cap_px);
        self.decoded_max_px = decoded.width.max(decoded.height);
        Some(decoded)
    }
}

/// Attempts to open `bytes` as a multi-frame [`AnimatedStream`].
///
/// Returns:
/// - `Ok(Some((stream, first_frame)))` when the input is an animated GIF,
///   Animated WebP, or APNG containing at least 2 frames.
/// - `Ok(None)` when the input is static (including single-frame GIF/WebP/APNG)
///   or a non-animated format, so callers proceed to static decoding.
/// - `Err(DecodeError::BudgetExceeded { .. })` when canvas dimensions exceed
///   `MAX_DECODE_BYTES`.
pub fn try_open_animated(
    bytes: Arc<[u8]>,
    target_max_px: u32,
) -> Result<Option<(AnimatedStream, DecodedFrame)>, DecodeError> {
    let kind = match sniff_format(&bytes) {
        Some(SniffedMediaFormat::Gif) => AnimatedKind::Gif,
        Some(SniffedMediaFormat::WebP) => AnimatedKind::WebP,
        Some(SniffedMediaFormat::Apng) => AnimatedKind::Apng,
        _ => return Ok(None),
    };

    let (mut frames, natural_width, natural_height) = match open_frames(kind, Arc::clone(&bytes)) {
        Ok(opened) => opened,
        Err(err @ DecodeError::BudgetExceeded { .. }) => return Err(err),
        Err(DecodeError::Failed(_)) => return Ok(None),
    };

    let cap_px = clamp_decode_max_px(target_max_px, natural_width, natural_height);
    let Some(Ok(first_raw)) = frames.0.next() else {
        return Ok(None);
    };
    let first = convert_frame(first_raw, cap_px);

    // Peek frame 1: single-frame GIF/WebP/APNG stays on the static path.
    let Some(Ok(second_raw)) = frames.0.next() else {
        return Ok(None);
    };
    let second = convert_frame(second_raw, cap_px);

    let decoded_max_px = first.width.max(first.height);
    let stream = AnimatedStream {
        kind,
        bytes,
        natural_width,
        natural_height,
        cap_px,
        decoded_max_px,
        frames,
        prefetched: Some(second),
    };
    Ok(Some((stream, first)))
}

/// Decodes a bounded snapshot of frames from an animated GIF, Animated WebP, or
/// APNG for consumers that render a GPUI `RenderImage` directly (Markdown
/// `AssetBroker` and Chat inline media), preserving full compositing,
/// Straight-BGRA pixel layout, normalized delays, and strict byte accounting.
pub fn decode_animated_bounded(
    bytes: Arc<[u8]>,
    target_max_px: u32,
    max_frames: usize,
    max_bytes: usize,
) -> Result<Option<DecodedImage>, DecodeError> {
    let Some((mut stream, first)) = try_open_animated(bytes, target_max_px)? else {
        return Ok(None);
    };
    let (natural_width, natural_height) = stream.natural_size();
    let decoded_max_px = first.width.max(first.height);
    let mut total_bytes = first.byte_len();
    let mut out = vec![first];

    let cap_frames = max_frames.max(1);
    while out.len() < cap_frames {
        // Pull without wrapping past the first loop.
        let next = if let Some(pre) = stream.prefetched.take() {
            pre
        } else {
            let Some(Ok(raw)) = stream.frames.0.next() else {
                break;
            };
            convert_frame(raw, stream.cap_px)
        };
        if total_bytes.saturating_add(next.byte_len()) > max_bytes {
            break;
        }
        total_bytes += next.byte_len();
        out.push(next);
    }

    Ok(Some(DecodedImage {
        natural_width,
        natural_height,
        decoded_max_px,
        frames: out,
    }))
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/unit/po_platform/media/animated_stream.rs"]
mod unit_tests;
