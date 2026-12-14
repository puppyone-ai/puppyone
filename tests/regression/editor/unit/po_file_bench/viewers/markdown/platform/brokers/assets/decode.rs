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
