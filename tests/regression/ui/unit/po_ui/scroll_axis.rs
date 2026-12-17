use super::*;
use core::prelude::v1::test;

#[test]
fn vertical_and_sloppy_diagonal_scrolls_never_trigger_horizontal_pan() {
    let latch = ScrollGestureLatch::new();
    let t0 = Instant::now();

    // Pure vertical wheel (both Started and Moved).
    latch.observe_raw(0., -36., false, TouchPhase::Started, t0);
    assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Vertical));
    assert_eq!(
        latch.horizontal_delta_raw(0., -36., false, TouchPhase::Started, t0),
        None
    );

    // Sloppy macOS trackpad vertical swipe carrying accidental 4px horizontal drift.
    let t1 = t0 + Duration::from_millis(16);
    latch.observe_raw(4., -28., false, TouchPhase::Moved, t1);
    assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Vertical));
    assert_eq!(
        latch.horizontal_delta_raw(4., -28., false, TouchPhase::Moved, t1),
        None
    );

    // Tail of vertical momentum entering a wide code block with tiny dx > dy (< 6px):
    // must STAY vertically locked and NEVER drift the code block sideways!
    let t2 = t1 + Duration::from_millis(16);
    latch.observe_raw(2.5, -1.0, false, TouchPhase::Moved, t2);
    assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Vertical));
    assert_eq!(
        latch.horizontal_delta_raw(2.5, -1.0, false, TouchPhase::Moved, t2),
        None
    );

    // TouchPhase::Ended releases the latch cleanly.
    let t3 = t2 + Duration::from_millis(16);
    latch.observe_raw(0., 0., false, TouchPhase::Ended, t3);
    assert_eq!(latch.latched_axis(), None);
}

#[test]
fn intentional_horizontal_pan_and_shift_wheel_scroll_horizontally() {
    let latch = ScrollGestureLatch::new();
    let t0 = Instant::now();

    // Intentional horizontal trackpad swipe (`|dx| > |dy| * 1.25`).
    latch.observe_raw(-24., -4., false, TouchPhase::Started, t0);
    assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Horizontal));
    assert_eq!(
        latch.horizontal_delta_raw(-24., -4., false, TouchPhase::Started, t0),
        Some(-24.)
    );

    // Minor vertical finger wobble mid-horizontal-swipe stays horizontal.
    let t1 = t0 + Duration::from_millis(16);
    latch.observe_raw(-8., 3., false, TouchPhase::Moved, t1);
    assert_eq!(
        latch.horizontal_delta_raw(-8., 3., false, TouchPhase::Moved, t1),
        Some(-8.)
    );

    // Shift + vertical mouse wheel always pans horizontally even right after vertical scroll.
    let t2 = t1 + Duration::from_millis(16);
    latch.observe_raw(0., 0., false, TouchPhase::Ended, t2);
    latch.observe_raw(0., -30., false, TouchPhase::Started, t2);
    assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Vertical));
    assert_eq!(
        latch.horizontal_delta_raw(0., -30., true, TouchPhase::Moved, t2),
        Some(-30.)
    );
}

#[test]
fn deliberate_mid_gesture_pivot_unlocks_horizontal_axis() {
    let latch = ScrollGestureLatch::new();
    let t0 = Instant::now();

    latch.observe_raw(0., -20., false, TouchPhase::Started, t0);
    assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Vertical));

    // Strong deliberate horizontal swipe (>= 6px and >= 1.9x vertical) unlocks.
    let t1 = t0 + Duration::from_millis(20);
    latch.observe_raw(-16., -2., false, TouchPhase::Moved, t1);
    assert_eq!(latch.latched_axis(), Some(ScrollGestureAxis::Horizontal));
    assert_eq!(
        latch.horizontal_delta_raw(-16., -2., false, TouchPhase::Moved, t1),
        Some(-16.)
    );
}

#[test]
fn horizontal_scroll_state_clamps_on_wheel_and_viewport_widening() {
    let state = HorizontalScrollState::new();
    state.set_known_widths(300., 700.);
    assert!(state.overflows());
    assert_eq!(state.max_offset(), 400.);
    assert!(state.scroll_by_wheel(-120.));
    assert_eq!(state.offset_x(), 120.);
    assert!(state.scroll_by_wheel(-999.));
    assert_eq!(state.offset_x(), 400.);
    assert!(!state.scroll_by_wheel(-50.));

    // Widening the pane clamps offset_x cleanly.
    state.set_known_widths(600., 700.);
    assert_eq!(state.max_offset(), 100.);
    assert_eq!(state.offset_x(), 100.);

    // Once content fits completely, overflows becomes false and offset resets to 0.
    state.set_known_widths(800., 700.);
    assert!(!state.overflows());
    assert_eq!(state.offset_x(), 0.);
}
