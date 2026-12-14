use super::{
    geometry::{
        EDGE_SCROLL_MAX_STEP, EDGE_SCROLL_ZONE, compute_edge_scroll_delta, pick_drop_boundary,
    },
    *,
};
use crate::file_bench::viewers::markdown::core::{
    commands::block_move, syntax::block_boundaries::BlockBoundaries,
};
use core::prelude::v1::test;
use std::rc::Rc;

fn test_addon(live: bool) -> BlockDragAddon {
    BlockDragAddon::new(Rc::new(move |doc, rev| {
        let mut top_blocks = Vec::new();
        let mut start = 0usize;
        for line in 0..doc.line_count() {
            let r = doc.line_range(line);
            if doc.line_cow(line).trim().is_empty() {
                if start < r.start {
                    top_blocks.push(start..r.start.saturating_sub(1));
                }
                start = r.end + 1;
            }
        }
        if start < doc.len() {
            top_blocks.push(
                start
                    ..doc
                        .len()
                        .saturating_sub(usize::from(doc.line_cow(doc.line_count() - 1).is_empty())),
            );
        }
        BlockBoundaries {
            revision: rev,
            live,
            top_blocks,
            lists: Vec::new(),
            items: Vec::new(),
        }
    }))
}

#[test]
fn escape_and_blur_cancel_active_drag() {
    block_move::set_enabled(true);
    let state = EditorState::new("alpha\n\nbeta\n");
    let mut addon = test_addon(true);
    assert!(addon.begin_drag_for_tests(&state.doc, state.revision, 0, 2));
    assert!(addon.is_dragging());
    assert!(addon.on_escape(&state));
    assert!(!addon.is_dragging());
    assert!(!addon.on_escape(&state));

    assert!(addon.begin_drag_for_tests(&state.doc, state.revision, 0, 2));
    assert!(addon.on_blur(&state));
    assert!(!addon.is_dragging());
    block_move::set_enabled(false);
}

#[test]
fn edge_autoscroll_computes_signed_deltas_near_top_and_bottom() {
    assert!(compute_edge_scroll_delta(8., 0., 400.) < 0.);
    assert_eq!(compute_edge_scroll_delta(200., 0., 400.), 0.);
    assert!(compute_edge_scroll_delta(392., 0., 400.) > 0.);
}

#[test]
fn block_drag_geometry_splits_midpoints_clamps_binary_searches_and_edge_scrolls() {
    let blocks = [(0., 100.), (120., 140.), (160., 400.)];
    let pick = |y: f32| pick_drop_boundary(blocks.len(), y, |i| Some(blocks[i]));
    // Splits each block at its midpoint.
    assert_eq!(pick(49.), 0);
    assert_eq!(pick(50.), 1);
    assert_eq!(pick(129.), 1);
    assert_eq!(pick(130.), 2);
    assert_eq!(pick(279.), 2);
    assert_eq!(pick(280.), 3);
    // Clamps outside the group.
    assert_eq!(pick(-500.), 0);
    assert_eq!(pick(9000.), 3);
    // Reads only logarithmically many blocks for 100,000 blocks.
    let mut reads = 0usize;
    let boundary = pick_drop_boundary(100_000, 5_000_000., |i| {
        reads += 1;
        let top = (i as f32) * 100.;
        Some((top, top + 50.))
    });
    assert_eq!(boundary, 50_000);
    assert!(reads <= 18, "reads={reads}");
    // Edge scroll rests outside zones, ramps inside zones, and caps past edges.
    assert_eq!(compute_edge_scroll_delta(300., 0., 600.), 0.);
    assert_eq!(compute_edge_scroll_delta(EDGE_SCROLL_ZONE, 0., 600.), 0.);
    assert_eq!(
        compute_edge_scroll_delta(600. - EDGE_SCROLL_ZONE, 0., 600.),
        0.
    );
    assert_eq!(
        compute_edge_scroll_delta(EDGE_SCROLL_ZONE / 2., 0., 600.),
        -EDGE_SCROLL_MAX_STEP / 2.
    );
    assert_eq!(
        compute_edge_scroll_delta(600. - EDGE_SCROLL_ZONE / 2., 0., 600.),
        EDGE_SCROLL_MAX_STEP / 2.
    );
    assert_eq!(
        compute_edge_scroll_delta(-200., 0., 600.),
        -EDGE_SCROLL_MAX_STEP
    );
    assert_eq!(
        compute_edge_scroll_delta(900., 0., 600.),
        EDGE_SCROLL_MAX_STEP
    );
}
