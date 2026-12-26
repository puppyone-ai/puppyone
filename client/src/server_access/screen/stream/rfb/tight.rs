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
#[path = "../../../../../../tests/regression/screen/unit/po_client/server_access/screen/stream/rfb/tight.rs"]
mod unit_tests;
