use super::*;
use core::prelude::v1::test;

#[test]
fn closing_moves_the_frame_from_what_was_shown() {
    let mut motion = PaneMotion::default();
    let now = Instant::now();
    let settled = motion.frame((true, false), (320., 0.), true, now);
    assert_eq!(settled.shown, (320., 0.));
    assert!(!motion.running(), "the first frame settles");
    // The first frame of the close still shows the open pane.
    let first = motion.frame((false, false), (0., 0.), true, now);
    assert_eq!(first.shown, (320., 0.));
    assert_eq!(first.from, Some((320., 0.)));
    assert!(motion.running());
    let mid = motion.frame((false, false), (0., 0.), true, now + DURATION / 2);
    assert!(mid.shown.0 > 0. && mid.shown.0 < 320.);
    motion.advance(DURATION);
    let last = motion.frame((false, false), (0., 0.), true, now + DURATION);
    assert_eq!(last.shown, (0., 0.));
    assert!(!motion.running());
}

#[test]
fn a_toggle_mid_motion_reverses_from_the_screen() {
    let mut motion = PaneMotion::default();
    let now = Instant::now();
    motion.frame((true, false), (320., 0.), true, now);
    motion.frame((false, false), (0., 0.), true, now);
    let mid = motion.frame((false, false), (0., 0.), true, now + DURATION / 2);
    let back = motion.frame((true, false), (320., 0.), true, now + DURATION / 2);
    assert_eq!(back.from, Some(mid.shown));
    assert_eq!(back.shown, mid.shown);
}

#[test]
fn resizes_and_reduced_motion_do_not_animate() {
    let mut motion = PaneMotion::default();
    let now = Instant::now();
    motion.frame((true, false), (320., 0.), true, now);
    assert_eq!(
        motion.frame((true, false), (280., 0.), true, now).shown,
        (280., 0.)
    );
    let closed = motion.frame((false, false), (0., 0.), false, now);
    assert_eq!(closed.shown, (0., 0.));
    assert_eq!(closed.phases, (PanePhase::Closed, PanePhase::Closed));
    assert!(!motion.running());
}

#[test]
fn pane_phase_tracks_full_open_close_and_mid_motion_reversals() {
    let mut motion = PaneMotion::default();
    let now = Instant::now();
    // Cold start settles immediately.
    let cold = motion.frame((true, false), (320., 0.), true, now);
    assert_eq!(cold.phases, (PanePhase::Open, PanePhase::Closed));
    assert!(cold.phases.1.is_settled_closed());

    // Frame 0 of opening right pane immediately enters Opening(0.0) even
    // while shown width is still 0px, so collapsed triggers hide on frame 0.
    let open_start = motion.frame((true, true), (320., 420.), true, now);
    assert_eq!(open_start.shown.1, 0.);
    assert_eq!(open_start.phases.1, PanePhase::Opening(0.));
    assert!(open_start.phases.1.is_committed_open());
    assert!(!open_start.phases.1.is_settled_closed());
    assert!(open_start.phases.1.is_animating());

    // Mid-open: Opening(t) with 0 < t < 1.
    let open_mid = motion.frame((true, true), (320., 420.), true, now + DURATION / 2);
    assert!(matches!(open_mid.phases.1, PanePhase::Opening(p) if p > 0. && p < 1.));

    // Settled open.
    motion.advance(DURATION);
    let open_end = motion.frame((true, true), (320., 420.), true, now + DURATION);
    assert_eq!(open_end.phases.1, PanePhase::Open);
    assert!(!open_end.phases.1.is_animating());

    // Frame 0 of closing right pane enters Closing(0.0) while full width stays visible.
    let close_start = motion.frame((true, false), (320., 0.), true, now + DURATION);
    assert_eq!(close_start.shown.1, 420.);
    assert_eq!(close_start.phases.1, PanePhase::Closing(0.));
    assert!(close_start.phases.1.is_closing());
    assert!(!close_start.phases.1.is_settled_closed());

    // Mid-close: still Closing(t).
    let close_mid = motion.frame(
        (true, false),
        (320., 0.),
        true,
        now + DURATION + DURATION / 2,
    );
    assert!(matches!(close_mid.phases.1, PanePhase::Closing(p) if p > 0. && p < 1.));

    // Mid-close reversal back to open flips immediately to Opening.
    let reversed = motion.frame(
        (true, true),
        (320., 420.),
        true,
        now + DURATION + DURATION / 2,
    );
    assert!(matches!(reversed.phases.1, PanePhase::Opening(_)));
    assert!(!reversed.phases.1.is_closing());

    // Reduced motion skips transitional phases cleanly.
    let reduced = motion.frame((true, false), (320., 0.), false, now + DURATION * 2);
    assert_eq!(reduced.phases.1, PanePhase::Closed);
}
