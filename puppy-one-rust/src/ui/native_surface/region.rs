//! Frame-scoped occlusion primitives reported by GPUI elements that sit above
//! OS-native child views (`WKWebView` on macOS, `WebView2` on Windows).
//!
//! Keeping the three occlusion intents separate prevents resize handles from
//! punching visual holes into HTML content (on macOS) or permanently hiding
//! child HWNDs (on Windows):
//! - [`Cutout`] (`visual_holes`): opaque floating surfaces (menus, popovers,
//!   tooltips, find bars, dialogs) needing both visual masking and pointer
//!   pass-through.
//! - [`FrameOcclusion::pointer_passthrough`]: transparent interactive lanes
//!   (such as [`crate::ui::components::ResizeHandle`]) needing pointer
//!   pass-through ONLY, with zero visual cutout and never hiding WebView2.
//! - [`FrameOcclusion::drag_shield`]: active drag-resize guard; while set,
//!   every native child view in the window yields pointer hit-testing so fast
//!   drags across a WebView never stall, drop release events, or select page
//!   text.
use gpui::*;
use std::{cell::RefCell, collections::HashMap};

/// A floating surface's painted shape in window coordinates that needs both a
/// visual mask cutout and pointer pass-through over any native child view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cutout {
    pub bounds: Bounds<Pixels>,
    pub radius: f32,
}

/// All native-surface occlusion intents collected during one GPUI frame for a
/// single window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameOcclusion {
    /// Floating surfaces requiring both visual masking and pointer pass-through.
    pub visual_holes: Vec<Cutout>,
    /// Transparent hit lanes (e.g. `ResizeHandle`) requiring pointer
    /// pass-through only (never a visual mask, never hides non-cutout backends).
    pub pointer_passthrough: Vec<Bounds<Pixels>>,
    /// Active drag-resize shield: all native child views in the window pass
    /// pointer events through until the drag finishes.
    pub drag_shield: bool,
}

/// Cap per window so windows that never host native web content stay bounded.
const MAX_PER_WINDOW: usize = 64;

thread_local! {
    static OCCLUSION: RefCell<HashMap<u64, FrameOcclusion>> = RefCell::new(HashMap::new());
}

fn window_key(window: &Window) -> u64 {
    window.window_handle().window_id().as_u64()
}

fn clipped_non_empty(window: &Window, bounds: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let bounds = bounds.intersect(&window.content_mask().bounds);
    (bounds.size.width > px(0.) && bounds.size.height > px(0.)).then_some(bounds)
}

/// Reports a floating surface (`VisualHole`, clipped to the current content
/// mask) painted in this frame over whatever native content lies beneath.
pub fn report(window: &Window, bounds: Bounds<Pixels>, radius: f32) {
    let Some(bounds) = clipped_non_empty(window, bounds) else {
        return;
    };
    let key = window_key(window);
    OCCLUSION.with(|c| {
        let mut all = c.borrow_mut();
        let entry = all.entry(key).or_default();
        if entry.visual_holes.len() < MAX_PER_WINDOW {
            entry.visual_holes.push(Cutout { bounds, radius });
        }
    });
}

/// Reports a transparent interactive lane (`PointerPassthrough`, clipped to the
/// current content mask) that must receive pointer events over native child
/// views without visually cutting a hole out of the page.
pub fn report_passthrough(window: &Window, bounds: Bounds<Pixels>) {
    let Some(bounds) = clipped_non_empty(window, bounds) else {
        return;
    };
    let key = window_key(window);
    OCCLUSION.with(|c| {
        let mut all = c.borrow_mut();
        let entry = all.entry(key).or_default();
        if entry.pointer_passthrough.len() < MAX_PER_WINDOW
            && !entry.pointer_passthrough.contains(&bounds)
        {
            entry.pointer_passthrough.push(bounds);
        }
    });
}

/// Marks this frame as having an active pane/split drag (`DragShield`) so
/// native child views yield pointer hit-testing across the whole window.
pub fn report_drag_shield(window: &Window) {
    let key = window_key(window);
    OCCLUSION.with(|c| {
        c.borrow_mut().entry(key).or_default().drag_shield = true;
    });
}

/// Takes the complete [`FrameOcclusion`] snapshot collected for `window_id`
/// since the previous call: the web host consumes it once after each frame.
pub fn take_frame(window_id: u64) -> FrameOcclusion {
    OCCLUSION.with(|c| c.borrow_mut().remove(&window_id).unwrap_or_default())
}

/// Takes only the visual-hole [`Cutout`]s for `window_id` (clearing the
/// frame's visual-hole list while leaving other inspection helpers cleanly
/// separated). Kept for compatibility with callers and tests that inspect
/// floating visual cutouts directly.
pub fn take(window_id: u64) -> Vec<Cutout> {
    OCCLUSION.with(|c| {
        let mut all = c.borrow_mut();
        let Some(entry) = all.get_mut(&window_id) else {
            return Vec::new();
        };
        let holes = std::mem::take(&mut entry.visual_holes);
        if entry.pointer_passthrough.is_empty() && !entry.drag_shield {
            all.remove(&window_id);
        }
        holes
    })
}
