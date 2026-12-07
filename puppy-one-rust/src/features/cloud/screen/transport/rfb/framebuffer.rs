//! Native BGRA8 framebuffer (`[B, G, R, 0xff]`) shared by all RFB codecs.
use super::super::{ScreenFrame, TransportError};

pub(super) const MAX_DIM: u16 = 8192;

pub(super) struct Framebuffer {
    pub width: u16,
    pub height: u16,
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: u16, height: u16) -> Result<Self, TransportError> {
        if width == 0 || height == 0 || width > MAX_DIM || height > MAX_DIM {
            return Err(TransportError::Protocol);
        }
        let mut pixels = vec![0u8; usize::from(width) * usize::from(height) * 4];
        for alpha in pixels.iter_mut().skip(3).step_by(4) {
            *alpha = 0xff;
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn check_rect(&self, x: u16, y: u16, w: u16, h: u16) -> Result<(), TransportError> {
        if u32::from(x) + u32::from(w) > u32::from(self.width)
            || u32::from(y) + u32::from(h) > u32::from(self.height)
        {
            Err(TransportError::Protocol)
        } else {
            Ok(())
        }
    }

    pub fn blit_bgra(
        &mut self,
        x: u16,
        y: u16,
        w: u16,
        h: u16,
        src: &[u8],
    ) -> Result<(), TransportError> {
        self.check_rect(x, y, w, h)?;
        let row_bytes = usize::from(w) * 4;
        if src.len() < row_bytes * usize::from(h) {
            return Err(TransportError::Protocol);
        }
        let stride = usize::from(self.width) * 4;
        for row in 0..usize::from(h) {
            let dst_off = (usize::from(y) + row) * stride + usize::from(x) * 4;
            let src_off = row * row_bytes;
            let dst = &mut self.pixels[dst_off..dst_off + row_bytes];
            dst.copy_from_slice(&src[src_off..src_off + row_bytes]);
            for alpha in dst.iter_mut().skip(3).step_by(4) {
                *alpha = 0xff;
            }
        }
        Ok(())
    }

    /// Blits packed 24-bit `[R, G, B]` pixels (used by Tight Copy, Tight JPEG,
    /// and Tight Gradient) directly into native `[B, G, R, 0xff]`.
    pub fn blit_rgb_as_bgra(
        &mut self,
        x: u16,
        y: u16,
        w: u16,
        h: u16,
        src_rgb: &[u8],
    ) -> Result<(), TransportError> {
        self.check_rect(x, y, w, h)?;
        let src_row_bytes = usize::from(w) * 3;
        if src_rgb.len() < src_row_bytes * usize::from(h) {
            return Err(TransportError::Protocol);
        }
        let stride = usize::from(self.width) * 4;
        for row in 0..usize::from(h) {
            let dst_off = (usize::from(y) + row) * stride + usize::from(x) * 4;
            let src_off = row * src_row_bytes;
            let dst = &mut self.pixels[dst_off..dst_off + usize::from(w) * 4];
            let src = &src_rgb[src_off..src_off + src_row_bytes];
            for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(3)) {
                d[0] = s[2]; // B
                d[1] = s[1]; // G
                d[2] = s[0]; // R
                d[3] = 0xff;
            }
        }
        Ok(())
    }

    pub fn copy_rect(
        &mut self,
        x: u16,
        y: u16,
        w: u16,
        h: u16,
        sx: u16,
        sy: u16,
    ) -> Result<(), TransportError> {
        self.check_rect(x, y, w, h)?;
        self.check_rect(sx, sy, w, h)?;
        if w == 0 || h == 0 || (x == sx && y == sy) {
            return Ok(());
        }
        let stride = usize::from(self.width) * 4;
        let row_bytes = usize::from(w) * 4;
        if sy < y {
            for row in (0..usize::from(h)).rev() {
                let s = (usize::from(sy) + row) * stride + usize::from(sx) * 4;
                let d = (usize::from(y) + row) * stride + usize::from(x) * 4;
                self.pixels.copy_within(s..s + row_bytes, d);
            }
        } else {
            for row in 0..usize::from(h) {
                let s = (usize::from(sy) + row) * stride + usize::from(sx) * 4;
                let d = (usize::from(y) + row) * stride + usize::from(x) * 4;
                self.pixels.copy_within(s..s + row_bytes, d);
            }
        }
        Ok(())
    }

    #[inline]
    pub fn put_pixel(&mut self, x: u16, y: u16, bgra: [u8; 4]) {
        let idx = (usize::from(y) * usize::from(self.width) + usize::from(x)) * 4;
        self.pixels[idx..idx + 4].copy_from_slice(&bgra);
    }

    pub fn fill_rect(&mut self, x: u16, y: u16, w: u16, h: u16, bgra: [u8; 4]) {
        let stride = usize::from(self.width) * 4;
        for row in 0..usize::from(h) {
            let start = (usize::from(y) + row) * stride + usize::from(x) * 4;
            for px in self.pixels[start..start + usize::from(w) * 4].chunks_exact_mut(4) {
                px.copy_from_slice(&bgra);
            }
        }
    }

    pub fn snapshot(&self) -> ScreenFrame {
        ScreenFrame {
            width: u32::from(self.width),
            height: u32::from(self.height),
            bgra: self.pixels.clone(),
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn copy_rect_handles_vertical_and_horizontal_overlap() {
        let mut fb = Framebuffer::new(4, 3).unwrap();
        fb.put_pixel(0, 0, [1, 2, 3, 0xff]);
        fb.put_pixel(1, 0, [4, 5, 6, 0xff]);
        fb.put_pixel(0, 1, [7, 8, 9, 0xff]);
        fb.put_pixel(1, 1, [10, 11, 12, 0xff]);
        fb.copy_rect(1, 1, 2, 2, 0, 0).unwrap();
        let idx_1_1 = (4 + 1) * 4;
        assert_eq!(&fb.pixels[idx_1_1..idx_1_1 + 4], &[1, 2, 3, 0xff]);
        assert_eq!(
            &fb.pixels[(2 * 4 + 2) * 4..(2 * 4 + 2) * 4 + 4],
            &[10, 11, 12, 0xff]
        );
    }

    #[test]
    fn blit_rgb_as_bgra_swaps_red_and_blue() {
        let mut fb = Framebuffer::new(2, 1).unwrap();
        fb.blit_rgb_as_bgra(0, 0, 2, 1, &[0xaa, 0xbb, 0xcc, 0x11, 0x22, 0x33])
            .unwrap();
        assert_eq!(
            &fb.pixels[..8],
            &[0xcc, 0xbb, 0xaa, 0xff, 0x33, 0x22, 0x11, 0xff]
        );
    }
}
