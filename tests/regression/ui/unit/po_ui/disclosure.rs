use super::*;
use core::prelude::v1::test;

#[test]
fn opens_closes_and_reverses_mid_flight_along_sidebar_trapezoid() {
    let mut tracker = DisclosureTracker::default();
    assert!(!tracker.has_active());
    assert_eq!(
        tracker.frame("step:1", false),
        DisclosureFrame::settled(false)
    );

    tracker.set_controlled_target("step:1", "row:1", true);
    assert!(tracker.has_active());
    let start = tracker.frame("step:1", true);
    assert!(start.animating);
    assert!(!start.closing_ghost);
    assert!(start.openness < 0.001);

    tracker.advance_all(DISCLOSURE_DURATION / 2);
    let mid = tracker.frame("step:1", true);
    assert!((mid.openness - 0.5).abs() < 0.001);

    // Mid-flight reversal continues smoothly from 0.5 -> 0.
    tracker.set_controlled_target("step:1", "row:1", false);
    let reversed = tracker.frame("step:1", false);
    assert!(reversed.animating);
    assert!(reversed.closing_ghost);
    assert!(reversed.visible(false));
    assert!((reversed.openness - 0.5).abs() < 0.001);

    tracker.advance_all(DISCLOSURE_DURATION / 2);
    let affected = tracker.tick();
    assert_eq!(affected, vec!["row:1".to_owned()]);
    assert!(!tracker.has_active());
    assert_eq!(
        tracker.frame("step:1", false),
        DisclosureFrame::settled(false)
    );
}

#[test]
fn reduced_motion_snaps_without_transition() {
    let mut tracker = DisclosureTracker::default();
    tracker.set_target_with("step:1", "row:1", true, false, Timeline::controlled);
    assert!(!tracker.has_active());
    assert_eq!(
        tracker.frame("step:1", true),
        DisclosureFrame::settled(true)
    );
}

#[test]
fn live_items_hydrate_quietly_and_animate_new_entries() {
    let mut tracker = DisclosureTracker::default();
    assert!(!tracker.observe_live_items("row:live", "live-lane", &[0], true));
    assert!(!tracker.has_active());
    assert!(tracker.observe_live_items("row:live", "live-lane", &[0, 2], true));
    assert!(tracker.has_active());
    let frame = tracker.frame("live-lane:row:live:2", true);
    assert!(frame.animating);
    assert!(frame.openness < 0.05);
}
