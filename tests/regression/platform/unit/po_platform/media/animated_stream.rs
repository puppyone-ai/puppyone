use super::*;
use std::io::Cursor;

fn make_gif(delays_ms: &[u32], colors: &[[u8; 4]]) -> Vec<u8> {
    let mut raw = Vec::new();
    {
        let mut enc = image::codecs::gif::GifEncoder::new(&mut raw);
        let frames: Vec<_> = delays_ms
            .iter()
            .zip(colors.iter())
            .map(|(&ms, &rgba)| {
                image::Frame::from_parts(
                    image::RgbaImage::from_pixel(8, 6, image::Rgba(rgba)),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(ms, 1),
                )
            })
            .collect();
        enc.encode_frames(frames).unwrap();
    }
    raw
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = u32::MAX;
    for &b in kind.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320u32 & 0u32.wrapping_sub(crc & 1));
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
    out
}

/// Builds a valid 2-frame 4x4 APNG in memory by combining two standard PNGs'
/// `IDAT` payloads with `acTL`, `fcTL`, and `fdAT` chunks.
fn make_apng_two_frames() -> Vec<u8> {
    let encode_png = |rgba: [u8; 4]| {
        let mut cur = Cursor::new(Vec::new());
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba(rgba));
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cur, image::ImageFormat::Png)
            .unwrap();
        cur.into_inner()
    };
    let extract_chunk = |png: &[u8], target: &[u8; 4]| -> Vec<u8> {
        let mut pos = 8;
        while pos + 12 <= png.len() {
            let len = u32::from_be_bytes(png[pos..pos + 4].try_into().unwrap()) as usize;
            let kind = &png[pos + 4..pos + 8];
            if kind == target {
                return png[pos + 8..pos + 8 + len].to_vec();
            }
            pos += 12 + len;
        }
        panic!("chunk not found");
    };

    let p0 = encode_png([220, 40, 20, 128]);
    let p1 = encode_png([20, 60, 230, 255]);
    let ihdr = extract_chunk(&p0, b"IHDR");
    let idat0 = extract_chunk(&p0, b"IDAT");
    let idat1 = extract_chunk(&p1, b"IDAT");

    let mut actl = Vec::new();
    actl.extend_from_slice(&2u32.to_be_bytes()); // num_frames = 2
    actl.extend_from_slice(&0u32.to_be_bytes()); // num_plays = infinite

    let make_fctl = |seq: u32, delay_num: u16, delay_den: u16| {
        let mut d = Vec::with_capacity(26);
        d.extend_from_slice(&seq.to_be_bytes());
        d.extend_from_slice(&4u32.to_be_bytes()); // width
        d.extend_from_slice(&4u32.to_be_bytes()); // height
        d.extend_from_slice(&0u32.to_be_bytes()); // x_offset
        d.extend_from_slice(&0u32.to_be_bytes()); // y_offset
        d.extend_from_slice(&delay_num.to_be_bytes());
        d.extend_from_slice(&delay_den.to_be_bytes());
        d.push(0); // dispose_op = NONE
        d.push(0); // blend_op = SOURCE
        d
    };

    let mut fdat1 = Vec::with_capacity(4 + idat1.len());
    fdat1.extend_from_slice(&2u32.to_be_bytes()); // sequence_number = 2
    fdat1.extend_from_slice(&idat1);

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    out.extend_from_slice(&png_chunk(b"acTL", &actl));
    out.extend_from_slice(&png_chunk(b"fcTL", &make_fctl(0, 0, 100))); // 0ms -> 100ms
    out.extend_from_slice(&png_chunk(b"IDAT", &idat0));
    out.extend_from_slice(&png_chunk(b"fcTL", &make_fctl(1, 50, 1000))); // 50ms
    out.extend_from_slice(&png_chunk(b"fdAT", &fdat1));
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    out
}

/// Builds a valid 2-frame 4x4 Animated WebP by wrapping two lossless VP8L
/// payloads in `VP8X` + `ANIM` + `ANMF` chunks.
fn make_animated_webp_two_frames() -> Vec<u8> {
    let encode_vp8l = |rgba: [u8; 4]| -> Vec<u8> {
        let mut cur = Cursor::new(Vec::new());
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba(rgba));
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cur, image::ImageFormat::WebP)
            .unwrap();
        let webp = cur.into_inner();
        // Skip RIFF(4) + size(4) + WEBP(4) = 12 bytes to get VP8L chunk.
        webp[12..].to_vec()
    };
    let vp8l_0 = encode_vp8l([220, 40, 20, 128]);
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
        p.extend_from_slice(&[0, 0, 0]); // x = 0
        p.extend_from_slice(&[0, 0, 0]); // y = 0
        p.extend_from_slice(&[3, 0, 0]); // width - 1 = 3 (4px)
        p.extend_from_slice(&[3, 0, 0]); // height - 1 = 3 (4px)
        let d = duration_ms.to_le_bytes();
        p.extend_from_slice(&d[..3]);
        p.push(0x02); // do-not-blend (replace), do-not-dispose
        p.extend_from_slice(frame_chunk);
        p
    };

    let mut body = Vec::new();
    body.extend_from_slice(b"WEBP");
    // VP8X: flags = alpha (0x10) | animation (0x02) = 0x12, 3 reserved, w-1=3, h-1=3.
    let vp8x = [0x12, 0, 0, 0, 3, 0, 0, 3, 0, 0];
    push_chunk(&mut body, b"VP8X", &vp8x);
    // ANIM: bgra(0) + loop_count(0 = infinite).
    push_chunk(&mut body, b"ANIM", &[0, 0, 0, 0, 0, 0]);
    push_chunk(&mut body, b"ANMF", &make_anmf(10, &vp8l_0)); // 10ms -> 100ms
    push_chunk(&mut body, b"ANMF", &make_anmf(70, &vp8l_1)); // 70ms

    let mut riff = Vec::with_capacity(8 + body.len());
    riff.extend_from_slice(b"RIFF");
    riff.extend_from_slice(&(body.len() as u32).to_le_bytes());
    riff.extend_from_slice(&body);
    riff
}

