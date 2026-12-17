use super::*;
use core::prelude::v1::test;
#[test]
fn utf16_offsets_map_to_char_boundaries() {
    assert_eq!(utf16_to_byte("a中🐶b", 0), 0);
    assert_eq!(utf16_to_byte("a中🐶b", 2), 4);
    // The emoji is two UTF-16 units and four bytes.
    assert_eq!(utf16_to_byte("a中🐶b", 4), 8);
    assert_eq!(utf16_to_byte("a中🐶b", 9), 9);
}
