use super::*;

fn portrait() -> native::Aperture {
    native::Aperture {
        source: (634, 1398),
        left: 18,
        top: 78,
        width: 598,
        height: 1302,
        phone_shape: true,
    }
}

#[test]
fn crops_only_the_measured_bezel_without_stretching() {
    let viewport = Bounds::new(point(px(8.), px(4.)), size(px(397.), px(651.)));
    let fit = fit(viewport, portrait(), 2.).unwrap();
    assert_eq!(fit.screen.origin, point(px(57.), px(4.)));
    assert_eq!(fit.screen.size, size(px(299.), px(651.)));
    assert_eq!(fit.source.origin, point(px(48.), px(-35.)));
    assert_eq!(fit.source.size, size(px(317.), px(699.)));
}

#[test]
fn fits_inside_short_narrow_and_rotated_drawers_on_physical_pixels() {
    let landscape = native::Aperture {
        source: (1338, 694),
        left: 19,
        top: 79,
        width: 1300,
        height: 596,
        phone_shape: true,
    };
    for area in [portrait(), landscape] {
        for density in [1., 2.] {
            for (w, h) in [(320., 804.), (406., 733.), (728., 208.), (611., 951.)] {
                let bounds = Bounds::new(point(px(7.3), px(9.6)), size(px(w), px(h)));
                let fit = fit(bounds, area, density).unwrap();
                let screen = fit.screen;
                for side in [screen.left(), screen.top(), screen.right(), screen.bottom()] {
                    assert_eq!((f32::from(side) * density).fract(), 0.);
                }
                let tolerance = px(0.51 / density);
                assert!((screen.center().x - bounds.center().x).abs() <= tolerance);
                assert!((screen.center().y - bounds.center().y).abs() <= tolerance);
                assert!(
                    screen.left() >= bounds.left() - tolerance
                        && screen.top() >= bounds.top() - tolerance
                );
                assert!(
                    screen.right() <= bounds.right() + tolerance
                        && screen.bottom() <= bounds.bottom() + tolerance
                );
                assert!(
                    (screen.left() - bounds.left()).abs() <= tolerance
                        || (screen.top() - bounds.top()).abs() <= tolerance
                );
                let ratio = area.width as f32 / area.height as f32;
                assert!(
                    (screen.size.width - screen.size.height * ratio).abs()
                        <= px((1. + ratio) / density)
                );
            }
        }
    }
}

#[test]
fn skips_geometry_without_pixels() {
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(300.), px(600.)));
    assert!(fit(bounds, native::Aperture::whole(0, 700), 2.).is_none());
    assert!(fit(bounds, portrait(), 0.).is_none());
    assert!(fit(Bounds::default(), portrait(), 2.).is_none());
}
