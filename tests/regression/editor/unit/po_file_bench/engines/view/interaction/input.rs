use super::*;

#[test]
fn to_utf16_and_from_utf16_clamp_mid_codepoint_and_out_of_bounds_safely() {
    let s = "a中文😀b";
    // 'a' = 0..1 (u16 0..1), '中' = 1..4 (u16 1..2), '文' = 4..7 (u16 2..3),
    // '😀' = 7..11 (u16 3..5), 'b' = 11..12 (u16 5..6).
    assert_eq!(to_utf16(s, 0), 0);
    assert_eq!(to_utf16(s, 1), 1);
    assert_eq!(to_utf16(s, 2), 1); // mid-'中' clamps back to byte 1 -> u16 1
    assert_eq!(to_utf16(s, 3), 1); // mid-'中'
    assert_eq!(to_utf16(s, 4), 2);
    assert_eq!(to_utf16(s, 8), 3); // mid-'😀' clamps back to byte 7 -> u16 3
    assert_eq!(to_utf16(s, 9), 3);
    assert_eq!(to_utf16(s, 10), 3);
    assert_eq!(to_utf16(s, 11), 5);
    assert_eq!(to_utf16(s, 999), 6);

    assert_eq!(from_utf16(s, 3), 7);
    assert_eq!(from_utf16(s, 4), 11); // mid-surrogate resolves to end of '😀'
    assert_eq!(from_utf16(s, 999), s.len());
}
