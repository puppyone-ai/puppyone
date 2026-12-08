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
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;
    use std::io::Cursor;

    fn make_png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([210, 50, 30, 128]));
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    fn make_gif(w: u32, h: u32) -> Vec<u8> {
        let mut raw = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut raw);
            let f0 = image::Frame::from_parts(
                image::RgbaImage::from_pixel(w, h, image::Rgba([220, 40, 20, 255])),
                0,
                0,
                image::Delay::from_numer_denom_ms(40, 1),
            );
            let f1 = image::Frame::from_parts(
                image::RgbaImage::from_pixel(w, h, image::Rgba([20, 40, 220, 255])),
                0,
                0,
                image::Delay::from_numer_denom_ms(40, 1),
            );
            enc.encode_frames([f0, f1]).unwrap();
        }
        raw
    }

    fn make_animated_webp() -> Vec<u8> {
        let encode_vp8l = |rgba: [u8; 4]| -> Vec<u8> {
            let mut cur = Cursor::new(Vec::new());
            let img = image::RgbaImage::from_pixel(8, 6, image::Rgba(rgba));
            image::DynamicImage::ImageRgba8(img)
                .write_to(&mut cur, image::ImageFormat::WebP)
                .unwrap();
            cur.into_inner()[12..].to_vec()
        };
        let vp8l_0 = encode_vp8l([220, 40, 20, 255]);
        let vp8l_1 = encode_vp8l([20, 200, 40, 255]);
        let push_chunk = |dst: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]| {
            dst.extend_from_slice(tag);
            dst.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            dst.extend_from_slice(payload);
            if payload.len() % 2 == 1 {
                dst.push(0);
            }
        };
        let make_anmf = |duration_ms: u32, frame_chunk: &[u8]| -> Vec<u8> {
            let mut p = Vec::with_capacity(16 + frame_chunk.len());
            p.extend_from_slice(&[0, 0, 0, 0, 0, 0, 7, 0, 0, 5, 0, 0]);
            p.extend_from_slice(&duration_ms.to_le_bytes()[..3]);
            p.push(0x02);
            p.extend_from_slice(frame_chunk);
            p
        };
        let mut body = b"WEBP".to_vec();
        push_chunk(&mut body, b"VP8X", &[0x12, 0, 0, 0, 7, 0, 0, 5, 0, 0]);
        push_chunk(&mut body, b"ANIM", &[0, 0, 0, 0, 0, 0]);
        push_chunk(&mut body, b"ANMF", &make_anmf(50, &vp8l_0));
        push_chunk(&mut body, b"ANMF", &make_anmf(60, &vp8l_1));
        let mut riff = b"RIFF".to_vec();
        riff.extend_from_slice(&(body.len() as u32).to_le_bytes());
        riff.extend_from_slice(&body);
        riff
    }

    #[test]
    fn decode_bitmap_handles_png_gif_webp_svg_and_reports_multiframe_bytes() {
        let svg_renderer = gpui::SvgRenderer::new(Arc::new(()));

        let (png_img, pw, ph, pbytes) =
            decode_bitmap(make_png(20, 12), &svg_renderer).expect("png decodes");
        assert_eq!((pw, ph), (20., 12.));
        assert_eq!(pbytes, 20 * 12 * 4);
        assert_eq!(png_img.frame_count(), 1);

        let (gif_img, gw, gh, gbytes) =
            decode_bitmap(make_gif(16, 10), &svg_renderer).expect("gif decodes");
        assert_eq!((gw, gh), (16., 10.));
        assert_eq!(gif_img.frame_count(), 2);
        // Accurate multi-frame byte accounting: 2 frames * 16 * 10 * 4 bytes.
        assert_eq!(gbytes, 2 * 16 * 10 * 4);

        let (webp_img, ww, wh, wbytes) =
            decode_bitmap(make_animated_webp(), &svg_renderer).expect("animated webp decodes");
        assert_eq!((ww, wh), (8., 6.));
        assert_eq!(webp_img.frame_count(), 2);
        assert_eq!(wbytes, 2 * 8 * 6 * 4);

        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="18"><rect width="24" height="18" fill="red"/></svg>"#;
        let (_svg_img, sw, sh, sbytes) =
            decode_bitmap(svg.to_vec(), &svg_renderer).expect("svg decodes");
        assert_eq!((sw, sh), (24., 18.));
        assert!(sbytes > 0);

        assert!(decode_bitmap(b"not an image".to_vec(), &svg_renderer).is_none());
    }
}
