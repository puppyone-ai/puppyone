use super::*;
use core::prelude::v1::test;

#[test]
fn data_dir_token_is_stable_and_distinct() {
    let a = data_dir_token(Path::new("/tmp/a"));
    let b = data_dir_token(Path::new("/tmp/b"));
    assert_eq!(a.len(), 24);
    assert_ne!(a, b);
}
