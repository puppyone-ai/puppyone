use super::*;
use core::prelude::v1::test;

#[test]
fn inline_math_scanner_follows_the_product_rules() {
    assert_eq!(scan_inline_math("a $x^2$ b"), vec![(2, 6)]);
    assert!(scan_inline_math("costs $5 and $10").is_empty());
    assert!(scan_inline_math("$$x$$ and $ y$").is_empty());
    assert!(scan_inline_math(r"\$x$").is_empty());
}
