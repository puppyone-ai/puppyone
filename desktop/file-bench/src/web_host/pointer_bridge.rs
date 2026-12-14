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
#[path = "../../../../tests/regression/editor/unit/po_file_bench/web_host/pointer_bridge.rs"]
mod unit_tests;
