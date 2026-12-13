//! RFC 6143 ZRLE & Zlib stream decoding into [`super::framebuffer::Framebuffer`].
use super::{
    super::TransportError,
    MAX_INFLATED_BYTES,
    framebuffer::Framebuffer,
};
use flate2::{Decompress, FlushDecompress, Status as InflateStatus};

pub(super) fn inflate_stream(
    stream: &mut Decompress,
    compressed: &[u8],
    exact: Option<usize>,
    out: &mut Vec<u8>,
) -> Result<(), TransportError> {
    out.clear();
    if let Some(cap) = exact {
        if cap > MAX_INFLATED_BYTES {
            return Err(TransportError::Protocol);
        }
        out.reserve(cap);
    }
    let mut in_pos = 0;
    let mut scratch = [0u8; 16384];
    loop {
        let before_in = stream.total_in();
        let before_out = stream.total_out();
        let status = stream
            .decompress(&compressed[in_pos..], &mut scratch, FlushDecompress::Sync)
            .map_err(|_| TransportError::Protocol)?;
        let consumed = (stream.total_in() - before_in) as usize;
        let produced = (stream.total_out() - before_out) as usize;
        in_pos += consumed;
        if out.len().saturating_add(produced) > MAX_INFLATED_BYTES {
            return Err(TransportError::Protocol);
        }
        out.extend_from_slice(&scratch[..produced]);
        if matches!(status, InflateStatus::StreamEnd)
            || (in_pos >= compressed.len() && produced == 0)
        {
            break;
        }
        if consumed == 0 && produced == 0 {
            return Err(TransportError::Protocol);
        }
    }
    if let Some(expected) = exact
        && out.len() != expected
    {
        return Err(TransportError::Protocol);
    }
    Ok(())
}

struct SliceCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> SliceCursor<'a> {
    fn u8(&mut self) -> Result<u8, TransportError> {
        let b = *self.data.get(self.pos).ok_or(TransportError::Protocol)?;
        self.pos += 1;
        Ok(b)
    }

    fn cpixel(&mut self) -> Result<[u8; 4], TransportError> {
        let s = self
            .data
            .get(self.pos..self.pos + 3)
            .ok_or(TransportError::Protocol)?;
        self.pos += 3;
        Ok([s[0], s[1], s[2], 0xff])
    }

    fn rle_len(&mut self, max: usize) -> Result<usize, TransportError> {
        let mut len = 1usize;
        loop {
            let b = usize::from(self.u8()?);
            len = len.saturating_add(b);
            if len > max {
                return Err(TransportError::Protocol);
            }
            if b != 255 {
                return Ok(len);
            }
        }
    }
}

