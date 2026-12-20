use super::{ASPECT, Rect, interpolate};

#[test]
fn flight_uses_measured_tile_and_drawer_in_both_directions() {
    let grid = Rect::new(163., 393., 308., 192.5);
    let drawer = Rect::new(1110., 52., 320., 200.);
    for (from, to) in [(grid, drawer), (drawer, grid)] {
        assert_eq!(interpolate(from, to, 0.), from);
        assert_eq!(interpolate(from, to, 1.), to);
        let half = interpolate(from, to, 0.5);
        assert!(half.x > grid.x && half.x < drawer.x);
        assert!(half.y > drawer.y && half.y < grid.y);
        assert!((half.w / half.h - ASPECT).abs() < 0.001);
    }
}
