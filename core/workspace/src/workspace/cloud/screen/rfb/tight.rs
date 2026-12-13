//! TigerVNC / TightVNC `Tight` (encoding 7) decoder supporting Fill, Basic
//! (Copy, Palette, Gradient across 4 persistent zlib streams), and JPEG
//! sub-encoding for 5–10× smaller webpage and scrolling updates.
use super::{
    super::TransportError,
    ByteReader, MAX_PACKET_BYTES,
    framebuffer::Framebuffer,
    zrle::inflate_stream,
};
use flate2::Decompress;

pub(super) struct TightDecoder {
    streams: [Decompress; 4],
    inflate_buf: Vec<u8>,
}

impl TightDecoder {
    pub fn new() -> Self {
        Self {
            streams: [
                Decompress::new(true),
                Decompress::new(true),
                Decompress::new(true),
                Decompress::new(true),
            ],
            inflate_buf: Vec::new(),
        }
    }

    pub async fn decode_rect(
        &mut self,
        reader: &mut ByteReader,
        fb: &mut Framebuffer,
        rx: u16,
        ry: u16,
        rw: u16,
        rh: u16,
    ) -> Result<(), TransportError> {
        fb.check_rect(rx, ry, rw, rh)?;
        let ctrl = reader.u8().await?;
        for (i, stream) in self.streams.iter_mut().enumerate() {
            if ctrl & (1 << i) != 0 {
                *stream = Decompress::new(true);
            }
        }
        let mode = ctrl >> 4;
        match mode {
            0x08 => {
                // FillCompression: 1 TPIXEL [R, G, B] (3 bytes for 24-bit depth true-colour).
                let rgb = reader.read_exact(3).await?;
                fb.fill_rect(rx, ry, rw, rh, [rgb[2], rgb[1], rgb[0], 0xff]);
                Ok(())
            }
            0x09 => {
                // JpegCompression: compact length + standard JPEG frame.
                let len = read_compact_len(reader).await?;
                let jpeg = reader.read_exact(len).await?;
                let decoded = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
                    .map_err(|_| TransportError::Protocol)?
                    .to_rgb8();
                if decoded.width() != u32::from(rw) || decoded.height() != u32::from(rh) {
                    return Err(TransportError::Protocol);
                }
                fb.blit_rgb_as_bgra(rx, ry, rw, rh, decoded.as_raw())
            }
            0x00..=0x07 => {
                // BasicCompression: 2-bit stream id + optional filter id.
                let stream_id = usize::from(mode & 0x03);
                let filter_id = if ctrl & 0x40 != 0 {
                    reader.u8().await?
                } else {
                    0
                };
                match filter_id {
                    0 => {
                        // CopyFilter: w * h * 3 TPIXEL [R, G, B].
                        let expected = usize::from(rw) * usize::from(rh) * 3;
                        let data = self.read_basic_data(reader, stream_id, expected).await?;
                        fb.blit_rgb_as_bgra(rx, ry, rw, rh, data)
                    }
                    1 => {
                        // PaletteFilter: (u8 + 1) colors in TPIXEL [R, G, B].
                        let num_colors = usize::from(reader.u8().await?) + 1;
                        let raw_pal = reader.read_exact(num_colors * 3).await?;
                        let mut pal = [[0u8; 4]; 256];
                        for (dst, src) in pal[..num_colors].iter_mut().zip(raw_pal.chunks_exact(3))
                        {
                            *dst = [src[2], src[1], src[0], 0xff];
                        }
                        if num_colors == 2 {
                            let row_bytes = usize::from(rw).div_ceil(8);
                            let expected = row_bytes * usize::from(rh);
                            let data = self.read_basic_data(reader, stream_id, expected).await?;
                            for py in 0..rh {
                                let row = &data[usize::from(py) * row_bytes..];
                                for px in 0..rw {
                                    let byte = row[usize::from(px / 8)];
                                    let bit = (byte >> (7 - (px & 7))) & 1;
                                    fb.put_pixel(rx + px, ry + py, pal[usize::from(bit)]);
                                }
                            }
                        } else {
                            let expected = usize::from(rw) * usize::from(rh);
                            let data = self.read_basic_data(reader, stream_id, expected).await?;
                            for py in 0..rh {
                                let row_off = usize::from(py) * usize::from(rw);
                                for px in 0..rw {
                                    let idx = usize::from(data[row_off + usize::from(px)]);
                                    if idx >= num_colors {
                                        return Err(TransportError::Protocol);
                                    }
                                    fb.put_pixel(rx + px, ry + py, pal[idx]);
                                }
                            }
                        }
                        Ok(())
                    }
                    2 => {
                        // GradientFilter: 24-bit RGB predictor residuals.
                        let expected = usize::from(rw) * usize::from(rh) * 3;
                        let data = self.read_basic_data(reader, stream_id, expected).await?;
                        let w = usize::from(rw);
                        let mut prev_row = vec![[0i32; 3]; w];
                        let mut cur_row = vec![[0i32; 3]; w];
                        let mut idx = 0usize;
                        for py in 0..rh {
                            for px in 0..w {
                                let mut rgb = [0u8; 3];
                                for c in 0..3 {
                                    let left = if px > 0 { cur_row[px - 1][c] } else { 0 };
                                    let up = if py > 0 { prev_row[px][c] } else { 0 };
                                    let upleft = if px > 0 && py > 0 {
                                        prev_row[px - 1][c]
                                    } else {
                                        0
                                    };
                                    let pred = (left + up - upleft).clamp(0, 255);
                                    let val = (pred + i32::from(data[idx])) & 0xff;
                                    cur_row[px][c] = val;
                                    rgb[c] = val as u8;
                                    idx += 1;
                                }
                                fb.put_pixel(
                                    rx + px as u16,
                                    ry + py,
                                    [rgb[2], rgb[1], rgb[0], 0xff],
                                );
                            }
                            std::mem::swap(&mut prev_row, &mut cur_row);
                        }
                        Ok(())
                    }
                    _ => Err(TransportError::Protocol),
                }
            }
            _ => Err(TransportError::Protocol),
        }
    }

