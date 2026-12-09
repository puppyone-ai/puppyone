//! Unified GPUI media primitives (`po-ui::media`):
//!
//! - [`cache::ByteBudgetLru`]: bounded byte-and-entry LRU cache for decoded
//!   media bitmaps.
//! - [`drawn::DrawnImages`]: pictures the app draws itself (liveries, SVG
//!   thumbnails), kept for reuse and handed back to GPUI when let go.
//! - [`playback::MediaPlayback`]: single-frame & streaming animated media
//!   controller with double-buffered Metal texture retirement, automatic pause
//!   when hidden / window inactive / Reduce Motion, and clean GPU release on drop.
//! - Straight-BGRA [`RenderImage`] constructors shared across Image Preview,
//!   Markdown images, and Agent Chat inline media.
pub mod cache;
pub mod drawn;
pub mod playback;

pub use cache::ByteBudgetLru;
pub use drawn::DrawnImages;
pub use playback::{MediaFrame, MediaFrameSource, MediaPlayback};

use gpui::RenderImage;
use std::sync::Arc;

/// Builds a single-frame GPUI [`RenderImage`] from Straight-BGRA pixel bytes.
pub fn render_image_from_bgra(
    width: u32,
    height: u32,
    bgra: Vec<u8>,
    delay_ms: u32,
) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(width, height, bgra)?;
    let frame = image::Frame::from_parts(
        buf,
        0,
        0,
        image::Delay::from_numer_denom_ms(delay_ms.max(20), 1),
    );
    Some(Arc::new(RenderImage::new(vec![frame])))
}

/// Builds a GPUI [`RenderImage`] from one or more Straight-BGRA frames
/// `(width, height, bgra, delay_ms)`.
pub fn render_image_from_frames(
    frames: impl IntoIterator<Item = (u32, u32, Vec<u8>, u32)>,
) -> Option<Arc<RenderImage>> {
    let built: Vec<image::Frame> = frames
        .into_iter()
        .filter_map(|(w, h, bgra, delay_ms)| {
            let buf = image::RgbaImage::from_raw(w, h, bgra)?;
            Some(image::Frame::from_parts(
                buf,
                0,
                0,
                image::Delay::from_numer_denom_ms(delay_ms.max(20), 1),
            ))
        })
        .collect();
    if built.is_empty() {
        return None;
    }
    Some(Arc::new(RenderImage::new(built)))
}
