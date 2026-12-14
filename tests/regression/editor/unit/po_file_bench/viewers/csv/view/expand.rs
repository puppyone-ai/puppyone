use super::{edge_velocity, snap, viewport_rows};

/// `csvTableResizeControl.test.ts` with the product's geometry: outward
/// distance snaps to whole tracks once past a track's midpoint, never
/// shrinks and stops at the remaining budget; added rows are capped by
/// the canvas below the table (columns are not); edge scrolling runs
/// only at the outward edge, at a bounded speed (left to right; the
/// mirrored right-to-left case belongs to `rtl-writing-direction`).
#[test]
fn the_product_corner_geometry_snaps_caps_and_scrolls_outward() {
    assert_eq!((snap(193., 96., 100), snap(63., 31., 100)), (2, 2));
    assert_eq!((snap(47., 96., 100), snap(15., 31., 100)), (0, 0));
    assert_eq!((snap(48., 96., 100), snap(16., 31., 100)), (1, 1));
    assert_eq!((snap(-200., 96., 100), snap(-200., 31., 100)), (0, 0));
    assert_eq!((snap(10_000., 31., 4), snap(10_000., 96., 2)), (4, 2));
    assert_eq!(viewport_rows(670., 193., 31., 100), 15);
    assert_eq!(viewport_rows(600., 197., 31., 100), 13);
    assert_eq!(viewport_rows(600., 197., 31., 5), 5);
    for (x, speed) in [(300., 0.), (476., 300.), (510., 600.), (10_000., 600.)] {
        assert_eq!(edge_velocity(x, 500.), speed, "{x}");
    }
}

#[test]
fn drags_snap_to_whole_tracks_past_their_midpoint() {
    assert_eq!(snap(15., 31., 9), 0);
    assert_eq!(snap(15.5, 31., 9), 1);
    assert_eq!(snap(100., 31., 9), 3);
    assert_eq!(snap(-40., 31., 9), 0);
    assert_eq!(snap(1000., 96., 2), 2);
}

#[test]
fn edge_scrolling_ramps_up_inside_the_trailing_zone() {
    assert_eq!(edge_velocity(900., 1000.), 0.);
    assert_eq!(edge_velocity(976., 1000.), 300.);
    assert_eq!(edge_velocity(1100., 1000.), 600.);
}