    async fn read_basic_data<'a>(
        &'a mut self,
        reader: &mut ByteReader,
        stream_id: usize,
        expected: usize,
    ) -> Result<&'a [u8], TransportError> {
        if expected < 12 {
            self.inflate_buf = reader.read_exact(expected).await?;
            return Ok(&self.inflate_buf);
        }
        let compressed_len = read_compact_len(reader).await?;
        let compressed = reader.read_exact(compressed_len).await?;
        inflate_stream(
            &mut self.streams[stream_id],
            &compressed,
            Some(expected),
            &mut self.inflate_buf,
        )?;
        Ok(&self.inflate_buf)
    }
}

async fn read_compact_len(reader: &mut ByteReader) -> Result<usize, TransportError> {
    let b0 = usize::from(reader.u8().await?);
    let mut len = b0 & 0x7f;
    if b0 & 0x80 != 0 {
        let b1 = usize::from(reader.u8().await?);
        len |= (b1 & 0x7f) << 7;
        if b1 & 0x80 != 0 {
            let b2 = usize::from(reader.u8().await?);
            len |= b2 << 14;
        }
    }
    if len > MAX_PACKET_BYTES {
        return Err(TransportError::Protocol);
    }
    Ok(len)
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::cloud::auth::ScreenSocket;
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
            tight.decode_rect(&mut reader, &mut fb, 0, 0, 2, 2).await.unwrap();
            tight.decode_rect(&mut reader, &mut fb, 2, 0, 2, 2).await.unwrap();
            tight.decode_rect(&mut reader, &mut fb, 4, 0, 2, 2).await.unwrap();
            tight.decode_rect(&mut reader, &mut fb, 0, 2, 4, 2).await.unwrap();

            // Check Fill at (0, 0): BGRA [0x30, 0x20, 0x10, 0xff]
            assert_eq!(&fb.pixels[0..4], &[0x30, 0x20, 0x10, 0xff]);
            // Check Palette at (2, 0) = green [0, 255, 0, 255], (3, 0) = red [0, 0, 255, 255]
            assert_eq!(&fb.pixels[2 * 4..3 * 4], &[0, 255, 0, 0xff]);
            assert_eq!(&fb.pixels[3 * 4..4 * 4], &[0, 0, 255, 0xff]);
            // Check Copy at (4, 0): RGB [10,20,30] -> BGRA [30,20,10,255]
            assert_eq!(&fb.pixels[4 * 4..5 * 4], &[30, 20, 10, 0xff]);
            // Check JPEG at (0, 2): blue RGB (0, 0, 255) -> BGRA [high B, low G, low R, 255]
            let j_off = (2 * 8) * 4;
            assert!(fb.pixels[j_off] > 230, "blue channel high: {:?}", &fb.pixels[j_off..j_off + 4]);
            assert!(fb.pixels[j_off + 2] < 25, "red channel low: {:?}", &fb.pixels[j_off..j_off + 4]);
        });
    }
}
