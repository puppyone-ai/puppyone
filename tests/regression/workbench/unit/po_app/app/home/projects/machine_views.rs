use super::*;
use core::prelude::v1::test;

fn px_delta(x: f32, y: f32) -> ScrollDelta {
    ScrollDelta::Pixels(point(px(x), px(y)))
}

#[test]
fn one_swipe_with_long_macos_momentum_switches_at_most_once() {
    let mut g = SpaceSwipeGesture::default();
    let now = Instant::now();
    // Fingers touch trackpad.
    assert_eq!(
        g.on_wheel(TouchPhase::Started, px_delta(0., 0.), now).0,
        None
    );
    // Active swipe crosses threshold (-84px -> next space).
    assert_eq!(
        g.on_wheel(TouchPhase::Moved, px_delta(-40., 0.), now).0,
        None
    );
    assert!(g.preview_offset() < 0., "shows follow-finger preview");
    assert_eq!(
        g.on_wheel(TouchPhase::Moved, px_delta(-50., 0.), now).0,
        Some(1)
    );
    assert_eq!(g.preview_offset(), 0.);
    // Continued finger drag during the same touch never commits a second space.
    assert_eq!(
        g.on_wheel(TouchPhase::Moved, px_delta(-120., 0.), now).0,
        None
    );
    // Fingers lift.
    assert_eq!(g.on_wheel(TouchPhase::Ended, px_delta(0., 0.), now).0, None);
    // Long macOS momentum tail arrives as TouchPhase::Moved -> strictly ignored!
    for _ in 0..10 {
        assert_eq!(
            g.on_wheel(
                TouchPhase::Moved,
                px_delta(-60., 0.),
                now + Duration::from_secs(1)
            )
            .0,
            None
        );
    }
    // Only a brand-new finger touch can switch again.
    assert_eq!(
        g.on_wheel(
            TouchPhase::Started,
            px_delta(0., 0.),
            now + Duration::from_secs(2)
        )
        .0,
        None
    );
    assert_eq!(
        g.on_wheel(
            TouchPhase::Moved,
            px_delta(90., 0.),
            now + Duration::from_secs(2)
        )
        .0,
        Some(-1)
    );
}

#[test]
fn small_nudge_or_vertical_scroll_never_switches_spaces() {
    let mut g = SpaceSwipeGesture::default();
    let now = Instant::now();
    // Small accidental nudge (< 84px) snaps back on Ended without switching.
    g.on_wheel(TouchPhase::Started, px_delta(0., 0.), now);
    assert_eq!(
        g.on_wheel(TouchPhase::Moved, px_delta(-35., 0.), now).0,
        None
    );
    assert_eq!(
        g.on_wheel(TouchPhase::Ended, px_delta(0., 0.), now),
        (None, true)
    );
    assert_eq!(g.preview_offset(), 0.);

    // Diagonal/vertical scroll locks vertical for the whole touch.
    g.on_wheel(TouchPhase::Started, px_delta(0., 0.), now);
    assert_eq!(
        g.on_wheel(TouchPhase::Moved, px_delta(-12., -20.), now).0,
        None
    );
    assert_eq!(
        g.on_wheel(TouchPhase::Moved, px_delta(-120., 0.), now).0,
        None
    );
}
