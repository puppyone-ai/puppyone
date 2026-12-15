use crate::file_bench::viewers::markdown::shared::media::split_image_alt;
use core::prelude::v1::test;

#[test]
fn sizes_follow_the_alt_text() {
    assert_eq!(
        split_image_alt("Logo|300"),
        ("Logo".into(), Some((300., None)))
    );
    assert_eq!(
        split_image_alt("Logo | 300x200"),
        ("Logo".into(), Some((300., Some(200.))))
    );
    assert_eq!(split_image_alt("a|b"), ("a|b".into(), None));
}
