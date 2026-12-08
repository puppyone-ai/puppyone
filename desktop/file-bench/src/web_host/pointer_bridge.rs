//! Native-pointer event bridge between OS-native child WebViews and GPUI panes.
//!
//! When a pointer moves or clicks over an OS-native child WebView, GPUI's view
//! underneath does not receive those events directly. This module translates
//! native window-monitor coordinates into edge-triggered reveal-zone hotness
//! and outside-WebView clicks (suppressing clicks that land on a pass-through
//! cutout, resize sash, or active drag shield).
use super::{HOSTS, compositor, window_key};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

thread_local! {
    static REVEAL_ZONES: RefCell<Vec<Weak<RevealZoneState>>> = const { RefCell::new(Vec::new()) };
}

/// Signals delivered from an OS-native child WebView's window event monitor
/// when pointer movement or clicks cannot reach GPUI's view underneath.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativePointerSignal {
    /// Edge transition into (`true`) or out of (`false`) the pane's reveal zone.
    RevealHot(bool),
    /// A click landed on a live WebView surface outside any floating cutout or
    /// pointer-passthrough lane.
    WebClick,
}

struct RevealZoneState {
    window: u64,
    bounds: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    ratio: f32,
    last_hot: Cell<bool>,
    tx: async_channel::Sender<NativePointerSignal>,
}

/// Guard keeping a pane's native pointer reveal zone registered until dropped.
pub struct RevealZoneRegistration {
    _state: Rc<RevealZoneState>,
}

/// Registers a pane's top-fraction reveal zone for native WebView pointer
/// tracking in `window`. Signals fire only on hot-state edge transitions or
/// outside WebView clicks.
pub fn register_reveal_zone(
    window: &gpui::Window,
    bounds: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    ratio: f32,
) -> (
    RevealZoneRegistration,
    async_channel::Receiver<NativePointerSignal>,
) {
    register_reveal_zone_for_key(window_key(window), bounds, ratio)
}

pub(super) fn register_reveal_zone_for_key(
    window: u64,
    bounds: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    ratio: f32,
) -> (
    RevealZoneRegistration,
    async_channel::Receiver<NativePointerSignal>,
) {
    let (tx, rx) = async_channel::unbounded();
    let state = Rc::new(RevealZoneState {
        window,
        bounds,
        ratio,
        last_hot: Cell::new(false),
        tx,
    });
    REVEAL_ZONES.with(|zones| {
        let mut list = zones.borrow_mut();
        list.retain(|w| w.strong_count() > 0);
        list.push(Rc::downgrade(&state));
    });
    (RevealZoneRegistration { _state: state }, rx)
}

/// Updates all reveal zones in `window` from a native pointer position in
/// top-left logical window coordinates (`None` when outside the window).
#[allow(dead_code)]
pub(crate) fn notify_native_pointer_move(window: u64, position: Option<(f32, f32)>) {
    let targets: Vec<Rc<RevealZoneState>> = REVEAL_ZONES.with(|zones| {
        let mut list = zones.borrow_mut();
        list.retain(|w| w.strong_count() > 0);
        list.iter()
            .filter_map(Weak::upgrade)
            .filter(|z| z.window == window)
            .collect()
    });
    for zone in targets {
        let hot = position.is_some_and(|(x, y)| {
            zone.bounds.get().is_some_and(|b| {
                let p = gpui::point(gpui::px(x), gpui::px(y));
                b.contains(&p) && y < f32::from(b.origin.y) + f32::from(b.size.height) * zone.ratio
            })
        });
        if zone.last_hot.replace(hot) != hot {
            let _ = zone.tx.try_send(NativePointerSignal::RevealHot(hot));
        }
    }
}

/// Notifies panes in `window` when a native mouse-down lands on a visible
/// WebView outside any active floating cutout, passthrough lane, or drag shield
/// (so open pane menus dismiss without interfering with GPUI resize sashes).
#[allow(dead_code)]
pub(crate) fn notify_native_mouse_down(window: u64, pos: (f32, f32)) {
    let hits_webview = HOSTS.with(|h| {
        h.borrow().iter().filter_map(Weak::upgrade).any(|s| {
            if s.window != window || !s.visible.get() {
                return false;
            }
            let (rx, ry, rw, rh) = s.showing();
            if pos.0 < rx || pos.0 >= rx + rw || pos.1 < ry || pos.1 >= ry + rh {
                return false;
            }
            let lx = pos.0 - rx;
            let ly = pos.1 - ry;
            let occlusion = s.occlusion.borrow();
            !compositor::passes_through(&occlusion, lx, ly)
        })
    });
    if !hits_webview {
        return;
    }
    let targets: Vec<Rc<RevealZoneState>> = REVEAL_ZONES.with(|zones| {
        zones
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|z| z.window == window)
            .collect()
    });
    for zone in targets {
        let _ = zone.tx.try_send(NativePointerSignal::WebClick);
    }
}

#[cfg(test)]
mod unit_tests {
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
}
