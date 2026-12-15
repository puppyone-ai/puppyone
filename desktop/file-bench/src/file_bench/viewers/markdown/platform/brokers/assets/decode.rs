//! Unified Markdown image decoding routed through `po-platform::media` and
//! `po-ui::media` (`platform/brokers/assets/decode.rs`, `R15`).
//!
//! Supports PNG, JPEG, GIF, Animated WebP, APNG, AVIF, HEIC, BMP, ICO, TIFF,
//! and restricted SVG — always in Straight-BGRA layout with bounded display
//! resolution and accurate total multi-frame byte accounting for `BrokerCore`.
use crate::{
    file_bench::viewers::markdown::platform::policy::svg::{self, SVG_SCALE},
    platform::media::{self, MAX_ANIMATION_FRAMES, SniffedMediaFormat},
    ui::media::{render_image_from_bgra, render_image_from_frames},
};
use gpui::RenderImage;
use std::sync::Arc;

/// Max decoded resident memory for a single Markdown image (including animated frames)
/// so one long animation cannot evict the entire 64 MiB `AssetBroker` cache.
const MAX_SINGLE_MARKDOWN_IMAGE_BYTES: usize = 16 * 1024 * 1024;
const MARKDOWN_DISPLAY_MAX_PX: u32 = 2048;

pub(super) fn decode_bitmap(
    bytes: Vec<u8>,
    _svg_renderer: &gpui::SvgRenderer,
) -> Option<(Arc<RenderImage>, f32, f32, usize)> {
    let format = media::sniff_format(&bytes)?;
    if format == SniffedMediaFormat::Svg {
        return decode_svg_bitmap(&bytes);
    }
    let decoded = media::decode_for_preview(
        Arc::from(bytes),
        None,
        u64::MAX,
        MARKDOWN_DISPLAY_MAX_PX,
        MAX_ANIMATION_FRAMES,
        MAX_SINGLE_MARKDOWN_IMAGE_BYTES,
    )
    .ok()?;
    let total_bytes = decoded.total_bytes().max(1);
    let natural_w = decoded.natural_width.max(1) as f32;
    let natural_h = decoded.natural_height.max(1) as f32;
    let image = render_image_from_frames(
        decoded
            .frames
            .into_iter()
            .map(|f| (f.width, f.height, f.bgra, f.delay_ms)),
    )?;
    Some((image, natural_w, natural_h, total_bytes))
}

/// Rasterizes untrusted SVG bytes through `platform::policy::svg`
/// (no local filesystem or network reads, `R15`).
pub(crate) fn decode_svg_bitmap(bytes: &[u8]) -> Option<(Arc<RenderImage>, f32, f32, usize)> {
    let raster = svg::rasterize_svg(bytes, SVG_SCALE).ok()?;
    let decoded_bytes = raster.bgra.len();
    let image = render_image_from_bgra(raster.pixel_width, raster.pixel_height, raster.bgra, 0)?;
    Some((
        image,
        raster.logical_width,
        raster.logical_height,
        decoded_bytes,
    ))
}

#[cfg(test)]
#[path = "../../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/platform/brokers/assets/decode.rs"]
mod unit_tests;
