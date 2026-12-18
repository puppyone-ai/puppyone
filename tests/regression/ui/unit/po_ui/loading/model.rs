use super::*;
#[test]
fn rounded_keyframes_and_reduced_motion_keep_the_product_figures() {
    let relay = |t| mark_shapes(LoaderSize::Sm, Layout::Inline, t, false);
    assert!((relay(0.36)[3].shape.width - 11.).abs() < 1e-8);
    assert!((relay(0.63)[3].shape.x - 7.).abs() < 1e-8);
    assert!((relay(1.5)[3].shape.x - 14.).abs() < 1e-8);
    assert!((relay(3.)[3].shape.x).abs() < 1e-8);
    let gather = mark_shapes(LoaderSize::Md, Layout::Area, 0.9, false);
    assert_eq!(gather[0].shape.x, gather[2].shape.x);
    let still = mark_shapes(LoaderSize::Md, Layout::Area, 0.9, true);
    assert!(still[0].shape.x < still[1].shape.x && still[1].shape.x < still[2].shape.x);
    assert_eq!(still[0].opacity, 1.);

    let bounce_rest = mark_shapes(LoaderSize::Xs, Layout::Bounce, 0., true);
    assert_eq!(bounce_rest.len(), 3);
    assert!((bounce_rest[0].shape.y - bounce_rest[2].shape.y).abs() < 1e-8);
    let bounce_peak = mark_shapes(LoaderSize::Xs, Layout::Bounce, 1.4 * 0.24, false);
    assert!(
        bounce_peak[0].shape.y < bounce_rest[0].shape.y - 2.0,
        "first dot rises smoothly at its wave peak"
    );
    assert!(
        bounce_peak[0].shape.y < bounce_peak[2].shape.y,
        "dots are staggered in a gentle wave"
    );
}
