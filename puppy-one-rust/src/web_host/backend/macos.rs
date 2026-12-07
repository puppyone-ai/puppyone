//! macOS WKWebView backend (`wry` + `objc2` streaming scheme handler,
//! `CAShapeLayer` floating-surface cutouts, `PuppyOneWebContentClip` hit-test
//! view, and `WKSnapshotConfiguration` capture).
use super::{allow_navigation, macos_stream};
use crate::{
    platform::webview::{Content, PreparedContent},
    web_host::{
        compositor::{LocalOcclusion, in_holes},
        crop_png_bytes,
    },
};
use objc2::{
    class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, ClassBuilder, Sel},
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};
use wry::{WebViewBuilderExtMacos, WebViewExtMacOS};

pub(super) const SUPPORTED: bool = true;
pub(super) const SUPPORTS_CUTOUTS: bool = true;

/// Hit-test pass-through rule for one `PuppyOneWebContentClip` view.
#[derive(Default)]
struct HitRule {
    /// Regions (`x, y, w, h` from top-left) that let pointer events pass
    /// through to GPUI (union of visual cutouts and transparent resize sashes).
    rects: Vec<[f32; 4]>,
    /// Active drag-resize shield: pass every pointer event through to GPUI.
    pass_all: bool,
}

thread_local! {
    /// Where each clipping view lets the pointer through, by [`clip_key`].
    static HIT_RULES: RefCell<HashMap<usize, HitRule>> = RefCell::new(Default::default());
    /// Live `NSWindow` pointer -> `(gpui window_key, active WebHost count)`.
    static NS_WINDOWS: RefCell<HashMap<usize, (u64, usize)>> = RefCell::new(Default::default());
    /// Process-lifetime local AppKit event monitor tracking pointer moves and
    /// clicks over `WKWebView` child views so floating GPUI pane chrome wakes
    /// cleanly and open menus dismiss on outside WebView clicks.
    static POINTER_MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

pub(in crate::web_host) struct BackendHost {
    pub(super) view: wry::WebView,
    resources: PreparedContent,
    pub(super) protocol: macos_stream::Owner,
    clip: RefCell<Option<Retained<AnyObject>>>,
    window_key: u64,
    ns_window: Cell<usize>,
    shown: Cell<(f32, f32, f32, f32)>,
    bounds: Cell<(f32, f32, f32, f32)>,
    visible: Cell<bool>,
}

impl std::ops::Deref for BackendHost {
    type Target = wry::WebView;
    fn deref(&self) -> &Self::Target {
        &self.view
    }
}

impl Drop for BackendHost {
    fn drop(&mut self) {
        self.yield_focus_to_window();
        unregister_ns_window(self.ns_window.replace(0));
        if let Some(clip) = self.clip.borrow_mut().take() {
            HIT_RULES.with(|all| all.borrow_mut().remove(&clip_key(&clip)));
            // SAFETY: a live NSView on the main thread.
            unsafe {
                let _: () = msg_send![&*clip, removeFromSuperview];
            }
        }
        self.resources.revoke();
        self.protocol.retire();
    }
}

impl BackendHost {
    pub(super) fn build(
        window: &impl raw_window_handle::HasWindowHandle,
        window_key: u64,
        content: Content,
        _dark: bool,
    ) -> Result<Self, String> {
        let served = content.clone().prepare();
        let resources = served.clone();
        let frames = content.frames.clone();
        let locked = content.locked;
        let initial_url = content.entry.initial_url();
        let live_browser = content.entry.is_live_url();
        let mut builder = wry::WebViewBuilder::new();
        if let Some(ipc) = content.ipc.clone() {
            builder = builder.with_ipc_handler(move |request: wry::http::Request<String>| {
                let url = request.uri().to_string();
                ipc.accept(&url, request.into_body());
            });
        }
        let (configuration, protocol) = macos_stream::configuration(served)?;
        builder = builder.with_webview_configuration(configuration);
        let view = builder
            .with_url(&initial_url)
            .with_incognito(true)
            .with_devtools(false)
            .with_clipboard(true)
            .with_visible(false)
            .with_drag_drop_handler(|_| true)
            .with_navigation_handler(move |url| allow_navigation(&url, locked, live_browser, &frames))
            .with_new_window_req_handler(|url, _| {
                if url.starts_with("https://") || url.starts_with("http://") {
                    let _ = crate::platform::desktop::open_url(&url);
                }
                wry::NewWindowResponse::Deny
            })
            .build_as_child(window)
            .map_err(|e| e.to_string())?;

        let web = view.webview();
        let web_ptr: *mut AnyObject = Retained::as_ptr(&web).cast_mut().cast();
        // SAFETY: live WKWebView on the main thread. Unregister drag types so
        // AppKit routes OS file drags to the GPUI window pane underneath.
        unsafe {
            let _: () = msg_send![web_ptr, unregisterDraggedTypes];
        }
        #[cfg(feature = "dev-capture")]
        unsafe {
            let selector = objc2::sel!(_setWindowOcclusionDetectionEnabled:);
            let answers: bool = msg_send![web_ptr, respondsToSelector: selector];
            if answers {
                let _: () = msg_send![web_ptr, _setWindowOcclusionDetectionEnabled: false];
            }
        }

        let host = Self {
            view,
            resources,
            protocol,
            clip: RefCell::new(None),
            window_key,
            ns_window: Cell::new(0),
            shown: Cell::new((0., 0., 0., 0.)),
            bounds: Cell::new((0., 0., 0., 0.)),
            visible: Cell::new(false),
        };
        host.register_window_if_needed(web_ptr);
        Ok(host)
    }

    fn register_window_if_needed(&self, view: *mut AnyObject) {
        if self.ns_window.get() != 0 || view.is_null() {
            return;
        }
        // SAFETY: `view` is a live NSView on the main thread.
        let ns_win: *mut AnyObject = unsafe { msg_send![view, window] };
        if ns_win.is_null() {
            return;
        }
        let ptr = ns_win as usize;
        self.ns_window.set(ptr);
        NS_WINDOWS.with(|map| {
            let mut map = map.borrow_mut();
            let entry = map.entry(ptr).or_insert((self.window_key, 0));
            entry.0 = self.window_key;
            entry.1 += 1;
        });
        ensure_pointer_monitor();
    }

    pub(super) fn webview_ptr(&self) -> *mut AnyObject {
        let web = self.view.webview();
        Retained::as_ptr(&web).cast_mut().cast()
    }

    pub(super) fn yield_focus_to_window(&self) {
        let web = self.webview_ptr();
        // SAFETY: `web` is a live `WKWebView` on the main thread.
        unsafe {
            let ns_window: *mut AnyObject = msg_send![web, window];
            if ns_window.is_null() {
                return;
            }
            let responder: *mut AnyObject = msg_send![ns_window, firstResponder];
            if responder.is_null() {
                return;
            }
            let is_view: bool = msg_send![responder, isKindOfClass: class!(NSView)];
            if !is_view {
                return;
            }
            let inside: bool = msg_send![responder, isDescendantOf: web];
            if inside {
                let target: *mut AnyObject = match self.clip.borrow().as_ref() {
                    Some(clip) => msg_send![&**clip, superview],
                    None => msg_send![web, superview],
                };
                if !target.is_null() {
                    let _: bool = msg_send![ns_window, makeFirstResponder: target];
                }
            }
        }
    }

    pub(super) fn place(&self, bounds: (f32, f32, f32, f32)) {
        self.clip_to(bounds, bounds, 0.);
    }

    pub(super) fn place_clipped(
        &self,
        bounds: (f32, f32, f32, f32),
        visible: (f32, f32, f32, f32),
        radius: f32,
    ) {
        self.clip_to(bounds, visible, radius);
    }

    pub(super) fn showing_rect(&self, fallback: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
        if self.clip.borrow().is_some() {
            self.shown.get()
        } else {
            fallback
        }
    }

    pub(super) fn set_visible(&self, show: bool) {
        self.visible.set(show);
        if let Some(clip) = self.clip.borrow().as_ref() {
            // SAFETY: a live NSView on the main thread.
            unsafe {
                let _: () = msg_send![&**clip, setHidden: !show];
            }
            return;
        }
        let _ = self.view.set_visible(show);
    }

    pub(super) fn apply_occlusion(&self, occlusion: &LocalOcclusion) -> bool {
        // Only opaque floating overlays (`visual_holes`) cut a visual mask;
        // transparent resize lanes and drag shields pass pointer events through
        // via `hitTest:` without punching visual stripes into HTML content.
        self.mask(&occlusion.visual_holes, occlusion.size);
        self.let_through(&occlusion.passthrough_rects, occlusion.drag_shield);
        true
    }

    pub(super) fn reload(&self) {
        let _ = self.view.load_url(&self.resources.entry.initial_url());
    }

    pub(super) fn evaluate(&self, script: &str) {
        let _ = self.view.evaluate_script(script);
    }

    pub(super) fn resize_hidden(&self, width: f32, height: f32) {
        let _ = self.view.set_bounds(wry::Rect {
            position: wry::dpi::LogicalPosition::new(0., 0.).into(),
            size: wry::dpi::LogicalSize::new(width.max(1.), height.max(1.)).into(),
        });
    }

    pub(super) fn has_native_capture(&self) -> bool {
        true
    }

    pub(super) fn snapshot(
        &self,
        rect: (f32, f32, f32, f32),
        width: f32,
        done: Box<dyn FnOnce(Option<Vec<u8>>)>,
    ) {
        let view: *const AnyObject = self.webview_ptr().cast();
        let done = RefCell::new(Some(done));
        let handler = block2::RcBlock::new(move |image: *mut AnyObject, _error: *mut AnyObject| {
            let png = unsafe { nsimage_to_png(image) };
            if let Some(done) = done.borrow_mut().take() {
                done(png);
            }
        });
        let (x, y, w, h) = rect;
        // SAFETY: a live WKWebView and a fresh configuration on the main thread.
        unsafe {
            let configuration: *mut AnyObject = msg_send![class!(WKSnapshotConfiguration), new];
            let _: () = msg_send![configuration, setRect: CgRect {
                x: x as f64,
                y: y as f64,
                width: w as f64,
                height: h as f64,
            }];
            let number: *mut AnyObject =
                msg_send![class!(NSNumber), numberWithDouble: width as f64];
            let _: () = msg_send![configuration, setSnapshotWidth: number];
            let _: () = msg_send![configuration, setAfterScreenUpdates: true];
            let _: () = msg_send![view, takeSnapshotWithConfiguration: configuration, completionHandler: &*handler];
            let _: () = msg_send![configuration, release];
        }
    }

    pub(super) fn capture_png(
        &self,
        crop: Option<(f32, f32, f32, f32)>,
        viewport: Option<(f32, f32)>,
        done: Box<dyn FnOnce(Option<Vec<u8>>)>,
    ) {
        let view: *const AnyObject = self.webview_ptr().cast();
        let (_, _, bw, bh) = self.bounds.get();
        let vp = viewport.unwrap_or((bw.max(1.), bh.max(1.)));
        let slot = RefCell::new(Some(done));
        let handler = block2::RcBlock::new(move |image: *mut AnyObject, _error: *mut AnyObject| {
            let mut bytes = unsafe { nsimage_to_png(image) };
            if let (Some(raw), Some(rect)) = (&bytes, crop) {
                bytes = crop_png_bytes(raw, rect, vp).or(bytes);
            }
            if let Some(cb) = slot.borrow_mut().take() {
                cb(bytes);
            }
        });
        // SAFETY: a live WKWebView on the main thread.
        unsafe {
            let _: () = msg_send![
                view,
                takeSnapshotWithConfiguration: std::ptr::null::<AnyObject>(),
                completionHandler: &*handler
            ];
        }
    }

    fn let_through(&self, rects: &[[f32; 4]], pass_all: bool) {
        let Some(clip) = self.clip.borrow().as_ref().map(clip_key) else {
            return;
        };
        HIT_RULES.with(|all| {
            let mut all = all.borrow_mut();
            if rects.is_empty() && !pass_all {
                all.remove(&clip);
            } else {
                all.insert(
                    clip,
                    HitRule {
                        rects: rects.to_vec(),
                        pass_all,
                    },
                );
            }
        });
    }

    fn mask(&self, holes: &[[f32; 5]], (w, h): (f32, f32)) {
        let web = self.webview_ptr();
        let target: *mut AnyObject = match self.clip.borrow().as_ref() {
            Some(clip) => Retained::as_ptr(clip).cast_mut(),
            None => web,
        };
        // SAFETY: a live, layer-backed AppKit view on the main thread.
        unsafe {
            let _: () = msg_send![target, setWantsLayer: true];
            let layer: *mut AnyObject = msg_send![target, layer];
            if layer.is_null() {
                return;
            }
            let _: () = msg_send![class!(CATransaction), begin];
            let _: () = msg_send![class!(CATransaction), setDisableActions: true];
            if holes.is_empty() {
                let none: *mut AnyObject = std::ptr::null_mut();
                let _: () = msg_send![layer, setMask: none];
            } else {
                let flipped: bool = msg_send![layer, contentsAreFlipped];
                let path = cg::CGPathCreateMutable();
                let whole = CgRect {
                    x: 0.,
                    y: 0.,
                    width: w as f64,
                    height: h as f64,
                };
                cg::CGPathAddRect(path, std::ptr::null(), whole);
                for &[x, y, hw, hh, r] in holes {
                    let top = if flipped { y } else { h - y - hh };
                    let r = r.clamp(0., (hw.min(hh) / 2. - 0.5).max(0.)) as f64;
                    let rect = CgRect {
                        x: x as f64,
                        y: top as f64,
                        width: hw as f64,
                        height: hh as f64,
                    };
                    cg::CGPathAddRoundedRect(path, std::ptr::null(), rect, r, r);
                }
                let mask: *mut AnyObject = msg_send![class!(CAShapeLayer), layer];
                let _: () = msg_send![mask, setFrame: whole];
                let _: () = msg_send![mask, setPath: path.cast_const()];
                let rule: *mut AnyObject = msg_send![
                    class!(NSString),
                    stringWithUTF8String: c"even-odd".as_ptr()
                ];
                let _: () = msg_send![mask, setFillRule: rule];
                let _: () = msg_send![layer, setMask: mask];
                cg::CGPathRelease(path);
            }
            let _: () = msg_send![class!(CATransaction), commit];
        }
    }

    fn clip_to(&self, view: (f32, f32, f32, f32), shown: (f32, f32, f32, f32), radius: f32) {
        self.bounds.set(view);
        self.shown.set(shown);
        let web = self.webview_ptr();
        let mut slot = self.clip.borrow_mut();
        // SAFETY: live AppKit views on the main thread.
        unsafe {
            if slot.is_none() {
                let parent: *mut AnyObject = msg_send![web, superview];
                if parent.is_null() {
                    return;
                }
                let clip: Retained<AnyObject> = msg_send![clip_class(), new];
                let _: () = msg_send![&*clip, setWantsLayer: true];
                let layer: *mut AnyObject = msg_send![&*clip, layer];
                let _: () = msg_send![layer, setMasksToBounds: true];
                let _: () = msg_send![&*clip, setHidden: !self.visible.get()];
                let _: () = msg_send![parent, addSubview: &*clip];
                let _: () = msg_send![&*clip, addSubview: web];
                let _: () = msg_send![web, setHidden: false];
                *slot = Some(clip);
            }
            let Some(clip) = slot.as_ref() else { return };
            let parent: *mut AnyObject = msg_send![&**clip, superview];
            if parent.is_null() {
                return;
            }
            self.register_window_if_needed(parent);
            let flipped: bool = msg_send![parent, isFlipped];
            let outer: CgRect = msg_send![parent, bounds];
            let (x, y, w, h) = shown;
            let top = if flipped {
                y as f64
            } else {
                outer.height - (y + h) as f64
            };
            let _: () = msg_send![&**clip, setFrame: CgRect {
                x: x as f64,
                y: top,
                width: w as f64,
                height: h as f64,
            }];
            let (vx, vy, vw, vh) = view;
            let _: () = msg_send![web, setFrame: CgRect {
                x: (vx - x) as f64,
                y: (h - (vy - y) - vh) as f64,
                width: vw as f64,
                height: vh as f64,
            }];
            let layer: *mut AnyObject = msg_send![&**clip, layer];
            let _: () = msg_send![layer, setCornerRadius: radius as f64];
        }
    }
}

fn clip_key(clip: &Retained<AnyObject>) -> usize {
    Retained::as_ptr(clip) as usize
}

fn unregister_ns_window(ptr: usize) {
    if ptr == 0 {
        return;
    }
    NS_WINDOWS.with(|map| {
        let mut map = map.borrow_mut();
        if let Some((_, count)) = map.get_mut(&ptr) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                map.remove(&ptr);
            }
        }
    });
}

