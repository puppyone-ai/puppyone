use super::*;

#[test]
fn availability_reports_status_and_localized_fallback() {
    assert!(Availability::Available.is_available());
    assert!(Availability::Available.reason().is_none());

    let missing = Availability::unavailable_with_detail(
        "office",
        "native.office.unavailable",
        "Office conversion is not available on this platform.",
    );
    assert!(!missing.is_available());
    let reason = missing.reason().unwrap();
    assert_eq!(reason.capability, "office");
    assert!(!reason.to_string().is_empty());
}
