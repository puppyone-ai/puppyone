use super::*;
use core::prelude::v1::test;

#[test]
fn hydration_and_newly_discovered_groups_do_not_animate() {
    let mut motion = SidebarMotion::default();
    assert!(!motion.sync_with(
        &[("machine:local", true)],
        false,
        true,
        Timeline::controlled
    ));
    assert!(!motion.is_running());

    // Cloud machine arrives later via catalog hydration: no spurious animation.
    assert!(!motion.sync_with(
        &[("machine:local", true), ("machine:cloud-a", false)],
        false,
        true,
        Timeline::controlled,
    ));
    assert!(!motion.is_running());
}

#[test]
fn opening_and_closing_follow_the_trapezoid_curve_and_settle() {
    let mut motion = SidebarMotion::default();
    motion.sync_with(
        &[("machine:local", true), ("machine:cloud-a", false)],
        false,
        true,
        Timeline::controlled,
    );

    // Expand cloud-a.
    assert!(motion.sync_with(
        &[("machine:local", true), ("machine:cloud-a", true)],
        false,
        true,
        Timeline::controlled,
    ));
    let start = motion.frame("machine:cloud-a", true);
    assert!(start.animating);
    assert!(!start.closing_ghost);
    assert!(start.openness < 0.001);

    // Halfway through 220ms, symmetric trapezoid is at 0.5.
    motion
        .transitions
        .get_mut("machine:cloud-a")
        .unwrap()
        .timeline
        .advance(DISCLOSURE_DURATION / 2);
    let mid = motion.frame("machine:cloud-a", true);
    assert!((mid.openness - 0.5).abs() < 0.001);

    // Finish open.
    motion
        .transitions
        .get_mut("machine:cloud-a")
        .unwrap()
        .timeline
        .advance(DISCLOSURE_DURATION / 2);
    assert!(!motion.sync_with(
        &[("machine:local", true), ("machine:cloud-a", true)],
        false,
        true,
        Timeline::controlled,
    ));
    let settled = motion.frame("machine:cloud-a", true);
    assert!(!settled.animating);
    assert_eq!(settled.openness, 1.);

    // Close cloud-a: paints closing ghost while retracting 1 -> 0.
    assert!(motion.sync_with(
        &[("machine:local", true), ("machine:cloud-a", false)],
        false,
        true,
        Timeline::controlled,
    ));
    let closing_start = motion.frame("machine:cloud-a", false);
    assert!(closing_start.animating);
    assert!(closing_start.closing_ghost);
    assert!((closing_start.openness - 1.).abs() < 0.001);

    motion
        .transitions
        .get_mut("machine:cloud-a")
        .unwrap()
        .timeline
        .advance(DISCLOSURE_DURATION / 2);
    let closing_mid = motion.frame("machine:cloud-a", false);
    assert!(closing_mid.closing_ghost);
    assert!((closing_mid.openness - 0.5).abs() < 0.001);
}

#[test]
fn mid_flight_reversal_continues_from_current_openness_without_jumping() {
    let mut motion = SidebarMotion::default();
    motion.sync_with(
        &[("machine:cloud-a", false)],
        false,
        true,
        Timeline::controlled,
    );
    motion.sync_with(
        &[("machine:cloud-a", true)],
        false,
        true,
        Timeline::controlled,
    );
    motion
        .transitions
        .get_mut("machine:cloud-a")
        .unwrap()
        .timeline
        .advance(DISCLOSURE_DURATION / 2);
    let mid = motion.frame("machine:cloud-a", true).openness;
    assert!((mid - 0.5).abs() < 0.001);

    // User clicks again mid-open to close: starts cleanly from 0.5 instead of jumping to 1.0.
    assert!(motion.sync_with(
        &[("machine:cloud-a", false)],
        false,
        true,
        Timeline::controlled
    ));
    let reversed = motion.frame("machine:cloud-a", false);
    assert!(reversed.closing_ghost);
    assert!((reversed.openness - 0.5).abs() < 0.001);
}

#[test]
fn reduced_motion_and_search_suspension_never_animate() {
    let mut motion = SidebarMotion::default();
    motion.sync_with(
        &[("machine:cloud-a", false)],
        false,
        true,
        Timeline::controlled,
    );

    // Search forces everything open while suspended; clearing search does not animate.
    assert!(!motion.sync_with(
        &[("machine:cloud-a", true)],
        true,
        true,
        Timeline::controlled
    ));
    assert!(!motion.sync_with(
        &[("machine:cloud-a", false)],
        false,
        true,
        Timeline::controlled
    ));

    // Reduced motion lands at once.
    assert!(!motion.sync_with(
        &[("machine:cloud-a", true)],
        false,
        false,
        Timeline::controlled
    ));
    let frame = motion.frame("machine:cloud-a", true);
    assert!(!frame.animating);
    assert_eq!(frame.openness, 1.);
}
