use super::*;
use core::prelude::v1::test;

#[test]
fn keyframe_poses_match_v1_2_3_specification() {
    let rest = TilePose::from_weights(0.0, 0.0, 0.0, 0.0);
    assert_eq!(rest, TilePose::REST);
    assert!((rest.label_opacity() - 0.78).abs() < 1e-5);

    let hover = TilePose::from_weights(1.0, 0.0, 0.0, 0.0);
    assert_eq!(hover.obj_dy, -2.0);
    assert_eq!(hover.obj_scale, 1.0);
    assert_eq!(hover.sh_sx, 1.15);
    assert_eq!(hover.sh_sy, 1.30);
    assert_eq!(hover.sh_opacity, 0.60);
    assert_eq!(hover.flap_sy, 0.88);
    assert_eq!(hover.papers_dy, -1.5);
    assert_eq!(hover.curl_scale, 1.0);
    assert_eq!(hover.straight_t, 1.0);
    assert_eq!(hover.lid_dy, -1.5);
    assert_eq!(hover.lid_deg, -8.0);
    assert_eq!(hover.cap_dy, -3.0);
    assert_eq!(hover.pup_deg, -12.0);
    assert_eq!(hover.pup_scale, 1.0);
    assert!((hover.label_opacity() - 1.0).abs() < 1e-5);

    let press = TilePose::from_weights(1.0, 1.0, 0.0, 0.0);
    assert_eq!(press.obj_dy, 0.0);
    assert_eq!(press.obj_scale, 1.0);
    assert_eq!(press.sh_sx, 1.0);
    assert_eq!(press.sh_sy, 1.0);
    assert_eq!(press.sh_opacity, 1.0);
    // Crack stays open while pressed.
    assert_eq!(press.flap_sy, 0.88);
    assert_eq!(press.curl_scale, 1.0);

    let open = TilePose::from_weights(1.0, 0.0, 1.0, 0.0);
    assert_eq!(open.obj_dy, -2.0);
    assert_eq!(open.obj_scale, 1.0);
    assert_eq!(open.pup_scale, 1.0);
}

#[test]
fn motion_map_animates_on_hover_settles_to_zero_cost_and_stops_media_spin_on_leave() {
    let mut map = TileMotionMap::default();
    let t0 = Instant::now();
    let md = Path::new("notes.md");
    let mp3 = Path::new("interview.mp3");

    map.set_hover(md, true, None, t0);
    assert!(map.is_animating(t0 + Duration::from_millis(60)));
    let mid = map.pose(md, t0 + Duration::from_millis(90));
    assert!(mid.obj_dy < -1.0 && mid.curl_scale > 0.5);

    // Non-spinning tile stops requesting frames once 180ms hover completes.
    let t_settled = t0 + Duration::from_millis(200);
    assert!(!map.is_animating(t_settled));
    assert_eq!(map.pose(md, t_settled).obj_dy, -2.0);

    // Hovering an audio cassette keeps spinning until pointer leaves.
    map.set_hover(mp3, true, Some(1.6), t_settled);
    let t_spin = t_settled + Duration::from_millis(800);
    assert!(map.is_animating(t_spin));
    assert!((map.pose(mp3, t_spin).spin_turns - 0.5).abs() < 1e-3);

    // Leaving stops spin immediately and prunes both entries after 140ms.
    map.set_hover(md, false, None, t_spin);
    map.set_hover(mp3, false, Some(1.6), t_spin);
    assert_eq!(map.pose(mp3, t_spin).spin_turns, 0.0);
    let t_done = t_spin + Duration::from_millis(200);
    map.prune(t_done);
    assert!(!map.is_animating(t_done));
    assert_eq!(map.len(), 0);
}
