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
#[path = "../../../../../../tests/regression/screen/unit/po_client/server_access/screen/stream/rfb/zrle.rs"]
mod unit_tests;
