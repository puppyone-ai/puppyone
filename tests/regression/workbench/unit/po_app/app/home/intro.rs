use super::*;
use core::prelude::v1::test;

#[test]
fn the_aperture_breathes_then_opens_past_the_corners() {
    let near = |a: f32, b: f32| (a - b).abs() < 0.05;
    let (w, h) = (1280., 800.);
    // Breathing: the keyframe radii at their offsets.
    assert!(near(frame(0., w, h).radius, 7.));
    assert!(near(frame(0.23 * 420., w, h).radius, 10.));
    assert!(near(frame(0.48 * 420., w, h).radius, 7.));
    assert!(near(frame(0.72 * 420., w, h).radius, 10.5));
    assert!(near(frame(419.9, w, h).radius, 7.));
    let mid = frame(0.115 * 420., w, h).radius;
    assert!(mid > 7.5 && mid < 9.5, "{mid}");
    // Revealing: 75vmax at the end, beyond the half-diagonal.
    assert!(frame(700., w, h).radius > 300.);
    let open = frame(980., w, h).radius;
    assert!(near(open, 960.) && open > (w * w + h * h).sqrt() / 2.);
    assert!(near(frame(1100., w, h).radius, 960.));
    // The column waits for the breath and the lag, then fades in.
    assert_eq!(frame(500., w, h).content, 0.);
    let fading = frame(600., w, h).content;
    assert!(fading > 0.3 && fading < 1., "{fading}");
    assert!(near(frame(920., w, h).content, 1.));
    assert_eq!(TOTAL, Duration::from_millis(1100));
}
