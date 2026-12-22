use super::*;
use core::prelude::v1::test;

#[test]
fn sign_in_cables_and_ramps_match_design_spec() {
    for cable in DEVICES_CABLES.iter().chain(TEAM_CABLES.iter()) {
        assert!(cable.stroke.length() > 50.);
        let (_, start) = cable.stroke.at(0.);
        let (_, end) = cable.stroke.at(cable.stroke.length());
        assert_eq!(start, cable.stroke.points[0]);
        assert_eq!(end, *cable.stroke.points.last().unwrap());
    }
    assert_eq!(draw_progress(None, 0.4), 1.);
    assert_eq!(draw_progress(Some(0.2), 0.4), 0.);
    assert_eq!(draw_progress(Some(2.0), 0.4), 1.);
    assert!(draw_progress(Some(1.1), 0.4) > 0.4);

    assert_eq!(fade_opacity(None, 1.0), 1.);
    assert_eq!(fade_opacity(Some(0.5), 1.0), 0.);
    assert_eq!(fade_opacity(Some(2.0), 1.0), 1.);

    for i in 0..4 {
        assert_eq!(chip_hop(None, i), 0.);
        for step in 0..20 {
            let y = chip_hop(Some(step as f32 * 0.25), i);
            assert!((-3.001..=0.001).contains(&y), "hop out of bounds: {y}");
        }
    }
}

#[test]
fn control_scene_synchronizes_keyframes_clicks_and_rest_state() {
    let rest = control_state(None);
    assert_eq!((rest.u, rest.v), (0.70, 0.56));
    assert!(rest.ripple.is_none());
    assert!(rest.flash > 0.);

    // Start of leg 0 sits on keyframe 0 with no click yet.
    let s0 = control_state(Some(0.));
    assert!((s0.u - 0.30).abs() < 1e-4 && (s0.v - 0.32).abs() < 1e-4);
    assert!(s0.ripple.is_none());

    // Just after landing on keyframe 1 (which clicks), ripple and window flash fire.
    let s1 = control_state(Some(CONTROL_LEG_SECS + 0.05));
    let (ru, rv, age) = s1.ripple.expect("click ripple after landing on keyframe 1");
    assert_eq!((ru, rv), (0.70, 0.56));
    assert!((0.0..0.2).contains(&age));
    assert!(s1.flash > 0.8);

    // After the 0.7s decay window, both ripple and flash clear.
    let s1_late = control_state(Some(CONTROL_LEG_SECS + 0.75));
    assert!(s1_late.ripple.is_none());
    assert_eq!(s1_late.flash, 0.);
}