#[test]
fn gif_stream_loops_normalizes_delays_and_ignores_single_frame_gifs() {
    let single = make_gif(&[50], &[[200, 40, 20, 255]]);
    assert!(try_open_animated(Arc::from(single), 512).unwrap().is_none());

    let gif = make_gif(
        &[0, 10, 60],
        &[[220, 40, 20, 255], [20, 220, 40, 255], [20, 40, 220, 255]],
    );
    let (mut stream, f0) = try_open_animated(Arc::from(gif), 512)
        .unwrap()
        .expect("multi-frame GIF opens as AnimatedStream");
    assert_eq!(stream.kind(), AnimatedKind::Gif);
    assert_eq!(stream.natural_size(), (8, 6));
    assert_eq!(f0.delay_ms, 100); // 0ms normalized -> 100ms
    assert_eq!(&f0.bgra[..4], &[20, 40, 220, 255]); // Straight BGRA

    let f1 = stream.next_frame().unwrap();
    assert_eq!(f1.delay_ms, 100); // 10ms normalized -> 100ms
    assert_eq!(&f1.bgra[..4], &[40, 220, 20, 255]);

    let f2 = stream.next_frame().unwrap();
    assert_eq!(f2.delay_ms, 60);
    assert_eq!(&f2.bgra[..4], &[220, 40, 20, 255]);

    // Loops back to frame 0 seamlessly.
    let looped = stream.next_frame().unwrap();
    assert_eq!(looped.delay_ms, 100);
    assert_eq!(&looped.bgra[..4], &[20, 40, 220, 255]);
}

#[test]
fn apng_stream_decodes_straight_bgra_and_loops() {
    let apng = make_apng_two_frames();
    let (mut stream, f0) = try_open_animated(Arc::from(apng.clone()), 512)
        .unwrap()
        .expect("2-frame APNG opens as AnimatedStream");
    assert_eq!(stream.kind(), AnimatedKind::Apng);
    assert_eq!(stream.natural_size(), (4, 4));
    assert_eq!(f0.delay_ms, 100);
    // Frame 0 is semi-transparent [R=220, G=40, B=20, A=128] -> Straight BGRA [20, 40, 220, 128].
    assert_eq!(&f0.bgra[..4], &[20, 40, 220, 128]);

    let f1 = stream.next_frame().unwrap();
    assert_eq!(f1.delay_ms, 50);
    assert_eq!(&f1.bgra[..4], &[230, 60, 20, 255]);

    let looped = stream.next_frame().unwrap();
    assert_eq!(&looped.bgra[..4], &[20, 40, 220, 128]);

    // Bounded snapshot preserves both frames and accurate total_bytes.
    let snap = decode_animated_bounded(Arc::from(apng), 512, 10, MAX_DECODE_BYTES)
        .unwrap()
        .unwrap();
    assert_eq!(snap.frames.len(), 2);
    assert_eq!(snap.total_bytes(), 2 * 4 * 4 * 4);
}

#[test]
fn animated_webp_stream_decodes_straight_bgra_and_loops() {
    let webp = make_animated_webp_two_frames();
    let (mut stream, f0) = try_open_animated(Arc::from(webp.clone()), 512)
        .unwrap()
        .expect("2-frame Animated WebP opens as AnimatedStream");
    assert_eq!(stream.kind(), AnimatedKind::WebP);
    assert_eq!(stream.natural_size(), (4, 4));
    assert_eq!(f0.delay_ms, 100); // 10ms -> 100ms
    assert_eq!(&f0.bgra[..4], &[20, 40, 220, 128]);

    let f1 = stream.next_frame().unwrap();
    assert_eq!(f1.delay_ms, 70);
    assert_eq!(&f1.bgra[..4], &[40, 200, 20, 255]);

    let looped = stream.next_frame().unwrap();
    assert_eq!(&looped.bgra[..4], &[20, 40, 220, 128]);

    let snap = decode_animated_bounded(Arc::from(webp), 512, 10, MAX_DECODE_BYTES)
        .unwrap()
        .unwrap();
    assert_eq!(snap.frames.len(), 2);
    assert_eq!(snap.total_bytes(), 2 * 4 * 4 * 4);
}
