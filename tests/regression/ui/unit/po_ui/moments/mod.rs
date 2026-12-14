use super::*;
use core::prelude::v1::test;

const HOLDS: &[f32] = &[4., 4.5, 5.];

fn after(start: Instant, seconds: f32) -> Instant {
    start + Duration::from_secs_f32(seconds)
}

#[test]
fn each_moment_opens_the_next_when_its_dot_is_full_and_the_last_leads_back() {
    let mut carousel = Carousel::new(HOLDS);
    let start = Instant::now();
    carousel.tick(start, false);
    carousel.tick(after(start, 3.9), false);
    assert_eq!(carousel.index(), 0);
    carousel.tick(after(start, 4.05), false);
    assert_eq!((carousel.index(), carousel.fill(false)), (1, 0.));
    carousel.tick(after(start, 8.6), false);
    assert_eq!(carousel.index(), 2);
    carousel.tick(after(start, 13.7), false);
    assert_eq!(carousel.index(), 0);
}

#[test]
fn a_held_moment_does_not_move_on() {
    let mut carousel = Carousel::new(HOLDS);
    let start = Instant::now();
    carousel.tick(start, false);
    carousel.tick(after(start, 2.), false);
    // Pointing at the moments holds the dot where it is, however long.
    carousel.tick(after(start, 30.), true);
    assert_eq!(carousel.index(), 0);
    assert!((carousel.fill(false) - 0.5).abs() < 0.01);
    carousel.tick(after(start, 31.), false);
    assert!((carousel.fill(false) - 0.75).abs() < 0.01);
}

#[test]
fn opening_a_moment_fades_the_open_one_out() {
    let mut carousel = Carousel::new(HOLDS);
    let start = Instant::now();
    carousel.open(2, start);
    let shown = carousel.shown(after(start, 0.1), false);
    assert_eq!(
        shown.iter().map(|(index, ..)| *index).collect::<Vec<_>>(),
        [0, 2]
    );
    // The incoming one waits its lag; the outgoing one is gone after the fade.
    assert!(shown[1].1 < 0.001, "{}", shown[1].1);
    let settled = carousel.shown(after(start, 1.), false);
    assert_eq!((settled.len(), settled[0].0, settled[0].1), (1, 2, 1.));
    // At rest only the open moment shows, every step ended, the dot full.
    assert_eq!(carousel.shown(after(start, 0.1), true), vec![(2, 1., None)]);
    assert_eq!(carousel.fill(true), 1.);
}
