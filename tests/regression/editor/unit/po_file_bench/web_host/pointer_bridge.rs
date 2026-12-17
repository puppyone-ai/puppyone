use super::*;
use crate::web_host::{HostEngine, HostState};
use core::prelude::v1::test;

#[test]
fn reveal_zone_emits_only_edge_transitions_and_respects_window_exit() {
    let key = 0xfeed_cafe_0001;
    let bounds = Rc::new(Cell::new(Some(gpui::Bounds::new(
        gpui::point(gpui::px(100.), gpui::px(40.)),
        gpui::size(gpui::px(600.), gpui::px(600.)),
    ))));
    let (_reg, rx) = register_reveal_zone_for_key(key, bounds, 1. / 3.);

    // Below the top third (y = 300 >= 40 + 200): stays cold, no signal.
    notify_native_pointer_move(key, Some((250., 300.)));
    assert!(rx.try_recv().is_err());

    // Enter top third: emits RevealHot(true) once even across repeated moves.
    notify_native_pointer_move(key, Some((250., 120.)));
    assert_eq!(
        rx.try_recv().ok(),
        Some(NativePointerSignal::RevealHot(true))
    );
    notify_native_pointer_move(key, Some((320., 80.)));
    assert!(rx.try_recv().is_err());

    // Move below top third: emits RevealHot(false) once.
    notify_native_pointer_move(key, Some((320., 260.)));
    assert_eq!(
        rx.try_recv().ok(),
        Some(NativePointerSignal::RevealHot(false))
    );
    assert!(rx.try_recv().is_err());

    // Re-enter then leave the window (`None`): clears hot cleanly.
    notify_native_pointer_move(key, Some((200., 60.)));
    assert_eq!(
        rx.try_recv().ok(),
        Some(NativePointerSignal::RevealHot(true))
    );
    notify_native_pointer_move(key, None);
    assert_eq!(
        rx.try_recv().ok(),
        Some(NativePointerSignal::RevealHot(false))
    );
}

#[test]
fn native_mouse_down_ignores_cutout_passthrough_and_drag_shield() {
    let key = 0xfeed_cafe_0002;
    let bounds = Rc::new(Cell::new(Some(gpui::Bounds::new(
        gpui::point(gpui::px(0.), gpui::px(40.)),
        gpui::size(gpui::px(800.), gpui::px(600.)),
    ))));
    let (_reg, rx) = register_reveal_zone_for_key(key, bounds, 1. / 3.);

    let state = Rc::new(HostState {
        live_url: false,
        window: key,
        painted: Cell::new(true),
        engine: HostEngine::Headless {
            scripts: RefCell::new(Vec::new()),
        },
        visible: Cell::new(true),
        bounds: Cell::new((0., 40., 800., 600.)),
        occlusion: RefCell::new(compositor::LocalOcclusion {
            visual_holes: vec![[383., 4., 34., 16., 8.]],
            passthrough_rects: vec![[383., 4., 34., 16.], [0., 0., 4., 600.]],
            drag_shield: false,
            size: (800., 600.),
        }),
        occlusion_visible: Cell::new(true),
    });
    HOSTS.with(|h| h.borrow_mut().push(Rc::downgrade(&state)));

    // Inside floating pill cutout (`x = 395, y = 48` -> local `395, 8`): suppressed.
    notify_native_mouse_down(key, (395., 48.));
    assert!(rx.try_recv().is_err());

    // Inside transparent resize sash passthrough (`x = 2, y = 200`): suppressed.
    notify_native_mouse_down(key, (2., 200.));
    assert!(rx.try_recv().is_err());

    // Outside cutout and sash (`x = 200, y = 240`): broadcasts WebClick.
    notify_native_mouse_down(key, (200., 240.));
    assert_eq!(rx.try_recv().ok(), Some(NativePointerSignal::WebClick));

    // While drag_shield is active, even interior clicks are suppressed.
    state.occlusion.borrow_mut().drag_shield = true;
    notify_native_mouse_down(key, (200., 240.));
    assert!(rx.try_recv().is_err());
    state.occlusion.borrow_mut().drag_shield = false;

    // Hidden WebView never emits WebClick.
    state.visible.set(false);
    notify_native_mouse_down(key, (200., 240.));
    assert!(rx.try_recv().is_err());
}
