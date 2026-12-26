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
