//! Desktop presentation adapter. Test windows use the explicit sample source
//! instead of launching applications or reading WindowServer content.
use crate::platform::attached_devices::iphone_mirroring as native;
pub(crate) use native::{
    Capture, Delivery, Frame, Gesture, Navigation, Permissions, State, permissions, request_grant,
    resume_after_restart,
};

pub(crate) fn available() -> bool {
    !cfg!(test) && native::available()
}

pub(crate) fn phone_shaped(frame: &Frame) -> bool {
    #[cfg(target_os = "macos")]
    {
        frame.aperture.phone_shape
    }
    #[cfg(not(target_os = "macos"))]
    match *frame {}
}

/// A small copy of a frame, cut to the phone's own screen, for the page with
/// every device while nothing is mirrored. A setup window has none.
pub(crate) fn still(frame: &Frame) -> Option<super::screen::ScreenSurface> {
    #[cfg(target_os = "macos")]
    {
        const WIDTH: u32 = 360;
        let area = frame.aperture;
        if !area.phone_shape {
            return None;
        }
        let (w, h, bgra) =
            crate::platform::videotoolbox::pixel_buffer_to_pixels(&frame.pixels, true)?;
        let whole = image::RgbaImage::from_raw(w, h, bgra)?;
        let phone = image::imageops::crop_imm(
            &whole,
            area.left as u32,
            area.top as u32,
            area.width as u32,
            area.height as u32,
        )
        .to_image();
        let height = (WIDTH as u64 * phone.height() as u64 / phone.width().max(1) as u64) as u32;
        let small = image::imageops::thumbnail(&phone, WIDTH, height.max(1));
        super::screen::ScreenSurface::from_bgra_frame(crate::platform::screen::ScreenFrame {
            width: small.width(),
            height: small.height(),
            bgra: small.into_raw(),
        })
    }
    #[cfg(not(target_os = "macos"))]
    match *frame {}
}

/// Use the visible screen proportions so the controls stay beside the image
/// even when the drawer is much wider than the phone.
pub(crate) fn aspect_ratio(frame: &Frame) -> f32 {
    #[cfg(target_os = "macos")]
    {
        let area = frame.aperture;
        area.width.max(1) as f32 / area.height.max(1) as f32
    }
    #[cfg(not(target_os = "macos"))]
    match *frame {}
}

/// A sample phone for tests and captures, which never open the real one.
#[cfg(any(test, feature = "dev-capture"))]
pub(crate) struct TestPhone(pub State, pub Option<Frame>);
#[cfg(any(test, feature = "dev-capture"))]
impl gpui::Global for TestPhone {}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestGestures(pub Vec<Gesture>);
#[cfg(test)]
impl gpui::Global for TestGestures {}

// Startup only observes. Entering the phone always checks the live process
// again, even when the previous snapshot reported both grants.
#[cfg(any(test, feature = "dev-capture"))]
pub(crate) struct TestGrants(pub Permissions, pub bool);
#[cfg(any(test, feature = "dev-capture"))]
impl gpui::Global for TestGrants {}

struct Preflight {
    initial: Permissions,
    resume: u64,
}
impl gpui::Global for Preflight {}

pub(crate) fn preflight(cx: &mut gpui::App) {
    if available() {
        cx.set_global(Preflight {
            initial: permissions(),
            resume: native::take_resume(),
        });
    }
}

pub(crate) fn take_resume(scope: impl FnOnce(&gpui::App) -> u64, cx: &mut gpui::App) -> bool {
    if !cx.has_global::<Preflight>() {
        return false;
    }
    let state = cx.global_mut::<Preflight>();
    let intent = std::mem::take(&mut state.resume);
    intent != 0 && state.initial.ready() && intent == scope(cx) && permissions().ready()
}

// Called on a worker only after returning from Settings. A cached denial in
// the GUI process must not trap the user in a loop of opening Settings.
// The helper is this bundle's executable and exits before single-instance
// forwarding, AppKit initialization, or any permission request.
pub(crate) fn ready_after_restart() -> bool {
    if !cfg!(target_os = "macos") || cfg!(test) {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    crate::platform::process::command(exe)
        .arg(native::PERMISSION_PROBE)
        .output()
        .is_ok_and(|result| {
            result.status.success() && result.stdout == b"screen=true control=true\n"
        })
}

use gpui::{Bounds, Pixels, Point, ScrollWheelEvent, TouchPhase, px};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, PartialEq)]
struct Target {
    screen: Bounds<Pixels>,
    source: Bounds<Pixels>,
    generation: u64,
    phone: bool,
}