fn ensure_pointer_monitor() {
    POINTER_MONITOR.with(|slot| {
        if slot.borrow().is_some() {
            return;
        }
        const LEFT_MOUSE_DOWN: usize = 1;
        const RIGHT_MOUSE_DOWN: usize = 3;
        const MOUSE_MOVED: usize = 5;
        const MOUSE_EXITED: usize = 9;
        let mask: u64 = (1u64 << LEFT_MOUSE_DOWN)
            | (1u64 << RIGHT_MOUSE_DOWN)
            | (1u64 << MOUSE_MOVED)
            | (1u64 << MOUSE_EXITED);
        let handler = block2::RcBlock::new(move |event: *mut AnyObject| -> *mut AnyObject {
            if event.is_null() {
                return event;
            }
            // SAFETY: local AppKit event monitor executes on the main thread
            // with a live `NSEvent`. Returning `event` leaves AppKit dispatch
            // completely untouched.
            unsafe {
                let ns_window: *mut AnyObject = msg_send![event, window];
                if ns_window.is_null() {
                    return event;
                }
                let window_key =
                    NS_WINDOWS.with(|map| map.borrow().get(&(ns_window as usize)).map(|(k, _)| *k));
                let Some(window_key) = window_key else {
                    return event;
                };
                let content_view: *mut AnyObject = msg_send![ns_window, contentView];
                if content_view.is_null() {
                    return event;
                }
                let loc: CgPoint = msg_send![event, locationInWindow];
                let null_view: *const AnyObject = std::ptr::null();
                let pt: CgPoint = msg_send![content_view, convertPoint: loc, fromView: null_view];
                let bounds: CgRect = msg_send![content_view, bounds];
                let flipped: bool = msg_send![content_view, isFlipped];
                let x = pt.x as f32;
                let y = if flipped {
                    pt.y as f32
                } else {
                    (bounds.height - pt.y) as f32
                };
                let inside =
                    x >= 0. && y >= 0. && x <= bounds.width as f32 && y <= bounds.height as f32;
                let kind: usize = msg_send![event, type];
                match kind {
                    MOUSE_MOVED | MOUSE_EXITED => {
                        crate::web_host::notify_native_pointer_move(
                            window_key,
                            inside.then_some((x, y)),
                        );
                    }
                    LEFT_MOUSE_DOWN | RIGHT_MOUSE_DOWN if inside => {
                        crate::web_host::notify_native_mouse_down(window_key, (x, y));
                    }
                    _ => {}
                }
            }
            event
        });
        // SAFETY: `+[NSEvent addLocalMonitorForEventsMatchingMask:handler:]`
        // called on the main thread; retaining the returned monitor handle keeps
        // it registered for the process lifetime.
        let monitor: *mut AnyObject = unsafe {
            msg_send![
                class!(NSEvent),
                addLocalMonitorForEventsMatchingMask: mask,
                handler: &*handler
            ]
        };
        if let Some(retained) = unsafe { Retained::retain(monitor) } {
            *slot.borrow_mut() = Some(retained);
        }
    });
}

