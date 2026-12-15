use super::*;
use core::prelude::v1::test;

fn right_pane() -> Config {
    Config::new(Side::End, 420., 900., 210.)
}

#[test]
fn a_click_on_a_collapsed_edge_does_not_expand() {
    let gesture = Gesture::begin(&right_pane(), (0., 0.), true, 0.);
    assert_eq!(gesture.finish(&right_pane()), None);
}

#[test]
fn collapse_previews_through_release_jitter_and_commits_once() {
    let c = right_pane();
    let mut g = Gesture::begin(&c, (0., 0.), false, 700.);
    g = g.moved_to(&c, (490., 0.));
    assert_eq!(
        (g.phase, g.preview_collapsed, g.preview_width),
        (Phase::CollapsePreview, true, 0.)
    );
    g = g.moved_to(&c, (480., 0.));
    assert_eq!(
        (g.phase, g.preview_collapsed, g.preview_width),
        (Phase::CollapsePreview, true, 0.)
    );
    assert_eq!(
        g.finish(&c),
        Some(Commit::Collapse {
            restore_width: 420.
        })
    );
}

#[test]
fn disarming_needs_a_retreat_beyond_the_hysteresis() {
    let c = right_pane();
    let mut g = Gesture::begin(&c, (0., 0.), false, 700.);
    g = g.moved_to(&c, (490., 0.));
    g = g.moved_to(&c, (450., 0.));
    assert_eq!(
        (g.phase, g.preview_collapsed, g.preview_width),
        (Phase::ExpandPreview, false, 420.)
    );
    assert_eq!(g.finish(&c), Some(Commit::Resize { width: 420. }));
}

#[test]
fn expansion_previews_locally_and_commits_after_enough_travel() {
    let c = right_pane();
    let short = Gesture::begin(&c, (0., 0.), true, 0.).moved_to(&c, (-20., 0.));
    assert!(!short.preview_collapsed);
    assert_eq!(short.finish(&c), None);
    let long = Gesture::begin(&c, (0., 0.), true, 0.).moved_to(&c, (-220., 0.));
    assert_eq!(long.finish(&c), Some(Commit::Expand { width: 420. }));
}

#[test]
fn edge_expansion_hands_off_to_direct_resize() {
    for (side, min, sign) in [(Side::Start, 160., 1.), (Side::End, 320., -1.)] {
        let c = Config::new(side, min, 900., min / 2.);
        let mut g = Gesture::begin(&c, (400., 20.), true, 0.);
        let to = |g: Gesture, width: f32| g.moved_to(&c, (400. + width * sign, 20.));
        g = to(g, 8.);
        assert_eq!((g.phase, g.preview_width), (Phase::ExpandPreview, min));
        // The held gesture follows later moves without re-snapping.
        for width in [min, min + 32., min + 96., min + 48., min] {
            g = to(g, width);
            assert_eq!(
                (g.phase, g.preview_width, g.preview_collapsed),
                (Phase::Resizing, width, false)
            );
        }
        assert_eq!(g.finish(&c), Some(Commit::Expand { width: min }));
        g = to(g, 0.);
        assert_eq!(
            (g.phase, g.preview_collapsed),
            (Phase::CollapsePreview, true)
        );
        assert_eq!(g.finish(&c), None);
    }
}

#[test]
fn both_sides_share_the_collapse_rule() {
    for (side, x) in [(Side::Start, -200.), (Side::End, 200.)] {
        let c = Config::new(side, 240., 900., 120.);
        let g = Gesture::begin(&c, (0., 0.), false, 320.).moved_to(&c, (x, 0.));
        assert_eq!(
            g.finish(&c),
            Some(Commit::Collapse {
                restore_width: 240.
            })
        );
    }
}

#[test]
fn the_explorer_collapses_past_half_its_minimum() {
    // 220 minimum, 110 threshold: the boundary is a 110px pane, and a
    // collapse armed there holds until 134px (24px hysteresis).
    let c = Config::new(Side::Start, 220., 520., 110.);
    let g = Gesture::begin(&c, (320., 0.), false, 320.);
    assert_eq!(g.moved_to(&c, (111., 0.)).phase, Phase::Resizing);
    assert_eq!(g.moved_to(&c, (111., 0.)).preview_width, 220.);
    let armed = g.moved_to(&c, (110., 0.));
    assert!(armed.preview_collapsed);
    assert!(armed.moved_to(&c, (134., 0.)).preview_collapsed);
    assert!(!armed.moved_to(&c, (135., 0.)).preview_collapsed);
}
