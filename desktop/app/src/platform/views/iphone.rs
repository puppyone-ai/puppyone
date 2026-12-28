//! Desktop presentation adapter. Test windows use the explicit sample source
//! instead of launching applications or reading WindowServer content.
use crate::platform::iphone_mirroring as native;
pub(crate) use native::{Capture, Frame, State};

pub(crate) fn available() -> bool {
    !cfg!(test) && native::available()
}

pub(crate) fn activate() {
    if available() {
        native::activate();
    }
}

#[cfg(target_os = "macos")]
use gpui::{Bounds, ContentMask, PathBuilder, Pixels, Window, canvas, point, prelude::*, px, size};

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

pub(crate) fn surface(frame: &Frame, _background: gpui::Rgba) -> gpui::AnyElement {
    #[cfg(target_os = "macos")]
    {
        let frame = frame.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let Some(fit) = fit(bounds, frame.aperture, window.scale_factor()) else {
                    return;
                };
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
