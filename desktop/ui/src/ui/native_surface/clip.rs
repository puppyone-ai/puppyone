//! Visible viewport clip scope for OS-native child views.
//!
//! GPUI panes like `PaneStack` deliberately keep side-pane planes unclipped in
//! GPUI during open/close animations so cached subtrees do not re-render every
//! frame, relying on the main pane painted after them to occlude any overhang.
//! Native child views (`WKWebView` / `WebView2`) sit above GPUI and cannot be
//! occluded by a later GPUI quad. Wrapping a pane's content in
//! [`viewport_clip`] propagates the pane's true visible rectangle during
//! prepaint/paint without invalidating GPUI's cached layout bounds; `WebFrame`
//! reads [`current_clip`] and places its child view via `place_clipped`.
use gpui::*;
use std::cell::RefCell;

thread_local! {
    static CLIP_STACK: RefCell<Vec<Bounds<Pixels>>> = const { RefCell::new(Vec::new()) };
}

struct ClipGuard;

impl Drop for ClipGuard {
    fn drop(&mut self) {
        CLIP_STACK.with(|stack| {
            stack.borrow_mut().pop();
        });
    }
}

fn push_clip(rect: Bounds<Pixels>) -> ClipGuard {
    CLIP_STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        let effective = match stack.last() {
            Some(parent) => parent.intersect(&rect),
            None => rect,
        };
        stack.push(effective);
    });
    ClipGuard
}

/// The active native-surface viewport clip pushed by enclosing panes during
/// prepaint/paint, if any.
pub fn current_clip() -> Option<Bounds<Pixels>> {
    CLIP_STACK.with(|stack| stack.borrow().last().copied())
}

/// Transparent layout pass-through element that constrains any descendant
/// native child view (`WebFrame`) to `clip` (in window coordinates) without
/// adding a GPUI layout clip node.
pub struct NativeViewportClip {
    clip: Bounds<Pixels>,
    child: AnyElement,
}

/// Constrains descendant native child views to `clip` (window coordinates),
/// intersecting cleanly with any enclosing [`viewport_clip`] scope.
pub fn viewport_clip(clip: Bounds<Pixels>, child: impl IntoElement) -> NativeViewportClip {
    NativeViewportClip {
        clip,
        child: child.into_any_element(),
    }
}

impl IntoElement for NativeViewportClip {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for NativeViewportClip {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let id = self.child.request_layout(window, cx);
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _guard = push_clip(self.clip);
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _guard = push_clip(self.clip);
        self.child.paint(window, cx);
    }
}