pub(crate) fn clip_class() -> &'static AnyClass {
    const NAME: &std::ffi::CStr = c"PuppyOneWebContentClip";
    if let Some(class) = AnyClass::get(NAME) {
        return class;
    }
    unsafe extern "C-unwind" fn hit_test(
        this: &AnyObject,
        _: Sel,
        point: CgPoint,
    ) -> *mut AnyObject {
        // SAFETY: AppKit hit-tests on the main thread, `point` in superview coordinates.
        unsafe {
            let superview: *mut AnyObject = msg_send![this, superview];
            let local: CgPoint = msg_send![this, convertPoint: point, fromView: superview];
            let bounds: CgRect = msg_send![this, bounds];
            let (x, y) = (local.x as f32, (bounds.height - local.y) as f32);
            let key = std::ptr::from_ref(this) as usize;
            let through = HIT_RULES.with(|all| {
                all.borrow()
                    .get(&key)
                    .is_some_and(|rule| rule.pass_all || in_holes(&rule.rects, x, y))
            });
            if through {
                return std::ptr::null_mut();
            }
            msg_send![super(this, class!(NSView)), hitTest: point]
        }
    }
    let mut builder = ClassBuilder::new(NAME, class!(NSView))
        .expect("the clipping view's class is registered once");
    // SAFETY: the signature of `-[NSView hitTest:]`.
    unsafe {
        builder.add_method(
            objc2::sel!(hitTest:),
            hit_test as unsafe extern "C-unwind" fn(_, _, _) -> _,
        );
    }
    builder.register()
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct CgPoint {
    x: f64,
    y: f64,
}
// SAFETY: identical layout to CGPoint.
unsafe impl objc2::Encode for CgPoint {
    const ENCODING: objc2::Encoding =
        objc2::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct CgRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}