impl Target {
    fn home_edge(self, p: Point<Pixels>) -> bool {
        let b = self.screen;
        self.phone
            && b.bottom() - p.y <= (b.size.height * 0.04).min(px(22.))
            && (p.x - b.center().x).abs() < b.size.width * 0.28
    }

    fn hit(self, p: Point<Pixels>) -> bool {
        let b = self.screen;
        if !b.contains(&p) {
            return false;
        }
        // Reject the drawer fill painted over the four cutouts, including
        // the curved portion of the continuous corner.
        let r = f32::from(b.size.width.min(b.size.height)) * if self.phone { 0.19 } else { 0.04 };
        let x = f32::from((p.x - b.left()).min(b.right() - p.x));
        let y = f32::from((p.y - b.top()).min(b.bottom() - p.y));
        if x >= r || y >= r {
            return true;
        }
        let curve = |t: f32| t * t * (0.81 + 0.19 * t);
        let (mut lo, mut hi) = (0., 1.);
        for _ in 0..12 {
            let mid = (lo + hi) * 0.5;
            if r * curve(mid) < x {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        y >= r * curve(1. - lo)
    }

    fn normalize(self, delta: Point<Pixels>) -> (f64, f64) {
        (
            (delta.x / self.source.size.width) as f64,
            (delta.y / self.source.size.height) as f64,
        )
    }

    fn command(self, gesture: Gesture, p: Point<Pixels>, delta: Point<Pixels>) -> Command {
        Command {
            gesture,
            generation: self.generation,
            at: self.normalize(p - self.source.origin),
            delta: self.normalize(delta),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Command {
    gesture: Gesture,
    generation: u64,
    at: (f64, f64),
    delta: (f64, f64),
}
impl Command {
    #[cfg(test)]
    pub fn record(self, cx: &mut gpui::App) {
        cx.default_global::<TestGestures>().0.push(self.gesture);
    }

    pub fn send(self, capture: &Capture) -> Delivery {
        capture.send(self.generation, self.gesture, self.at, self.delta)
    }
}

#[derive(Clone, Copy)]
struct Press {
    target: Target,
    start: Point<Pixels>,
    last: Point<Pixels>,
    dragging: bool,
    started: std::time::Instant,
    clicks: u8,
    edge: bool,
    last_motion: std::time::Instant,
}

#[derive(Clone, Copy)]
struct Zoom {
    scale: f32,
    offset: Point<f32>,
    generation: u64,
}

#[cfg(target_os = "macos")]
impl Zoom {
    fn apply(self, screen: Bounds<Pixels>, source: Bounds<Pixels>) -> Bounds<Pixels> {
        let offset = gpui::point(
            screen.size.width * self.offset.x,
            screen.size.height * self.offset.y,
        );
        Bounds::new(
            screen.origin + (source.origin - screen.origin) * self.scale - offset,
            source.size.map(|dimension| dimension * self.scale),
        )
    }
}

#[derive(Default)]
pub(crate) struct Pointer {
    painted: Rc<Cell<Option<Target>>>,
    press: Option<Press>,
    scrolling: Option<Target>,
    hovered: Rc<Cell<bool>>,
    zoom: Option<Zoom>,
}

impl Pointer {
    pub fn navigate(&mut self, action: Navigation) -> Option<Command> {
        let target = self.painted.get().filter(|t| t.phone)?;
        self.press = None;
        self.scrolling = None;
        Some(target.command(
            Gesture::Navigate(action),
            target.screen.center(),
            Point::default(),
        ))
    }

    pub fn swipe(
        &mut self,
        (action, generation, x, y): (Navigation, u64, f64, f64),
    ) -> Option<Command> {
        let t = self.painted.get()?;
        if !self.hovered.get()
            || t.generation != generation
            || !t.hit(gpui::point(px(x as f32), px(y as f32)))
        {
            return None;
        }
        self.navigate(action)
    }

    pub fn zoomed(&self) -> bool {
        self.zoom.is_some_and(|z| {
            self.painted
                .get()
                .is_some_and(|t| t.generation == z.generation)
        })
    }

    pub fn reset_zoom(&mut self) {
        self.zoom = None;
        self.press = None;
        self.scrolling = None;
    }

    // Pinching magnifies the preview around the cursor. The exact transform
    // used for painting is also used to map every subsequent click.
    pub fn pinch(&mut self, e: &gpui::PinchEvent) -> bool {
        let Some(t) = self.painted.get().filter(|t| t.phone && t.hit(e.position)) else {
            return false;
        };
        if !e.delta.is_finite() || e.delta == 0. {
            return false;
        }
        let old = self
            .zoom
            .filter(|z| z.generation == t.generation)
            .unwrap_or(Zoom {
                scale: 1.,
                offset: Point::default(),
                generation: t.generation,
            });
        let scale = (old.scale * (1. + e.delta)).clamp(1., 4.);
        let ratio = scale / old.scale;
        let anchor = e.position - t.screen.origin;
        let axis =
            |offset: f32, pos: f32| (offset * ratio + pos * (ratio - 1.)).clamp(0., scale - 1.);
        self.reset_zoom();
        if scale > 1.001 {
            self.zoom = Some(Zoom {
                generation: t.generation,
                scale,
                offset: gpui::point(
                    axis(old.offset.x, anchor.x / t.screen.size.width),
                    axis(old.offset.y, anchor.y / t.screen.size.height),
                ),
            });
        }
        true
    }

    pub fn down(&mut self, p: Point<Pixels>, clicks: usize) -> bool {
        self.press = self.painted.get().filter(|t| t.hit(p)).map(|target| Press {
            target,
            start: p,
            last: p,
            dragging: false,
            started: std::time::Instant::now(),
            clicks: if clicks == 2 { 2 } else { 1 },
            edge: false,
            last_motion: std::time::Instant::now(),
        });
        self.press.is_some()
    }

    pub fn motion(&mut self, p: Point<Pixels>) -> Option<Command> {
        let press = self.press.as_mut()?;
        if self.painted.get() != Some(press.target) {
            self.press = None;
            return None;
        }
        if !press.target.hit(p) {
            return self.up(None);
        }
        let delta = p - press.last;
        if !press.dragging
            && !press.edge
            && self.zoom.is_none()
            && press.target.home_edge(press.start)
            && -delta.y >= px(4.)
            && -delta.y > delta.x.abs()
        {
            press.edge = true;
        }
        if press.edge {
            if delta.x.abs().max(delta.y.abs()) >= px(2.) {
                press.last = p;
                press.last_motion = std::time::Instant::now();
            }
            return None;
        }
        let gesture = if press.dragging {
            Gesture::Change
        } else {
            if f32::from(delta.x).hypot(f32::from(delta.y)) < 4. {
                return None;
            }
            press.dragging = true;
            Gesture::Begin
        };
        press.last = p;
        Some(press.target.command(gesture, press.start, delta))
    }

    pub fn up(&mut self, p: Option<Point<Pixels>>) -> Option<Command> {
        let press = self.press.take()?;
        if self.painted.get() != Some(press.target) {
            return None;
        }
        let inside = p.filter(|p| press.target.hit(*p));
        if press.edge {
            let delta = inside? - press.start;
            if -delta.y < px(32.) || -delta.y < delta.x.abs() {
                return None;
            }
            return self.navigate(if press.last_motion.elapsed().as_millis() >= 300 {
                Navigation::Switcher
            } else {
                Navigation::Home
            });
        }
        let gesture = if press.dragging {
            if inside.is_some() {
                Gesture::End
            } else {
                Gesture::Cancel
            }
        } else {
            let delta = inside? - press.start;
            if f32::from(delta.x).hypot(f32::from(delta.y)) >= 4. {
                return None;
            }
            Gesture::Tap {
                hold_ms: press.started.elapsed().as_millis().min(u32::MAX as u128) as u32,
                count: press.clicks,
            }
        };
        Some(press.target.command(gesture, press.start, Point::default()))
    }

    pub fn scroll(&mut self, e: &ScrollWheelEvent) -> Option<Command> {
        let target = self.painted.get().filter(|t| t.hit(e.position))?;
        // A gesture started over the prior frame cannot scroll a replacement.
        if e.touch_phase != TouchPhase::Started
            && self.scrolling.is_some_and(|start| start != target)
        {
            if matches!(e.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                self.scrolling = None;
            }
            return None;
        }
        let gesture = match e.touch_phase {
            TouchPhase::Started => {
                self.scrolling = Some(target);
                Gesture::Begin
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.scrolling = None;
                if e.touch_phase == TouchPhase::Ended {
                    Gesture::End
                } else {
                    Gesture::Cancel
                }
            }
            TouchPhase::Moved if self.scrolling.is_some() => Gesture::Change,
            TouchPhase::Moved => Gesture::Wheel,
        };
        let mut delta = e.delta.pixel_delta(px(32.));
        if e.modifiers.shift && delta.x == px(0.) {
            std::mem::swap(&mut delta.x, &mut delta.y);
        }
        if matches!(gesture, Gesture::End | Gesture::Cancel) {
            delta = Point::default();
        }
        Some(target.command(gesture, e.position, delta))
    }
}

#[cfg(target_os = "macos")]
use gpui::{ContentMask, PathBuilder, Window, canvas, point, prelude::*, size};

#[cfg(target_os = "macos")]
struct Fit {
    screen: Bounds<Pixels>,
    source: Bounds<Pixels>,
}

#[cfg(target_os = "macos")]
fn fit(bounds: Bounds<Pixels>, area: native::Aperture, density: f32) -> Option<Fit> {
    let (w, h) = (area.width as f32, area.height as f32);
    let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let scale = (bw / w).min(bh / h);
    // Avoid a second resampling pass when the source already fits at
    // almost exactly one physical pixel per captured pixel.
    let scale = if (1.0..=1.04).contains(&(scale * density)) {
        1. / density
    } else {
        scale
    };
    if w == 0. || h == 0. || !scale.is_finite() || scale <= 0. || density <= 0. {
        return None;
    }
    // Snap the mask to physical pixels. GPUI rounds surface bounds but expands
    // fractional clip edges, which can otherwise reveal a hairline of chrome.
    let snap = |v: f32| px((v * density).round() / density);
    let x = f32::from(bounds.left()) + (bw - w * scale) / 2.;
    let y = f32::from(bounds.top()) + (bh - h * scale) / 2.;
    let screen = Bounds::from_corners(
        point(snap(x), snap(y)),
        point(snap(x + w * scale), snap(y + h * scale)),
    );
    let source = Bounds {
        origin: point(
            screen.left() - px(area.left as f32 * scale),
            screen.top() - px(area.top as f32 * scale),
        ),
        size: size(
            px(area.source.0 as f32 * scale),
            px(area.source.1 as f32 * scale),
        ),
    };
    Some(Fit { screen, source })
}

#[cfg(target_os = "macos")]
fn blend_corners(window: &mut Window, screen: Bounds<Pixels>, phone: bool, background: gpui::Rgba) {
    // The NV12 surface has no alpha channel. Only cover the four cutouts
    // with the enclosing drawer's current fill, including on theme changes.
    // Match the continuous corners of the phone instead of a circular arc.
    let short = f32::from(screen.size.width.min(screen.size.height));
    let r = short * if phone { 0.19 } else { 0.04 };
    let c = r * 0.27;
    for (x, dx) in [(screen.left(), 1.), (screen.right(), -1.)] {
        for (y, dy) in [(screen.top(), 1.), (screen.bottom(), -1.)] {
            let at = |u: f32, v: f32| point(x + px(dx * u), y + px(dy * v));
            let mut corner = PathBuilder::fill();
            corner.move_to(at(-1., -1.));
            corner.line_to(at(r, -1.));
            corner.line_to(at(r, 0.));
            corner.cubic_bezier_to(at(0., r), at(c, 0.), at(0., c));
            corner.line_to(at(-1., r));
            corner.close();
            if let Ok(path) = corner.build() {
                window.paint_path(path, background);
            }
        }
    }
}

pub(crate) fn surface(
    frame: &Frame,
    _input: &Pointer,
    _background: gpui::Rgba,
) -> gpui::AnyElement {
    #[cfg(target_os = "macos")]
    {
        let frame = frame.clone();
        let painted = _input.painted.clone();
        let hovered = _input.hovered.clone();
        let zoom = _input.zoom.filter(|z| z.generation == frame.generation);
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                hovered.set(hitbox.is_hovered(window));
                let Some(mut fit) = fit(bounds, frame.aperture, window.scale_factor()) else {
                    painted.set(None);
                    return;
                };
                if let Some(zoom) = zoom {
                    fit.source = zoom.apply(fit.screen, fit.source);
                }
                painted.set(Some(Target {
                    screen: fit.screen,
                    source: fit.source,
                    generation: frame.generation,
                    phone: frame.aperture.phone_shape,
                }));
                window.with_content_mask(Some(ContentMask { bounds: fit.screen }), |window| {
                    window.paint_surface(fit.source, frame.pixels.clone());
                });
                blend_corners(window, fit.screen, frame.aperture.phone_shape, _background);
            },
        )
        .size_full()
        .into_any_element()
    }
    #[cfg(not(target_os = "macos"))]
    match *frame {}
}

#[cfg(all(test, target_os = "macos"))]
#[path = "../../../../../tests/regression/screen/unit/po_app/platform/views/iphone.rs"]
mod unit_tests;
