use super::*;
use core::prelude::v1::test;

#[test]
fn notice_ids_hash_like_the_product() {
    // `(Math.imul(2166136261 ^ 97, 16777619) >>> 0).toString(36)` for "a".
    assert_eq!(provider_notice_id("s", "a"), "provider-notice:s:1r9wi7g");
    assert_eq!(base36(35), "z");
}
