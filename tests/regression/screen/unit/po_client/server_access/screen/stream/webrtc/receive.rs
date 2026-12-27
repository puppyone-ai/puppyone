use super::*;

#[test]
fn loss_bursts_request_one_keyframe_and_allow_later_recovery() {
    let t = Instant::now();
    let mut requests = KeyframeRequests::default();
    assert!(requests.due(t));
    for delay in [0, 1, 70, 300, 399] {
        assert!(!requests.due(t + Duration::from_millis(delay)));
    }
    assert!(requests.due(t + Duration::from_millis(400)));
    assert!(!requests.due(t + Duration::from_millis(500)));
    assert!(requests.due(t + Duration::from_secs(2)));
}
