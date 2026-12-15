use super::*;
use gpui::{point, px, size};

struct Grid;
impl Tracks for Grid {
    fn rows(&self) -> usize {
        4
    }
    fn columns(&self) -> usize {
        3
    }
    fn first_movable(&self) -> usize {
        1
    }
    fn row_span(&self, row: usize) -> (f32, f32) {
        (row as f32 * 10., 10.)
    }
    fn column_span(&self, column: usize) -> (f32, f32) {
        (column as f32 * 100., 100.)
    }
    fn table(&self) -> Bounds<f32> {
        Bounds {
            origin: point(0., 0.),
            size: size(300., 40.),
        }
    }
}

#[test]
fn drops_land_before_the_first_segment_past_the_pointer_midpoint() {
    let segments = [(0., 10.), (10., 10.), (20., 10.)];
    assert_eq!(drop_boundary(&segments, -5.), Some(0));
    assert_eq!(drop_boundary(&segments, 4.9), Some(0));
    assert_eq!(drop_boundary(&segments, 5.), Some(1));
    assert_eq!(drop_boundary(&segments, 26.), Some(3));
    assert_eq!(drop_boundary(&[], 1.), None);
}

#[test]
fn a_drag_moves_past_the_slop_and_targets_the_boundary() {
    let start = point(px(0.), px(0.));
    let mut drag = StructureDrag::new(Axis::Row, 1, start);
    assert!(!drag.track(point(px(3.), px(3.)), (0., 13.), &Grid));
    // Below row 3's midpoint: after the last row.
    assert!(drag.track(point(px(0.), px(30.)), (0., 36.), &Grid));
    assert_eq!((drag.boundary, drag.target(&Grid)), (Some(3), Some(3)));
    assert_eq!(
        drag.operation(
            &Grid,
            Hover {
                row: None,
                column: Some(2)
            }
        ),
        Some((Operation::MoveRowTo(3), 1, 2))
    );
    // Onto its own boundary: no move, no indicator.
    drag.track(point(px(0.), px(12.)), (0., 12.), &Grid);
    assert_eq!(drag.target(&Grid), None);
    assert!(drag.indicator(&Grid, &style()).is_none());
}

fn style() -> EditableTableStyle {
    EditableTableStyle::resolve(
        crate::file_bench::tokens::Tokens::csv(true, crate::typography::Scale::Medium),
        13.,
    )
}

#[test]
fn grip_motion_fades_on_appear_slides_across_tracks_and_respects_reduced_motion() {
    let mut motion = GripMotion::default();
    // First appearance: positioned directly at target (no fly-in), 80ms fade-in.
    assert!(motion.retarget(Some((0, 100.)), false));
    let (pos0, op0) = motion.sample(100., false);
    assert_eq!(pos0, 100.);
    assert!(op0 < 0.25);
    motion.advance(Duration::from_millis(40));
    let (pos_mid, op_mid) = motion.sample(100., false);
    assert_eq!(pos_mid, 100.);
    assert!((0.35..0.75).contains(&op_mid));
    motion.advance(Duration::from_millis(50));
    assert!(!motion.tick(false));
    assert_eq!(motion.sample(100., false), (100., 1.));

    // Cross-track retarget: 160ms slide from 100 to 220, and mid-flight reversal.
    assert!(motion.retarget(Some((1, 220.)), false));
    motion.advance(Duration::from_millis(40));
    let (mid_x, op) = motion.sample(220., false);
    assert_eq!(op, 1.);
    assert!(mid_x > 105. && mid_x < 215., "mid_x={mid_x}");
    // Retarget back to track 0 mid-flight: starts smoothly from `mid_x`, no jump.
    // A jump would land on 100 or 220, tens of pixels away; the real clock
    // between the two samples has moved the grip 2 px on a busy CI runner.
    motion.retarget(Some((0, 100.)), false);
    let (after_reverse, _) = motion.sample(100., false);
    assert!(
        (after_reverse - mid_x).abs() < 12.,
        "{after_reverse} vs {mid_x}"
    );
    motion.advance(Duration::from_millis(170));
    assert!(!motion.tick(false));
    assert_eq!(motion.sample(100., false), (100., 1.));

    // Reduced motion skips both fade and slide immediately.
    let mut still = GripMotion::default();
    still.retarget(Some((0, 50.)), true);
    assert_eq!(still.sample(50., true), (50., 1.));
    still.retarget(Some((2, 300.)), true);
    assert_eq!(still.sample(300., true), (300., 1.));
    assert!(!still.tick(true));
}
