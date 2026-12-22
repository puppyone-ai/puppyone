use super::*;
use core::prelude::v1::test;

// Measurements from the reference SVG at native size (CSS pixels).
#[test]
fn wired_samples_match_the_design_timeline() {
    for (cable, len) in CABLES
        .iter()
        .zip([263.709, 374.721, 172.245, 269.063, 270.731])
    {
        assert!((cable.length() - len).abs() < 0.02);
    }
    for (device, offset) in DEVICES.iter().zip([0.008324, 0.085178, 0.252133, 0.648395]) {
        assert!((1. - draw(1.6, device.delay, 1.8) - offset).abs() < 0.001);
    }
    for (i, y) in [-0.038, -0.971, -3.039].into_iter().enumerate() {
        assert!((lift(3.1, i) - y).abs() < 0.002);
    }
    // Chrome and the native path flattener measure arc length differently.
    // Keep every pulse within a third of one design pixel.
    for (point, pulse) in [
        [603.210, 219.669],
        [409.931, 317.759],
        [700.854, 333.880],
        [704.289, 448.682],
        [456.921, 587.454],
        [346.646, 500.693],
        [314.472, 514.461],
        [330.280, 569.257],
    ]
    .into_iter()
    .zip(PULSES.iter())
    {
        let [x, y] = pulse.position(6.);
        assert!(
            (x - point[0]).hypot(y - point[1]) < 0.33,
            "{x}, {y} != {point:?}"
        );
    }
}

#[test]
fn board_fits_the_pane_without_stretching_or_clipping() {
    let full = Fit::new(960., 848.);
    assert_eq!(full.scale, 1.);
    assert_eq!(full.offset, [0., 0.]);
    for (w, h) in [(480., 424.), (978., 356.), (365., 670.), (1411., 1100.)] {
        let fit = Fit::new(w, h);
        assert_eq!(fit.point([480., 424.]), point(px(w / 2.), px(h / 2.)));
        let corner = fit.point([960., 848.]);
        assert!(corner.x <= px(w + 0.001) && corner.y <= px(h + 0.001));
    }
}

#[test]
fn get_started_waits_for_the_last_pulse() {
    for t in [0., 1.6, 3.1, 4.4, 5.19, 5.2] {
        assert_eq!(action_opacity(t), 0.);
    }
    assert!((0.0..1.0).contains(&action_opacity(5.4)));
    assert_eq!(action_opacity(REST), 1.);
}
