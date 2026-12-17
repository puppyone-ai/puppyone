use super::*;
use core::prelude::v1::test;

#[test]
fn document_profiles_follow_product_thresholds() {
    assert_eq!(DocumentProfile::classify(100, 10), DocumentProfile::Normal);
    assert_eq!(
        DocumentProfile::classify(2 * 1024 * 1024, 10),
        DocumentProfile::Large
    );
    assert_eq!(
        DocumentProfile::classify(10, 300_000),
        DocumentProfile::Extreme
    );
}
