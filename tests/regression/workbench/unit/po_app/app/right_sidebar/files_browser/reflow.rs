use super::*;

// Independent reference for the shipped geometry regression cases.
const GRID_PAD_TOP: f32 = 6.;
const GRID_CELL_STEP: f32 = 86.;
const GRID_ROW_HEIGHT: f32 = 85.;

fn approx(a: f32, b: f32) {
    assert!(
        (a - b).abs() < 0.05,
        "expected {a:.3} ≈ {b:.3} (diff {:.4})",
        (a - b).abs()
    );
}

#[test]
fn custom_cell_pitch_matches_animation_and_scroll_anchor() {
    let g = GridGeometry {
        width: 112.,
        pitch: 68.,
    };
    assert_eq!(g.grid_columns(366.), 3);
    assert_eq!(g.slot_pos(4, 3), (116., 68.));
    assert_eq!(
        g.anchored_scroll_top(GRID_PAD_TOP + 68. * 4., 3, 2, 90, 200.),
        GRID_PAD_TOP + 68. * 6.
    );
    let mut animator = GridReflow {
        geometry: g,
        ..Default::default()
    };
    let now = Instant::now();
    animator.sync_columns(3, 0., 0., false, now);
    animator.sync_columns(2, 0., 0., false, now);
    let (dx, dy) = animator.tile_offset(2, now);
    approx(dx, 232.);
    approx(dy, -68.);
}

#[test]
fn responsive_grid_columns_follow_plan_a_fixed_pitch() {
    assert_eq!(GridGeometry::default().grid_columns(560.), 6);
    assert_eq!(GridGeometry::default().grid_columns(420.), 4);
    assert_eq!(GridGeometry::default().grid_columns(320.), 3);
    assert_eq!(GridGeometry::default().grid_columns(120.), 1);
}

#[test]
fn initial_sync_does_not_animate_and_column_change_glides_from_exact_old_slot() {
    let t0 = Instant::now();
    let mut reflow = GridReflow::default();

    // First render at 4 columns: initializes cleanly without animation.
    assert!(!reflow.sync_columns(4, 0.0, 0.0, false, t0));
    assert!(!reflow.is_animating(t0));
    assert_eq!(reflow.tile_offset(4, t0), (0.0, 0.0));

    // Resize to 5 columns: item 4 moves from (0, 85) -> (344, 0).
    assert!(reflow.sync_columns(5, 0.0, 0.0, false, t0));
    assert!(reflow.is_animating(t0));

    // Frame 0 (t = 0): visual pos = new_slot + offset == exact old slot (0, 85)!
    let (dx0, dy0) = reflow.tile_offset(4, t0);
    approx(dx0, -4.0 * GRID_CELL_STEP);
    approx(dy0, GRID_ROW_HEIGHT);

    // Item 0 stays at (0, 0) -> zero offset throughout!
    assert_eq!(reflow.tile_offset(0, t0), (0.0, 0.0));

    // Midpoint (t = 120ms): cubic-bezier(0.2, 0.8, 0.2, 1.0) is front-loaded (> 0.5).
    let t_mid = t0 + Duration::from_millis(120);
    let (dx_mid, dy_mid) = reflow.tile_offset(4, t_mid);
    assert!(
        dx_mid > -0.5 * 4.0 * GRID_CELL_STEP && dx_mid < 0.0,
        "expected fast-out glide past midpoint, got dx={dx_mid}"
    );
    assert!(
        dy_mid > 0.0 && dy_mid < 0.5 * GRID_ROW_HEIGHT,
        "expected fast-out glide past midpoint, got dy={dy_mid}"
    );

    // End (t = 240ms): settles cleanly to (0, 0) and prunes to idle.
    let t_end = t0 + GRID_REFLOW_DURATION;
    assert!(!reflow.is_animating(t_end));
    assert_eq!(reflow.tile_offset(4, t_end), (0.0, 0.0));
    reflow.prune(t_end);
    assert!(reflow.active.is_none());
}

