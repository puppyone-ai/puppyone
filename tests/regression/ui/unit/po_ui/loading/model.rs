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
}
