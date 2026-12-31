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

fn displayed() -> (Pointer, Target) {
    let fit = fit(
        Bounds::new(point(px(8.), px(4.)), size(px(397.), px(651.))),
        portrait(),
        2.,
    )
    .unwrap();
    let target = Target {
        screen: fit.screen,
        source: fit.source,
        phone: true,
        generation: 17,
    };
    let input = Pointer::default();
    input.painted.set(Some(target));
    (input, target)
}

#[test]
fn taps_use_the_painted_crop_and_ignore_gutters_and_cutouts() {
    let (mut input, t) = displayed();
    for p in [
        t.screen.origin,
        point(px(20.), px(330.)),
        point(t.screen.right() - px(3.), t.screen.bottom() - px(3.)),
    ] {
        assert!(!input.down(p, 1));
        assert!(input.up(Some(p)).is_none());
    }
    let p = t.screen.center();
    assert!(input.down(p, 1));
    assert!(input.motion(p + point(px(1.), px(2.))).is_none());
    let click = input.up(Some(p)).unwrap();
    assert!(matches!(click.gesture, Gesture::Tap { count: 1, .. }));
    assert_eq!(click.generation, 17);
    assert!((click.at.0 - 0.5).abs() < 0.0001);
    assert!((click.at.1 - 729. / 1398.).abs() < 0.0001);
    assert!(input.up(Some(p)).is_none());
}

#[test]
fn drags_scroll_in_source_points_and_never_tap_on_release() {
    let (mut input, t) = displayed();
    let p = t.screen.center();
    let next = p + point(px(-46.), px(3.));
    assert!(input.down(p, 1));
    let start = input.motion(next).unwrap();
    assert_eq!(start.gesture, Gesture::Begin);
    assert!((start.delta.0 + 46. / 317.).abs() < 0.0001);
    assert_eq!(input.motion(p).unwrap().gesture, Gesture::Change);
    assert_eq!(input.up(Some(p)).unwrap().gesture, Gesture::End);
    assert!(input.down(p, 1));
    input.motion(next).unwrap();
    assert_eq!(input.up(None).unwrap().gesture, Gesture::Cancel);
    assert!(input.up(Some(p)).is_none());
}

#[test]
fn replaced_windows_and_moves_out_of_bounds_cancel_pending_taps() {
    let (mut input, t) = displayed();
    let p = t.screen.center();
    input.down(p, 1);
    input.painted.set(Some(Target {
        generation: 18,
        ..t
    }));
    assert!(input.up(Some(p)).is_none());
    input.down(p, 1);
    assert!(input.up(None).is_none());
    input.down(p, 1);
    assert!(input.motion(point(px(0.), px(0.))).is_none());
    assert!(input.up(Some(p)).is_none());
}

#[test]
fn trackpad_sequences_do_not_cross_rotation_or_replacement() {
    let (mut input, t) = displayed();
    let mut event = ScrollWheelEvent {
        position: t.screen.center(),
        touch_phase: TouchPhase::Started,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(6.))),
        modifiers: Default::default(),
    };
    assert_eq!(input.scroll(&event).unwrap().gesture, Gesture::Begin);
    event.touch_phase = TouchPhase::Moved;
    assert_eq!(input.scroll(&event).unwrap().gesture, Gesture::Change);
    input.painted.set(Some(Target {
        generation: 18,
        ..t
    }));
    assert!(input.scroll(&event).is_none());
    event.touch_phase = TouchPhase::Ended;
    assert!(input.scroll(&event).is_none());
    event.touch_phase = TouchPhase::Moved;
    let command = input.scroll(&event).unwrap();
    assert_eq!(command.gesture, Gesture::Wheel);
    assert!((command.delta.1 - 6. / 699.).abs() < 0.0001);
}

#[test]
fn taps_retain_duration_and_double_click_count() {
    let (mut input, t) = displayed();
    let p = t.screen.center();
    assert!(input.down(p, 2));
    input.press.as_mut().unwrap().started -= std::time::Duration::from_millis(580);
    let Gesture::Tap { hold_ms, count } = input.up(Some(p)).unwrap().gesture else {
        panic!("expected a tap");
    };
    assert_eq!(count, 2);
    assert!(hold_ms >= 580);
}

#[test]
fn off_center_target_survives_hidpi_resizing() {
    let crop = portrait();
    for scale in [1., 2.] {
        for (width, height) in [(397., 651.), (434., 940.), (320., 804.)] {
            let fit = fit(
                Bounds::new(point(px(881.3), px(51.6)), size(px(width), px(height))),
                crop,
                scale,
            )
            .unwrap();
            let mut pointer = Pointer::default();
            pointer.painted.set(Some(Target {
                screen: fit.screen,
                source: fit.source,
                generation: 9,
                phone: true,
            }));
            for x in [0.125, 0.375, 0.625, 0.875] {
                for y in [0.12, 0.47, 0.75, 0.88] {
                    let p = fit.screen.origin
                        + point(fit.screen.size.width * x, fit.screen.size.height * y);
                    assert!(pointer.down(p, 1));
                    let tap = pointer.up(Some(p)).unwrap();
                    assert!((tap.at.0 * 317. - (9. + 299. * f64::from(x))).abs() < 0.5);
                    assert!((tap.at.1 * 699. - (39. + 651. * f64::from(y))).abs() < 0.5);
                }
            }
        }
    }
}