#[test]
fn mid_flight_retargeting_is_subpixel_continuous_across_rapid_drags() {
    let t0 = Instant::now();
    let mut reflow = GridReflow::default();
    reflow.sync_columns(3, 0.0, 0.0, false, t0);

    // 3 -> 4 at t0
    reflow.sync_columns(4, 0.0, 0.0, false, t0);

    // Capture visual positions at t1 = t0 + 90ms right before 4 -> 5 retarget
    let t1 = t0 + Duration::from_millis(90);
    let visual_at = |r: &GridReflow, idx: usize, cols: usize, now: Instant| {
        let (sx, sy) = GridGeometry::default().slot_pos(idx, cols);
        let (dx, dy) = r.tile_offset(idx, now);
        (sx + dx, sy + dy)
    };
    let before_4_to_5: Vec<(f32, f32)> = (0..18).map(|i| visual_at(&reflow, i, 4, t1)).collect();

    // Retarget 4 -> 5 at t1
    assert!(reflow.sync_columns(5, 0.0, 0.0, false, t1));
    for (i, (bx, by)) in before_4_to_5.into_iter().enumerate() {
        let (ax, ay) = visual_at(&reflow, i, 5, t1);
        approx(ax, bx);
        approx(ay, by);
    }

    // Reverse 5 -> 3 at t2 = t1 + 70ms (mid-flight again!)
    let t2 = t1 + Duration::from_millis(70);
    let before_5_to_3: Vec<(f32, f32)> = (0..18).map(|i| visual_at(&reflow, i, 5, t2)).collect();
    assert!(reflow.sync_columns(3, 0.0, 0.0, false, t2));
    for (i, (bx, by)) in before_5_to_3.into_iter().enumerate() {
        let (ax, ay) = visual_at(&reflow, i, 3, t2);
        approx(ax, bx);
        approx(ay, by);
    }

    // Settles back to exact 3-column slots after 240ms.
    let t_done = t2 + GRID_REFLOW_DURATION;
    assert!(!reflow.is_animating(t_done));
    for i in 0..18 {
        assert_eq!(reflow.tile_offset(i, t_done), (0.0, 0.0));
    }
}

#[test]
fn reduce_motion_snaps_immediately_without_gliding() {
    let t0 = Instant::now();
    let mut reflow = GridReflow::default();
    reflow.sync_columns(4, 0.0, 0.0, true, t0);
    assert!(!reflow.sync_columns(5, 0.0, 0.0, true, t0));
    assert!(!reflow.is_animating(t0));
    assert_eq!(reflow.tile_offset(4, t0), (0.0, 0.0));
}

#[test]
fn scroll_anchoring_preserves_top_item_and_zero_visual_jump_when_scrolled() {
    let t0 = Instant::now();
    let mut reflow = GridReflow::default();
    reflow.sync_columns(4, 0.0, 0.0, false, t0);

    // 1,000 items, scrolled to row 100 (+12px sub-row offset) -> anchor item 400.
    let old_scroll = GRID_PAD_TOP + 100.0 * GRID_ROW_HEIGHT + 12.0;
    let new_scroll = GridGeometry::default().anchored_scroll_top(old_scroll, 4, 5, 1000, 600.0);
    // Item 400 moves from row 100 (4 cols) to row 80 (5 cols), preserving +12px!
    approx(new_scroll, GRID_PAD_TOP + 80.0 * GRID_ROW_HEIGHT + 12.0);

    assert!(reflow.sync_columns(5, old_scroll, new_scroll, false, t0));
    // Anchor item 400 stays vertically pinned on screen (`dy == 0`, `dx == 0`)!
    let (dx, dy) = reflow.tile_offset(400, t0);
    approx(dx, 0.0);
    approx(dy, 0.0);

    // Item 404 moved from (row 101, col 0) -> (row 80, col 4): local 1-row glide!
    let (dx4, dy4) = reflow.tile_offset(404, t0);
    approx(dx4, -4.0 * GRID_CELL_STEP);
    approx(dy4, GRID_ROW_HEIGHT);

    // Staying at top stays pinned at 0.0.
    assert_eq!(
        GridGeometry::default().anchored_scroll_top(0.0, 4, 5, 1000, 600.0),
        0.0
    );
}

#[test]
fn narrowing_reports_exiting_bottom_tiles_so_viewport_edges_never_pop() {
    let t0 = Instant::now();
    let mut reflow = GridReflow::default();
    reflow.sync_columns(5, 0.0, 0.0, false, t0);
    // Narrow 5 -> 4 on a 600px viewport (~7 rows visible: items 0..28 rendered).
    reflow.sync_columns(4, 0.0, 0.0, false, t0);

    // Items 28..34 were on rows 5..6 at 5 cols, now belong to rows 7..8 (offscreen).
    // At t0 they are still visually inside the viewport and must be reported!
    let exiting = reflow.exiting_tiles(0..28, 100, 600.0, 0.0, t0);
    let exiting_ids: Vec<usize> = exiting.iter().map(|(idx, _, _)| *idx).collect();
    assert!(
        exiting_ids.contains(&28) && exiting_ids.contains(&34),
        "expected items 28..34 gliding out bottom, got {exiting_ids:?}"
    );
    // Item 28 starts at its exact 5-col slot: (col 3, row 5) = (258, 425).
    let &(_, x28, y28) = exiting.iter().find(|(i, _, _)| *i == 28).unwrap();
    approx(x28, 3.0 * GRID_CELL_STEP);
    approx(y28, 5.0 * GRID_ROW_HEIGHT);

    // After 240ms, animation is complete and exiting list is empty.
    assert!(
        reflow
            .exiting_tiles(0..28, 100, 600.0, 0.0, t0 + GRID_REFLOW_DURATION)
            .is_empty()
    );
}
