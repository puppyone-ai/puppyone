use super::*;
use core::prelude::v1::test;
use std::path::PathBuf;

fn row(path: &str, folder: bool, expanded: bool) -> Row {
    Row {
        path: PathBuf::from(path),
        name: path.rsplit('/').next().unwrap().into(),
        folder,
        expanded,
        depth: path.matches('/').count(),
        display: path.into(),
        extension: None,
        error: None,
        status: false,
    }
}

#[test]
fn the_curve_is_a_symmetric_jerk_limited_trapezoid() {
    assert_eq!(progress(0.), 0.);
    assert!((progress(1.) - 1.).abs() < 1e-6);
    assert!((progress(0.5) - 0.5).abs() < 1e-6);
    for step in 1..50 {
        let t = step as f32 / 50.;
        assert!(
            (progress(t) + progress(1. - t) - 1.).abs() < 1e-5,
            "symmetric at {t}"
        );
        assert!(progress(t) > progress(t - 0.02), "monotonic at {t}");
    }
    // A smooth start: slower than linear early, constant speed mid-way.
    assert!(progress(0.1) < 0.1);
    let speed = (progress(0.55) - progress(0.45)) / 0.1;
    assert!((speed - 1. / (1. - RAMP)).abs() < 1e-4);
}

#[test]
fn opening_a_folder_reveals_its_rows_in_order_and_pushes_the_rest_down() {
    let before = [row("a", true, false), row("b", false, false)];
    let after = [
        row("a", true, true),
        row("a/1", false, false),
        row("a/2", false, false),
        row("b", false, false),
    ];
    let plan = plan(&before, &after, 34.).unwrap();
    assert_eq!(plan.rows[0], None);
    assert_eq!(
        plan.rows[1],
        Some(RowMotion::Enter(Phase {
            start: 0.,
            end: 0.5
        }))
    );
    assert_eq!(
        plan.rows[2],
        Some(RowMotion::Enter(Phase {
            start: 0.5,
            end: 1.
        }))
    );
    // "b" starts two rows higher, where it was.
    assert_eq!(plan.rows[3], Some(RowMotion::Move(-68.)));
    assert_eq!(plan.toggled.get(&0), Some(&true));
    assert!(plan.ghosts.is_empty());
    assert_eq!(plan.list_end_offset, -68.);
}

#[test]
fn closing_a_folder_clips_its_rows_away_last_first() {
    let before = [
        row("a", true, true),
        row("a/1", false, false),
        row("a/2", false, false),
        row("b", false, false),
    ];
    let after = [row("a", true, false), row("b", false, false)];
    let plan = plan(&before, &after, 34.).unwrap();
    assert_eq!(plan.rows[1], Some(RowMotion::Move(68.)));
    assert_eq!(plan.toggled.get(&0), Some(&false));
    let ghosts: Vec<_> = plan.ghosts.iter().map(|g| (g.index, g.phase)).collect();
    assert_eq!(
        ghosts,
        [
            (
                1,
                Phase {
                    start: 0.5,
                    end: 1.
                }
            ),
            (
                2,
                Phase {
                    start: 0.,
                    end: 0.5
                }
            )
        ]
    );
}

#[test]
fn hydration_and_a_different_project_do_not_animate() {
    let rows = [row("a", false, false)];
    assert!(plan(&[], &rows, 34.).is_none());
    assert!(plan(&rows, &[row("z", false, false)], 34.).is_none());
    assert!(plan(&rows, &rows, 34.).is_none());
}

#[test]
fn a_new_revision_starts_a_plan_that_ends_after_its_duration() {
    let mut motion = TreeMotion::default();
    let closed = [row("a", true, false), row("b", false, false)];
    let open = [
        row("a", true, true),
        row("a/1", false, false),
        row("b", false, false),
    ];
    assert!(!motion.sync(7, 1, &closed, 34., true), "hydration");
    assert!(motion.sync_with(7, 2, &open, 34., true, || Timeline::controlled(DURATION)));
    // Exact frames on this instance's clock do not depend on CPU load.
    assert!((motion.row(2).offset + 34.).abs() < 0.01);
    assert!(motion.row(1).reveal.unwrap() < 0.001);
    assert!(motion.disclosure(0).unwrap() < 0.001);
    motion.running.as_mut().unwrap().1.advance(DURATION / 2);
    assert!((motion.row(2).offset + 17.).abs() < 0.001);
    assert!((motion.row(1).reveal.unwrap() - 0.5).abs() < 0.001);
    assert!((motion.disclosure(0).unwrap() - 0.5).abs() < 0.001);
    assert!(motion.sync(7, 2, &open, 34., true));
    motion.running.as_mut().unwrap().1.advance(DURATION / 2);
    assert!(!motion.sync(7, 2, &open, 34., true));
    assert_eq!(motion.row(2), RowFrame::default());
    // Reduced motion commits without a plan.
    assert!(!motion.sync(7, 3, &closed, 34., false));
    // A replaced tree (another project) is not a disclosure.
    assert!(!motion.sync(8, 4, &open, 34., true));
}
