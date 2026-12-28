use super::*;
use crate::cloud_access::account::ScreenSocket;
use core::prelude::v1::test;
use flate2::{Compress, FlushCompress};
use std::io::Cursor;

fn encode_compact_len(mut len: usize, out: &mut Vec<u8>) {
    let mut b0 = (len & 0x7f) as u8;
    len >>= 7;
    if len > 0 {
        b0 |= 0x80;
    }
    out.push(b0);
    if len > 0 {
        let mut b1 = (len & 0x7f) as u8;
        len >>= 7;
        if len > 0 {
            b1 |= 0x80;
        }
        out.push(b1);
        if len > 0 {
            out.push((len & 0xff) as u8);
        }
    }
}

fn deflate_sync(comp: &mut Compress, raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; raw.len() + 64];
    let before = comp.total_out();
    comp.compress(raw, &mut out, FlushCompress::Sync).unwrap();
    out.truncate((comp.total_out() - before) as usize);
    out
}

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    struct W(std::thread::Thread);
    impl std::task::Wake for W {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = std::task::Waker::from(std::sync::Arc::new(W(std::thread::current())));
    let mut cx = std::task::Context::from_waker(&waker);
    let mut fut = std::pin::pin!(fut);
    loop {
        match fut.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(out) => return out,
            std::task::Poll::Pending => std::thread::park(),
        }
    }
}

#[test]
fn tight_decodes_three_color_rows_and_rejects_an_unknown_index() {
    let (client, server) = ScreenSocket::pair();
    let (_, rx) = client.into_split();
    let mut reader = ByteReader::new(rx);
    let mut decoder = TightDecoder::new();
    let mut fb = Framebuffer::new(2, 2).unwrap();
    let palette = [0x40, 1, 2, 255, 0, 0, 0, 255, 0, 0, 0, 255];
    block_on(async {
        server
            .send([&palette[..], &[2, 0, 1, 2]].concat())
            .await
            .unwrap();
        decoder
            .decode_rect(&mut reader, &mut fb, 0, 0, 2, 2)
            .await
            .unwrap();
        let blue = [255, 0, 0, 255];
        let red = [0, 0, 255, 255];
        let green = [0, 255, 0, 255];
        assert_eq!(fb.pixels, [blue, red, green, blue].concat());
        server.send([&palette[..], &[3]].concat()).await.unwrap();
        drop(server);
        assert_eq!(
            decoder.decode_rect(&mut reader, &mut fb, 0, 0, 1, 1).await,
            Err(TransportError::Protocol)
        );
    });
}

#[test]
fn gradient_clamps_the_predictor_before_adding_wrapping_residuals() {
    let (client, server) = ScreenSocket::pair();
    let (_, rx) = client.into_split();
    let mut reader = ByteReader::new(rx);
    let mut fb = Framebuffer::new(2, 2).unwrap();
    // The fourth predictor is (290, -90, 130). Clamp to (255, 0, 130)
    // before adding (2, 6, 5) modulo 256, then convert RGB to BGRA.
    let residuals = [10, 100, 100, 190, 156, 10, 90, 166, 20, 2, 6, 5];
    let mut stream = Compress::new(flate2::Compression::default(), true);
    let compressed = deflate_sync(&mut stream, &residuals);
    let mut wire = vec![0x40, 2];
    encode_compact_len(compressed.len(), &mut wire);
    wire.extend(compressed);
    block_on(async {
        server.send(wire).await.unwrap();
        drop(server);
        TightDecoder::new()
            .decode_rect(&mut reader, &mut fb, 0, 0, 2, 2)
            .await
            .unwrap();
    });
    assert_eq!(
        fb.pixels,
        [
            100, 100, 10, 255, 110, 0, 200, 255, 120, 10, 100, 255, 135, 6, 1, 255
        ]
    );
}

