use super::*;

#[test]
fn deterministic_hash_resolution_and_reroll_match_ts_engine() {
    assert_eq!(hash_livery_str("space:org-1"), 0xf756_71af);
    let spec = resolve_machine_livery("org-1", None, None);
    assert_eq!(spec.seed, hash_livery_str("space:org-1") % 10_000);
    assert_eq!(
        spec.family,
        LiveryFamily::ALL[(hash_livery_str("family:org-1") as usize) % 6]
    );
    assert_eq!(reroll_livery_seed(42), (42 * 48_271 + 7) % 10_000);
    assert_eq!(format_livery_serial(7), "No.0007");
    assert_eq!(format_livery_serial(4821), "No.4821");
}

#[test]
fn explicit_overrides_and_out_of_range_seed_fallback() {
    let explicit = resolve_machine_livery("org-1", Some(LiveryFamily::Crackle), Some(321));
    assert_eq!(explicit.family, LiveryFamily::Crackle);
    assert_eq!(explicit.seed, 321);

    let fallback = resolve_machine_livery("org-1", Some(LiveryFamily::Tartan), Some(99_999));
    assert_eq!(fallback.family, LiveryFamily::Tartan);
    assert_eq!(fallback.seed, hash_livery_str("space:org-1") % 10_000);
}

#[test]
fn rasterizes_all_six_families_at_2x_dpi() {
    let members = vec![
        LiveryStarMember {
            id: "u-1".into(),
            here: true,
            working: true,
        },
        LiveryStarMember {
            id: "u-2".into(),
            here: true,
            working: false,
        },
        LiveryStarMember {
            id: "u-3".into(),
            here: false,
            working: false,
        },
    ];
    let buckets = vec![0.1, 0.4, 0.8, 0.5, 0.2];
    let opt = LiveryPaintOptions {
        members: &members,
        activity_buckets: &buckets,
        preview_mode: false,
    };
    for family in LiveryFamily::ALL {
        let raster = rasterize_livery(LiverySpec { family, seed: 1234 }, 40, &opt);
        // One picture per livery and height, always the canvas width.
        assert_eq!(raster.pixel_width, LIVERY_CANVAS_WIDTH * 2);
        assert_eq!(raster.pixel_height, 80);
        assert_eq!(
            raster.bgra.len(),
            (LIVERY_CANVAS_WIDTH * 2 * 80 * 4) as usize
        );
        assert_eq!(raster.accent, resolve_livery_accent(family, 1234));
        if family == LiveryFamily::Stars {
            assert_eq!(raster.live_stars.len(), 1);
            // The constellation sits in the middle band banners show.
            let (x, _) = raster.live_stars[0];
            assert!((x - LIVERY_CANVAS_WIDTH as f32 / 2.0).abs() <= (40.0 - 12.0) * 3.5);
        }
    }
    // Swatches (<= 28 px tall) show one star, no constellation.
    let swatch = rasterize_livery(
        LiverySpec {
            family: LiveryFamily::Stars,
            seed: 1234,
        },
        26,
        &opt,
    );
    assert!(swatch.live_stars.is_empty());
    assert_eq!(livery_anchor(LiveryFamily::Signal), LiveryAnchor::End);
    assert_eq!(livery_anchor(LiveryFamily::Crackle), LiveryAnchor::Center);

    // Dark/light polarity picks the edge scrim's veil.
    assert!(livery_is_dark(LiveryFamily::Stars, 0));
    assert!(livery_is_dark(LiveryFamily::Signal, 0));
    assert!(!livery_is_dark(LiveryFamily::Topo, 0));
    assert!(!livery_is_dark(LiveryFamily::Crackle, 0));
    assert!(livery_is_dark(LiveryFamily::Camo, 0)); // woodland
    assert!(!livery_is_dark(LiveryFamily::Camo, 3)); // arctic
    let scrim = livery_edge_scrim(LiveryFamily::Camo, 0);
    assert_eq!(scrim.veil, [10, 12, 16]);
    assert_eq!(scrim.stops[0], (0.0, 0.48));
    assert_eq!(scrim.stops[3], (0.52, 0.0));
    assert!((scrim.stops[5].1 - 0.48 * 0.42).abs() < 1e-6);
}

/// The grid finds the same two nearest points as checking every point.
#[test]
fn crackle_grid_matches_checking_every_point() {
    let brute = |pts: &[(f32, f32)], x: f32, y: f32| {
        let (mut d1, mut d2) = (1e9f32, 1e9f32);
        for &(px, py) in pts {
            let (dx, dy) = (px - x, py - y);
            let d = dx * dx + dy * dy;
            if d < d1 {
                d2 = d1;
                d1 = d;
            } else if d < d2 {
                d2 = d;
            }
        }
        d2.sqrt() - d1.sqrt()
    };
    let mut r = Mulberry32::new(99);
    for (w, h, count) in [
        (960.0, 48.0, 66),
        (960.0, 48.0, 419),
        (28.0, 14.0, 10),
        (300.0, 24.0, 4),
    ] {
        let pts: Vec<(f32, f32)> = (0..count)
            .map(|_| (r.next_f64() as f32 * w, r.next_f64() as f32 * h))
            .collect();
        let grid = NearestTwoGrid::new(&pts, w, h);
        for _ in 0..4000 {
            // Warped pixels land up to 3.5 px outside the picture.
            let x = r.next_f64() as f32 * (w + 8.0) - 4.0;
            let y = r.next_f64() as f32 * (h + 8.0) - 4.0;
            assert_eq!(grid.gap(x, y), brute(&pts, x, y), "{w}x{h} at ({x}, {y})");
        }
    }
}
