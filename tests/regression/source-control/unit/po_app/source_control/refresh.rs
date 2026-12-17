use super::*;
use core::prelude::v1::test;

#[test]
fn remote_fetches_need_focus_and_a_gap() {
    let s = Duration::from_secs;
    assert!(should_fetch_remote(true, true, None, REMOTE_MIN_GAP));
    assert!(!should_fetch_remote(false, true, None, REMOTE_MIN_GAP));
    assert!(!should_fetch_remote(true, false, None, REMOTE_MIN_GAP));
    assert!(!should_fetch_remote(
        true,
        true,
        Some(s(10)),
        REMOTE_MIN_GAP
    ));
    assert!(should_fetch_remote(true, true, Some(s(15)), REMOTE_MIN_GAP));
    assert!(!should_fetch_remote(
        true,
        true,
        Some(s(59)),
        REMOTE_FOCUS_STALE
    ));
}

#[test]
fn metadata_noise_is_filtered_like_the_product() {
    for noise in [
        "index.lock",
        "HEAD.lock",
        "objects",
        "objects/ab/cdef",
        "x.cookie",
    ] {
        assert!(metadata_noise(noise), "{noise}");
    }
    for signal in [
        "HEAD",
        "index",
        "refs/heads/main",
        "packed-refs",
        "FETCH_HEAD",
        "MERGE_HEAD",
    ] {
        assert!(!metadata_noise(signal), "{signal}");
    }
}
