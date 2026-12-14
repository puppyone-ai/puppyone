use super::*;
use core::prelude::v1::test;

#[test]
fn a_step_loop_redraws_exactly_when_its_step_changes() {
    let blink = Loop::steps(Duration::from_millis(1000), 2);
    assert_eq!(
        blink.next_change(Duration::ZERO),
        Duration::from_millis(500)
    );
    assert_eq!(
        blink.next_change(Duration::from_millis(1200)),
        Duration::from_millis(300)
    );
    assert_eq!(blink.phase(Duration::from_millis(1250)), 0.25);
}

#[test]
fn smooth_loops_redraw_at_their_pace() {
    let ring = Loop::turn(Duration::from_millis(900));
    let pulse = Loop::breathe(Duration::from_millis(2000));
    assert!(ring.next_change(Duration::ZERO) < Duration::from_millis(17));
    assert!(pulse.next_change(Duration::ZERO) > Duration::from_millis(33));
}
