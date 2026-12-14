use super::*;
use core::prelude::v1::test;

#[test]
fn a_timeline_runs_from_zero_to_one_and_then_finishes() {
    let mut timeline = Timeline::controlled(Duration::from_millis(200));
    assert_eq!(timeline.time(), 0.);
    assert!(!timeline.finished());
    timeline.advance(Duration::from_millis(100));
    assert_eq!(timeline.time(), 0.5);
    assert!(!timeline.finished());
    timeline.advance(Duration::from_millis(150));
    assert_eq!(timeline.time(), 1.);
    assert!(timeline.finished());
}

#[test]
fn a_frame_timeline_starts_at_its_first_frame_and_absorbs_a_late_one() {
    let start = Instant::now();
    let mut timeline = FrameTimeline::new(Duration::from_millis(360));
    // However late the first frame is, it shows the start.
    assert_eq!(timeline.tick(start + Duration::from_millis(400)), 0.);
    // A 300ms hitch advances it by one step only.
    let late = start + Duration::from_millis(700);
    let after = timeline.tick(late);
    assert!((after - 33. / 360.).abs() < 1e-3, "{after}");
    // Frames on time advance by their own interval, to the end.
    let mut now = late;
    while !timeline.finished() {
        now += Duration::from_millis(16);
        timeline.tick(now);
    }
    assert_eq!(timeline.time(), 1.);
}

#[test]
fn css_curves_hold_their_ends_and_shape() {
    for t in [0., 1.] {
        assert!((cubic_bezier(0.2, 0.7, 0.2, 1., t) - t).abs() < 1e-4);
        assert!((ease_in_out(t) - t).abs() < 1e-4);
    }
    assert!((ease_in_out(0.5) - 0.5).abs() < 1e-3);
    // `cubic-bezier(0.2, 0.7, 0.2, 1)` is front-loaded.
    assert!(cubic_bezier(0.2, 0.7, 0.2, 1., 0.25) > 0.6);
}

#[test]
fn disclosure_progress_is_a_symmetric_jerk_limited_trapezoid() {
    assert_eq!(disclosure_progress(0.), 0.);
    assert!((disclosure_progress(1.) - 1.).abs() < 1e-6);
    assert!((disclosure_progress(0.5) - 0.5).abs() < 1e-6);
    for step in 1..50 {
        let t = step as f32 / 50.;
        assert!(
            (disclosure_progress(t) + disclosure_progress(1. - t) - 1.).abs() < 1e-5,
            "symmetric at {t}"
        );
        assert!(
            disclosure_progress(t) > disclosure_progress(t - 0.02),
            "monotonic at {t}"
        );
    }
    assert!(disclosure_progress(0.1) < 0.1);
    let speed = (disclosure_progress(0.55) - disclosure_progress(0.45)) / 0.1;
    assert!((speed - 1. / (1. - DISCLOSURE_RAMP)).abs() < 1e-4);
}
