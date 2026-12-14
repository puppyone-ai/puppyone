use super::{Side, bytes, side_value};
use core::prelude::v1::test;

#[test]
fn sizes_read_like_intl_short_units() {
    assert_eq!(bytes(Some(100)), "100 byte");
    assert_eq!(bytes(Some(1536)), "1.5 kB");
    assert_eq!(bytes(Some(2048)), "2 kB");
    assert_eq!(bytes(Some(5 * 1024 * 1024 + 300_000)), "5.3 MB");
}

#[test]
fn over_budget_revisions_keep_their_size_and_explain_unavailability() {
    assert_eq!(
        side_value(&Side::SizeLimited(25 * 1024 * 1024 + 1)),
        "25 MB · Unavailable"
    );
    assert_eq!(side_value(&Side::Present(Some(25 * 1024 * 1024))), "25 MB");
}
