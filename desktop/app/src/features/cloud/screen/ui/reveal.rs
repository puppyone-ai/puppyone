//! Only the veil moves. The remote surface stays in its original GPU layer.
use crate::ui::media::render_image_from_bgra;
use gpui::{prelude::*, *};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const DURATION: Duration = Duration::from_millis(420);
const EDGE: u32 = 192;

pub(crate) struct Reveal {
    started: Instant,
    #[cfg(feature = "dev-capture")]
    sample: Option<f32>,
    origin: (f32, f32),
    veil: Rgba,
    mask: Arc<RenderImage>,
}

// One small texture per takeover, not a copy or blur of every video frame.
// A soft, slightly uneven edge avoids a mechanical circular wipe.
fn coverage(x: f32, y: f32) -> f32 {
    let drift =
        0.046 * (6. * x + 3. * y).sin() * (5. * y - x).cos() + 0.021 * (12. * y - 7. * x).sin();
    let t = ((x.hypot(y) + drift - 0.36) / 0.56).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Reveal {
    pub(crate) fn new(origin: (f32, f32), veil: Rgba) -> Self {
        let channel = |v: f32| (255. * v).round() as u8;
        let [b, g, r] = [veil.b, veil.g, veil.r].map(channel);
        let unit = |i| 2. * i as f32 / (EDGE - 1) as f32 - 1.;
        let mut bytes = Vec::with_capacity((EDGE * EDGE * 4) as usize);
        for y in 0..EDGE {
            for x in 0..EDGE {
                bytes.extend_from_slice(&[b, g, r, channel(veil.a * coverage(unit(x), unit(y)))]);
            }
        }
        let mask = render_image_from_bgra(EDGE, EDGE, bytes, 0).expect("square veil texture");
        Self {
            started: Instant::now(),
            #[cfg(feature = "dev-capture")]
            sample: None,
            origin,
            veil,
            mask,
        }
    }

    #[cfg(feature = "dev-capture")]
    pub(crate) fn sample(percent: u8) -> Self {
        let mut veil = Self::new((0.32, 0.58), crate::theme::screen_veil());
        veil.sample = Some(f32::from(percent) / 100.);
        veil
    }

    pub(crate) fn release(self, cx: &mut App) {
        cx.drop_image(self.mask, None);
    }

    pub(crate) fn element(&self, cx: &App) -> Option<AnyElement> {
        #[cfg(feature = "dev-capture")]
        if let Some(t) = self.sample {
            return Some(self.frame(t, false));
        }
        if cx.reduce_motion() {
            return None;
        }
        let progress = self.started.elapsed().as_secs_f32() / DURATION.as_secs_f32();
        (progress < 1.).then(|| self.frame(progress, true))
    }

    fn frame(&self, progress: f32, animate: bool) -> AnyElement {
        let (x, y) = self.origin;
        let veil = self.veil;
        let mask = self.mask.clone();
        let t = progress.clamp(0., 1.);
        let fog = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                if animate {
                    window.request_animation_frame();
                }
                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);
                let center = bounds.origin + point(px(w * x), px(h * y));
                let far = (w * x.max(1. - x)).hypot(h * y.max(1. - y));
                let radius = px((far * (0.04 + 1.78 * (1. - (1. - t).powi(2)))).max(1.));
                let texture = Bounds::new(
                    center - point(radius, radius),
                    size(radius * 2., radius * 2.),
                );
                // Keep two texels of solid veil outside the clip. Bilinear sampling
                // at the atlas tile edge would otherwise pull in a bright seam.
                let inset = radius * (4. / EDGE as f32);
                let visible = bounds.intersect(&Bounds::from_corners(
                    texture.origin + point(inset, inset),
                    texture.bottom_right() - point(inset, inset),
                ));
                // Four disjoint fills continue the opaque edge of the texture.
                let mut band = |left, top, right, bottom| {
                    if right > left && bottom > top {
                        window.paint_quad(fill(
                            Bounds::from_corners(point(left, top), point(right, bottom)),
                            veil,
                        ));
                    }
                };
                band(bounds.left(), bounds.top(), bounds.right(), visible.top());
                band(
                    bounds.left(),
                    visible.bottom(),
                    bounds.right(),
                    bounds.bottom(),
                );
                band(
                    bounds.left(),
                    visible.top(),
                    visible.left(),
                    visible.bottom(),
                );
                band(
                    visible.right(),
                    visible.top(),
                    bounds.right(),
                    visible.bottom(),
                );
                window.with_content_mask(Some(ContentMask { bounds: visible }), |window| {
                    let _ =
                        window.paint_image(texture, texture, Corners::default(), mask, 0, false);
                });
            },
        );
        // GPUI applies element opacity on the parent, not inside a canvas.
        div()
            .absolute()
            .inset_0()
            .opacity(1. - t * t)
            .child(fog.size_full())
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/cloud/unit/po_app/cloud/screen/ui/reveal.rs"]
mod unit_tests;
