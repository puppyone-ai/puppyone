use super::*;
use core::prelude::v1::test;

#[test]
fn visible_fallback_summary_surfaces_oversized_missing_and_blocked_reasons() {
    let oversized = describe_failure(
        "poster.png",
        &AssetFailure::ExceedsLimit {
            limit_bytes: 32 * 1024 * 1024,
        },
    );
    assert_eq!(oversized.title, "poster.png");
    assert!(
        oversized.reason.contains("32 MB"),
        "expected size limit in reason, got {:?}",
        oversized.reason
    );
    assert!(!oversized.retryable);

    let missing = describe_failure("diagram.png", &AssetFailure::NotFound);
    assert!(
        missing.reason.contains("File not found"),
        "expected missing detail in reason, got {:?}",
        missing.reason
    );
    assert!(missing.retryable);

    let blocked = describe_failure("outside.png", &AssetFailure::Blocked);
    assert!(!blocked.reason.is_empty());
    assert!(!blocked.retryable);

    let network = describe_failure("remote.png", &AssetFailure::Network("HTTP 503".into()));
    assert!(network.reason.contains("HTTP 503"));
    assert!(network.retryable);
}
