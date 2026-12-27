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
