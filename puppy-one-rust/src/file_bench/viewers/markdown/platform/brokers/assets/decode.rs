//! Bitmap format sniffing and restricted SVG rasterization for `AssetBroker`
//! (`platform/brokers/assets/decode.rs`, `R15`).
use crate::file_bench::viewers::markdown::platform::policy::svg::{self, SVG_SCALE};
use gpui::{ImageFormat, RenderImage};
use std::sync::Arc;

fn sniff_format(bytes: &[u8]) -> Option<ImageFormat> {
    let head = &bytes[..bytes.len().min(512)];
    Some(match head {
        [0x89, b'P', b'N', b'G', ..] => ImageFormat::Png,
        [0xff, 0xd8, 0xff, ..] => ImageFormat::Jpeg,
        [b'G', b'I', b'F', b'8', ..] => ImageFormat::Gif,
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => ImageFormat::Webp,
        [b'B', b'M', ..] => ImageFormat::Bmp,
        [0, 0, 1, 0, ..] => ImageFormat::Ico,
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => ImageFormat::Tiff,
        _ if String::from_utf8_lossy(head).contains("<svg") => ImageFormat::Svg,
        _ => return None,
    })
}

pub(super) fn decode_bitmap(
    bytes: Vec<u8>,
    svg_renderer: &gpui::SvgRenderer,
) -> Option<(Arc<RenderImage>, f32, f32, usize)> {
    let format = sniff_format(&bytes)?;
    if format == ImageFormat::Svg {
        return decode_svg_bitmap(&bytes);
    }
    let image = gpui::Image::from_bytes(format, bytes)
        .to_image_data(svg_renderer.clone())
        .ok()?;
    let size = image.size(0);
    let decoded_bytes = (size.width.0.max(1) as usize) * (size.height.0.max(1) as usize) * 4;
    Some((
        image,
        size.width.0 as f32,
        size.height.0 as f32,
        decoded_bytes,
    ))
}

/// Rasterizes untrusted SVG bytes through `platform::policy::svg`
/// (no local filesystem or network reads, `R15`).
pub(crate) fn decode_svg_bitmap(bytes: &[u8]) -> Option<(Arc<RenderImage>, f32, f32, usize)> {
    let raster = svg::rasterize_svg(bytes, SVG_SCALE).ok()?;
    let decoded_bytes = raster.bgra.len();
    let buf = image::RgbaImage::from_raw(raster.pixel_width, raster.pixel_height, raster.bgra)?;
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
    Some((
        image,
        raster.logical_width,
        raster.logical_height,
        decoded_bytes,
    ))
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn decode_bitmap_handles_png_gif_svg_and_rejects_corrupt_bytes() {
        let svg_renderer = gpui::SvgRenderer::new(Arc::new(()));

        let (png_img, pw, ph, pbytes) =
            decode_bitmap(make_png(20, 12), &svg_renderer).expect("png decodes");
        assert_eq!((pw, ph), (20., 12.));
        assert!(pbytes >= 20 * 12 * 4);
        assert_eq!(png_img.frame_count(), 1);

        let (gif_img, gw, gh, gbytes) =
            decode_bitmap(make_gif(16, 10), &svg_renderer).expect("gif decodes");
        assert_eq!((gw, gh), (16., 10.));
        assert!(gbytes >= 16 * 10 * 4);
        assert!(gif_img.frame_count() >= 1);

        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="18"><rect width="24" height="18" fill="red"/></svg>"#;
        let (_svg_img, sw, sh, sbytes) =
            decode_bitmap(svg.to_vec(), &svg_renderer).expect("svg decodes");
        assert_eq!((sw, sh), (24., 18.));
        assert!(sbytes > 0);

        assert!(decode_bitmap(b"not an image".to_vec(), &svg_renderer).is_none());
    }
}
