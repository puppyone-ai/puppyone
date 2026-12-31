use super::OverviewGridMetrics;
use po_theme::visuals::Visuals;

#[test]
fn overview_grid_columns_and_card_widths_are_monotonic_across_all_widths() {
    let base = Visuals::for_mode(false);
    let mut tight = base.clone();
    tight.sidebar.overview_min_width = 180.;
    tight.sidebar.overview_max_width = 320.;
    tight.sidebar.overview_inset = 16.;
    tight.sidebar.overview_gap = 12.;

    let mut wide = base.clone();
    wide.sidebar.overview_min_width = 320.;
    wide.sidebar.overview_max_width = 480.;
    wide.sidebar.overview_inset = 60.;
    wide.sidebar.overview_gap = 40.;

    for v in [&base, &tight, &wide] {
        for in_end in [false, true] {
            for count in [1usize, 2, 3, 4, 6, 12] {
                let mut prev =
                    OverviewGridMetrics::resolve(200., count, in_end, false, v.sidebar, v.spacing);
                for w in 201..=2200 {
                    let cur = OverviewGridMetrics::resolve(
                        w as f32, count, in_end, false, v.sidebar, v.spacing,
                    );
                    assert!(
                        cur.cols >= prev.cols,
                        "column count regressed at w={w} (in_end={in_end}, count={count}): {} -> {}",
                        prev.cols,
                        cur.cols
                    );
                    if cur.cols == prev.cols {
                        assert!(
                            cur.card_width + 1e-3 >= prev.card_width,
                            "card width shrank within same column count at w={w}: {} -> {}",
                            prev.card_width,
                            cur.card_width
                        );
                    }
                    assert!((cur.inset - prev.inset).abs() <= 0.2);
                    assert!((cur.gap - prev.gap).abs() <= 0.2);
                    prev = cur;
                }
            }
        }
    }
}

#[test]
fn overview_grid_converges_to_full_canvas_metrics_and_respects_stack_mode() {
    let v = Visuals::for_mode(false);
    let full = OverviewGridMetrics::resolve(960., 6, true, false, v.sidebar, v.spacing);
    assert_eq!(full.inset, v.sidebar.overview_inset);
    assert_eq!(full.gap, v.sidebar.overview_gap);
    assert_eq!(full.row_gap, v.spacing.outer);
    assert_eq!(full.cols, 3);

    // The old 720px threshold must never drop from 3 columns back to 2.
    let before = OverviewGridMetrics::resolve(719., 6, true, false, v.sidebar, v.spacing);
    let at = OverviewGridMetrics::resolve(720., 6, true, false, v.sidebar, v.spacing);
    assert!(at.cols >= before.cols);
    assert_eq!((before.cols, at.cols), (2, 2));

    let stacked = OverviewGridMetrics::resolve(1200., 6, true, true, v.sidebar, v.spacing);
    assert_eq!(stacked.cols, 1);
    assert!(stacked.card_width > v.sidebar.overview_max_width);
}

#[test]
fn custom_grid_bounds_validate_before_rendering_and_narrow_cards_are_safe() {
    for dark in [false, true] {
        let mut v = Visuals::for_mode(dark);
        for (min, max) in [(0., 368.), (240., 120.), (1., 0.), (f32::NAN, 240.)] {
            v.sidebar.overview_min_width = min;
            v.sidebar.overview_max_width = max;
            assert!(v.validate().is_err(), "accepted {min}..{max}");
        }
        for min in [1., 144., 159., 160., 240., 1024.] {
            v.sidebar.overview_min_width = min;
            v.sidebar.overview_max_width = min;
            v.validate().unwrap();
            for stack in [false, true] {
                for width in [0., 1., 144., 460., 543., 544., 960., 1920.] {
                    let grid =
                        OverviewGridMetrics::resolve(width, 4, true, stack, v.sidebar, v.spacing);
                    assert!((1..=4).contains(&grid.cols));
                    assert!(grid.card_width.is_finite() && grid.card_width >= 1.);
                    if stack {
                        assert_eq!(grid.cols, 1);
                    }
                }
            }
        }
    }
}

#[test]
fn custom_grid_spacing_cannot_reverse_a_growing_window() {
    let mut v = Visuals::for_mode(false);
    for (min, gap, inset) in [
        (240., 50., 220.),
        (144., 400., 250.),
        (1., 1024., 1024.),
        (159., 0., 0.),
    ] {
        v.sidebar.overview_min_width = min;
        v.sidebar.overview_gap = gap;
        v.sidebar.overview_inset = inset;
        v.validate().unwrap();
        for (count, stack) in [(0, false), (6, false), (42, false), (6, true)] {
            let grid =
                |w| OverviewGridMetrics::resolve(w, count, false, stack, v.sidebar, v.spacing);
            let mut last = grid(100.);
            for width in 101..=5000 {
                let next = grid(width as f32);
                assert!(next.cols >= last.cols, "{width}: {last:?} -> {next:?}");
                if next.cols == last.cols {
                    assert!(
                        next.card_width + 1e-3 >= last.card_width,
                        "{width}: {last:?} -> {next:?}"
                    );
                }
                last = next;
            }
        }
    }
}

#[test]
fn only_states_that_end_by_themselves_turn() {
    use po_client::application::computers::cloud::Presence;
    for state in [
        "ade.overview.glass.connecting",
        "ade.overview.glass.starting",
        "ade.newMachine.creatingBadge",
        Presence::Starting.label_key(),
        Presence::Connecting.label_key(),
        Presence::Creating.label_key(),
    ] {
        assert!(super::under_way(state), "{state}");
    }
    for state in [
        "ade.overview.glass.asleep",
        "ade.overview.glass.off",
        "ade.overview.glass.none",
        "hosts.paths.offline",
        Presence::Offline.label_key(),
        Presence::Failed.label_key(),
    ] {
        assert!(!super::under_way(state), "{state}");
    }
}
