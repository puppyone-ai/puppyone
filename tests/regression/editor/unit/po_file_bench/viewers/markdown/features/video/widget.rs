use super::*;
use core::prelude::v1::test;

#[test]
fn oversized_and_missing_videos_surface_visible_fallback_reasons() {
    let oversized = describe_video_failure(
        "demo.mp4",
        &AssetFailure::ExceedsLimit {
            limit_bytes: 32 * 1024 * 1024,
        },
    );
    assert_eq!(oversized.title, "demo.mp4");
    assert!(
        oversized.reason.contains("32 MB"),
        "expected 32 MB limit in fallback reason, got {:?}",
        oversized.reason
    );
    assert!(oversized.retryable);

    let missing = describe_video_failure("missing.mp4", &AssetFailure::NotFound);
    assert!(
        missing.reason.contains("File not found"),
        "expected missing detail in fallback reason, got {:?}",
        missing.reason
    );
    assert!(missing.retryable);

    let blocked = describe_video_failure("../secret.mp4", &AssetFailure::Blocked);
    assert!(!blocked.reason.is_empty());
    assert!(!blocked.retryable);
}
