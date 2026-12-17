use super::coverage;

#[test]
fn the_reveal_clears_the_click_first_and_blends_into_the_outer_veil() {
    assert_eq!(coverage(0., 0.), 0.);
    for i in 0..=64 {
        let t = i as f32 / 32. - 1.;
        for (x, y) in [(1., t), (-1., t), (t, 1.), (t, -1.)] {
            assert_eq!(coverage(x, y), 1., "no seam around the texture");
        }
    }
    for i in 0..32 {
        let (x, y) = (std::f32::consts::TAU * i as f32 / 32.).sin_cos();
        let middle = coverage(0.65 * x, 0.65 * y);
        assert!(middle > 0.1 && middle < 0.9, "soft edge, not a hard disk");
    }
}