#[test]
fn tight_decodes_fill_palette_copy_and_jpeg_with_rgb_to_bgra() {
    let (client_sock, server_sock) = ScreenSocket::pair();
    let (_, rx) = client_sock.into_split();
    let mut reader = ByteReader::new(rx);
    let mut tight = TightDecoder::new();
    let mut fb = Framebuffer::new(8, 4).unwrap();

    let mut wire = Vec::new();
    // 1. Fill (0,0,2,2) with TPIXEL RGB [0x10, 0x20, 0x30] -> BGRA [0x30, 0x20, 0x10, 0xff].
    wire.push(0x80);
    wire.extend_from_slice(&[0x10, 0x20, 0x30]);

    // 2. 2-color Palette raw (< 12 bytes) at (2,0,2,2): colors [R=255,G=0,B=0] and [R=0,G=255,B=0].
    //    bit pattern row0 = 0b1000_0000 (color 1, color 0), row1 = 0b0100_0000 (color 0, color 1).
    wire.push(0x40); // Basic stream 0 + read_filter
    wire.push(1); // PaletteFilter
    wire.push(1); // 2 colors
    wire.extend_from_slice(&[255, 0, 0, 0, 255, 0]);
    wire.extend_from_slice(&[0b1000_0000, 0b0100_0000]);

    // 3. Basic Copy zlib-compressed (>= 12 bytes) at (4,0,2,2): 4 RGB pixels = 12 bytes.
    let mut comp = Compress::new(flate2::Compression::default(), true);
    let raw_copy = vec![10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120];
    let z_copy = deflate_sync(&mut comp, &raw_copy);
    wire.push(0x01); // Basic stream 0, reset stream 0
    encode_compact_len(z_copy.len(), &mut wire);
    wire.extend_from_slice(&z_copy);

    // 4. JPEG sub-encoding (0x90) at (0,2,4,2) solid vivid blue RGB (0, 0, 255).
    let img = image::RgbImage::from_pixel(4, 2, image::Rgb([0, 0, 255]));
    let mut jpeg_buf = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut jpeg_buf, image::ImageFormat::Jpeg)
        .unwrap();
    let jpeg_bytes = jpeg_buf.into_inner();
    wire.push(0x90);
    encode_compact_len(jpeg_bytes.len(), &mut wire);
    wire.extend_from_slice(&jpeg_bytes);

    block_on(async move {
        server_sock.send(wire).await.unwrap();
        tight
            .decode_rect(&mut reader, &mut fb, 0, 0, 2, 2)
            .await
            .unwrap();
        tight
            .decode_rect(&mut reader, &mut fb, 2, 0, 2, 2)
            .await
            .unwrap();
        tight
            .decode_rect(&mut reader, &mut fb, 4, 0, 2, 2)
            .await
            .unwrap();
        tight
            .decode_rect(&mut reader, &mut fb, 0, 2, 4, 2)
            .await
            .unwrap();

        // Check Fill at (0, 0): BGRA [0x30, 0x20, 0x10, 0xff]
        assert_eq!(&fb.pixels[0..4], &[0x30, 0x20, 0x10, 0xff]);
        // Check Palette at (2, 0) = green [0, 255, 0, 255], (3, 0) = red [0, 0, 255, 255]
        assert_eq!(&fb.pixels[2 * 4..3 * 4], &[0, 255, 0, 0xff]);
        assert_eq!(&fb.pixels[3 * 4..4 * 4], &[0, 0, 255, 0xff]);
        // Check Copy at (4, 0): RGB [10,20,30] -> BGRA [30,20,10,255]
        assert_eq!(&fb.pixels[4 * 4..5 * 4], &[30, 20, 10, 0xff]);
        // Check JPEG at (0, 2): blue RGB (0, 0, 255) -> BGRA [high B, low G, low R, 255]
        let j_off = (2 * 8) * 4;
        assert!(
            fb.pixels[j_off] > 230,
            "blue channel high: {:?}",
            &fb.pixels[j_off..j_off + 4]
        );
        assert!(
            fb.pixels[j_off + 2] < 25,
            "red channel low: {:?}",
            &fb.pixels[j_off..j_off + 4]
        );
    });
}