pub(super) fn decode_zrle(
    fb: &mut Framebuffer,
    rx: u16,
    ry: u16,
    rw: u16,
    rh: u16,
    data: &[u8],
) -> Result<(), TransportError> {
    let mut cur = SliceCursor { data, pos: 0 };
    let mut ty = 0u16;
    while ty < rh {
        let th = (rh - ty).min(64);
        let mut tx = 0u16;
        while tx < rw {
            let tw = (rw - tx).min(64);
            let sub = cur.u8()?;
            match sub {
                0 => {
                    for py in 0..th {
                        for px in 0..tw {
                            fb.put_pixel(rx + tx + px, ry + ty + py, cur.cpixel()?);
                        }
                    }
                }
                1 => fb.fill_rect(rx + tx, ry + ty, tw, th, cur.cpixel()?),
                2..=16 => {
                    let size = usize::from(sub);
                    let mut pal = [[0u8; 4]; 16];
                    for entry in &mut pal[..size] {
                        *entry = cur.cpixel()?;
                    }
                    let bits: u8 = match size {
                        2 => 1,
                        3 | 4 => 2,
                        _ => 4,
                    };
                    let mask = (1u8 << bits) - 1;
                    for py in 0..th {
                        let mut byte = 0u8;
                        let mut shift = 0u8;
                        for px in 0..tw {
                            if shift == 0 {
                                byte = cur.u8()?;
                                shift = 8;
                            }
                            shift -= bits;
                            let idx = usize::from((byte >> shift) & mask);
                            if idx >= size {
                                return Err(TransportError::Protocol);
                            }
                            fb.put_pixel(rx + tx + px, ry + ty + py, pal[idx]);
                        }
                    }
                }
                128 => {
                    let total = usize::from(tw) * usize::from(th);
                    let mut i = 0;
                    while i < total {
                        let color = cur.cpixel()?;
                        let run = cur.rle_len(total - i)?;
                        for _ in 0..run {
                            let px = (i % usize::from(tw)) as u16;
                            let py = (i / usize::from(tw)) as u16;
                            fb.put_pixel(rx + tx + px, ry + ty + py, color);
                            i += 1;
                        }
                    }
                }
                130..=255 => {
                    let size = usize::from(sub - 128);
                    let mut pal = [[0u8; 4]; 127];
                    for entry in &mut pal[..size] {
                        *entry = cur.cpixel()?;
                    }
                    let total = usize::from(tw) * usize::from(th);
                    let mut i = 0;
                    while i < total {
                        let b = cur.u8()?;
                        let idx = usize::from(b & 0x7f);
                        if idx >= size {
                            return Err(TransportError::Protocol);
                        }
                        let run = if b & 0x80 == 0 {
                            1
                        } else {
                            cur.rle_len(total - i)?
                        };
                        let color = pal[idx];
                        for _ in 0..run {
                            let px = (i % usize::from(tw)) as u16;
                            let py = (i / usize::from(tw)) as u16;
                            fb.put_pixel(rx + tx + px, ry + ty + py, color);
                            i += 1;
                        }
                    }
                }
                _ => return Err(TransportError::Protocol),
            }
            tx += tw;
        }
        ty += th;
    }
    Ok(())
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn plain_runs_cross_rows_but_stop_before_the_raw_edge_tile() {
        // A run of 256 pixels fills a 64 x 4 tile, followed by a 1 x 4 raw tile.
        let wire = [
            128, 1, 2, 3, 255, 0, 0, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
        ];
        let mut fb = Framebuffer::new(66, 4).unwrap();
        decode_zrle(&mut fb, 1, 0, 65, 4, &wire).unwrap();
        for (y, row) in fb.pixels.chunks_exact(66 * 4).enumerate() {
            assert_eq!(&row[..4], &[0, 0, 0, 255]);
            assert!(row[4..260].chunks_exact(4).all(|p| p == [1, 2, 3, 255]));
            let b = 4 + y as u8 * 3;
            assert_eq!(&row[260..], &[b, b + 1, b + 2, 255]);
        }
    }

    #[test]
    fn packed_palettes_restart_at_byte_boundaries_for_each_row() {
        // Nonzero padding must not leak into the first pixel of the next row.
        for (size, indices) in [
            (2u8, &[0b1011_1111, 0b0101_1111][..]),
            (3, &[0b01_00_01_11, 0b00_01_00_11][..]),
            (5, &[0x10, 0x1f, 0x01, 0x0f][..]),
        ] {
            let mut wire = vec![size];
            for color in 0..size {
                wire.extend([color, 10, 20]);
            }
            wire.extend_from_slice(indices);
            let mut fb = Framebuffer::new(3, 2).unwrap();
            decode_zrle(&mut fb, 0, 0, 3, 2, &wire).unwrap();
            let blue: Vec<_> = fb.pixels.chunks_exact(4).map(|p| p[0]).collect();
            assert_eq!(blue, [1, 0, 1, 0, 1, 0], "palette size {size}");
        }
    }

    #[test]
    fn palette_runs_mix_single_pixels_and_repeated_colors() {
        let mut fb = Framebuffer::new(2, 2).unwrap();
        let wire = [130, 1, 2, 3, 4, 5, 6, 0, 0x81, 1, 0];
        decode_zrle(&mut fb, 0, 0, 2, 2, &wire).unwrap();
        let a = [1, 2, 3, 255];
        let b = [4, 5, 6, 255];
        assert_eq!(fb.pixels, [a, b, b, a].concat());
    }

    #[test]
    fn malformed_tiles_are_rejected_before_writing_outside_the_rectangle() {
        for wire in [
            &[0, 1, 2][..],                        // truncated raw pixel
            &[3, 0, 0, 0, 1, 1, 1, 2, 2, 2, 0xc0], // index 3 in a three-color palette
            &[128, 1, 2, 3, 1],                    // run exceeds tile
            &[130, 1, 2, 3, 4, 5, 6, 2],           // invalid run palette index
            &[130, 1, 2, 3, 4, 5, 6, 0x80],        // missing run length
            &[129],                                // reserved subencoding
        ] {
            let mut fb = Framebuffer::new(2, 1).unwrap();
            assert_eq!(
                decode_zrle(&mut fb, 0, 0, 1, 1, wire),
                Err(TransportError::Protocol)
            );
            assert_eq!(fb.pixels, [0, 0, 0, 255, 0, 0, 0, 255]);
        }
    }
}