#[test]
fn home_edge_flick_hold_and_aborted_swipes_never_hit_the_app_underneath() {
    let (mut input, t) = displayed();
    let p = point(t.screen.center().x, t.screen.bottom() - px(8.));
    let end = p - point(px(0.), px(64.));
    for (hold, action) in [(false, Navigation::Home), (true, Navigation::Switcher)] {
        assert!(input.down(p, 1));
        assert!(input.motion(end).is_none());
        if hold {
            input.press.as_mut().unwrap().last_motion -= std::time::Duration::from_millis(400);
        }
        assert_eq!(
            input.up(Some(end)).unwrap().gesture,
            Gesture::Navigate(action)
        );
        assert!(input.up(Some(end)).is_none());
    }
    assert!(input.down(p, 1));
    let short = p - point(px(0.), px(12.));
    assert!(input.motion(short).is_none());
    assert!(input.up(Some(short)).is_none());
    assert!(input.down(p, 1));
    assert!(input.motion(end).is_none());
    assert!(input.up(None).is_none());
    assert!(input.down(p, 1));
    let left = p - point(px(40.), px(0.));
    assert_eq!(input.motion(left).unwrap().gesture, Gesture::Begin);
    assert_eq!(input.up(Some(left)).unwrap().gesture, Gesture::End);
}

#[test]
fn three_finger_actions_require_hover_and_the_same_visible_phone() {
    let (mut input, t) = displayed();
    let p = t.screen.center();
    let command = (
        Navigation::Switcher,
        t.generation,
        f32::from(p.x) as f64,
        f32::from(p.y) as f64,
    );
    assert!(input.swipe(command).is_none());
    input.hovered.set(true);
    assert!(
        input
            .swipe((Navigation::Switcher, 18, command.2, command.3))
            .is_none()
    );
    assert!(input.swipe((Navigation::Home, 17, 0., 0.)).is_none());
    assert_eq!(
        input.swipe(command).unwrap().gesture,
        Gesture::Navigate(Navigation::Switcher)
    );
    input.painted.set(Some(Target { phone: false, ..t }));
    assert!(input.swipe(command).is_none());
    assert!(input.navigate(Navigation::Home).is_none());
}

#[test]
fn pinch_preserves_the_content_under_the_pointer_and_remaps_new_taps() {
    let (mut input, t) = displayed();
    let p = t.screen.center() + point(px(60.), px(80.));
    let mut e = gpui::PinchEvent {
        position: p,
        delta: 1.,
        ..Default::default()
    };
    let before = t.normalize(p - t.source.origin);
    assert!(input.pinch(&e));
    let zoom = input.zoom.unwrap();
    let source = zoom.apply(t.screen, t.source);
    input.painted.set(Some(Target { source, ..t }));
    assert!(input.down(p, 1));
    let after = input.up(Some(p)).unwrap().at;
    assert!((before.0 - after.0).abs() < 0.0001 && (before.1 - after.1).abs() < 0.0001);
    let shifted = p + point(px(30.), px(0.));
    assert!(input.down(shifted, 1));
    assert!((input.up(Some(shifted)).unwrap().at.0 - before.0 - 15. / 317.).abs() < 0.0001);
    e.delta = 50.;
    assert!(input.pinch(&e));
    assert_eq!(input.zoom.unwrap().scale, 4.);
    e.delta = -1.;
    assert!(input.pinch(&e));
    assert!(!input.zoomed());
    e.position = point(px(0.), px(0.));
    e.delta = 0.5;
    assert!(!input.pinch(&e));
}

#[test]
fn trackpad_vertical_shift_wheel_and_zero_lift() {
    let (mut input, t) = displayed();
    let mut e = ScrollWheelEvent {
        position: t.screen.center(),
        touch_phase: TouchPhase::Started,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-30.))),
        modifiers: Default::default(),
    };
    let begin = input.scroll(&e).unwrap();
    assert_eq!(begin.gesture, Gesture::Begin);
    assert!(begin.delta.1 < 0.);
    e.touch_phase = TouchPhase::Moved;
    e.delta = gpui::ScrollDelta::Pixels(point(px(0.), px(5.)));
    assert!(input.scroll(&e).unwrap().delta.1 > 0.);
    e.touch_phase = TouchPhase::Ended;
    assert_eq!(input.scroll(&e).unwrap().delta, (0., 0.));
    e.touch_phase = TouchPhase::Moved;
    e.modifiers.shift = true;
    let wheel = input.scroll(&e).unwrap();
    assert!(wheel.delta.0 > 0. && wheel.delta.1 == 0.);
}