// SAFETY: identical layout to CGRect.
unsafe impl objc2::Encode for CgRect {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct(
        "CGRect",
        &[
            objc2::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]),
            objc2::Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]),
        ],
    );
}

mod cg {
    use super::CgRect;
    #[repr(C)]
    pub struct CgPath {
        _private: [u8; 0],
    }
    unsafe impl objc2::RefEncode for CgPath {
        const ENCODING_REF: objc2::Encoding =
            objc2::Encoding::Pointer(&objc2::Encoding::Struct("CGPath", &[]));
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        pub fn CGPathCreateMutable() -> *mut CgPath;
        pub fn CGPathAddRect(path: *mut CgPath, transform: *const std::ffi::c_void, rect: CgRect);
        pub fn CGPathAddRoundedRect(
            path: *mut CgPath,
            transform: *const std::ffi::c_void,
            rect: CgRect,
            corner_width: f64,
            corner_height: f64,
        );
        pub fn CGPathRelease(path: *mut CgPath);
    }
}

/// Converts a WebKit snapshot `NSImage` pointer to PNG bytes.
///
/// # Safety
/// `image` must be either null or a valid `NSImage` instance on the main thread.
pub(super) unsafe fn nsimage_to_png(image: *mut AnyObject) -> Option<Vec<u8>> {
    if image.is_null() {
        return None;
    }
    unsafe {
        let tiff: *mut AnyObject = msg_send![image, TIFFRepresentation];
        if tiff.is_null() {
            return None;
        }
        let rep: *mut AnyObject = msg_send![class!(NSBitmapImageRep), imageRepWithData: tiff];
        if rep.is_null() {
            return None;
        }
        let properties: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
        let data: *mut AnyObject =
            msg_send![rep, representationUsingType: 4usize, properties: properties];
        if data.is_null() {
            return None;
        }
        let length: usize = msg_send![data, length];
        let bytes: *const u8 = msg_send![data, bytes];
        Some(std::slice::from_raw_parts(bytes, length).to_vec())
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn the_clipping_view_has_its_own_hit_test() {
        let class = clip_class();
        assert!(std::ptr::eq(class, clip_class()));
        let hit_test = objc2::sel!(hitTest:);
        let own = class.instance_method(hit_test).unwrap();
        let view = objc2::class!(NSView).instance_method(hit_test).unwrap();
        assert!(!std::ptr::eq(own, view));
        assert!(std::ptr::eq(
            class.superclass().unwrap(),
            objc2::class!(NSView)
        ));
    }
}
