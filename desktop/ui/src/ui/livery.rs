//! GPUI renderer and texture cache for Cloud Computer Space liveries (涂装).
//!
//! Rasterizes each Space's deterministic [`LiverySpec`] via
//! [`crate::workspace::cloud::livery::rasterize_livery`] into a 2x HiDPI
//! `Arc<RenderImage>` backed by a bounded thread-local LRU cache, so repainting
//! headers, ADE composer place trays, `MachineMark` patches, Place menu chips,
//! and Settings swatches is a single cached GPU blit.
use crate::workspace::cloud::livery::{
    LiveryFamily, LiveryPaintOptions, LiverySpec, LiveryStarMember, rasterize_livery,
};
use gpui::{prelude::*, *};
use crate::ui::media::DrawnImages;
use std::{cell::RefCell, sync::Arc, time::Duration};

const MAX_CACHE_ENTRIES: usize = 48;
const MAX_CACHE_BYTES: usize = 16 * 1024 * 1024;

/// Convert `[r, g, b]` + `alpha` into a GPUI `Rgba`.
pub fn livery_rgba(rgb: [u8; 3], alpha: f32) -> Rgba {
    Rgba {
        r: rgb[0] as f32 / 255.0,
        g: rgb[1] as f32 / 255.0,
        b: rgb[2] as f32 / 255.0,
        a: alpha,
    }
}

/// Frosted solid-tinted decal ("plate") tokens that keep controls and member
/// faces legible over any livery. In dark mode only the plates switch to dark;
/// the underlying livery paint never shifts color.
#[derive(Clone, Debug)]
pub struct LiveryPlate {
    pub bg: Rgba,
    pub solid: Rgba,
    pub edge: Rgba,
    pub shadow: Vec<BoxShadow>,
}

pub fn livery_plate(dark: bool) -> LiveryPlate {
    if dark {
        LiveryPlate {
            bg: Rgba { r: 28. / 255., g: 28. / 255., b: 30. / 255., a: 0.90 },
            solid: Rgba { r: 28. / 255., g: 28. / 255., b: 30. / 255., a: 1.0 },
            edge: Rgba { r: 1.0, g: 1.0, b: 1.0, a: 0.12 },
            shadow: vec![BoxShadow {
                color: hsla(0., 0., 0., 0.28),
                offset: point(px(0.), px(1.)),
                blur_radius: px(3.),
                spread_radius: px(0.),
                inset: false,
            }],
        }
    } else {
        LiveryPlate {
            bg: Rgba { r: 252. / 255., g: 252. / 255., b: 252. / 255., a: 0.93 },
            solid: Rgba { r: 252. / 255., g: 252. / 255., b: 252. / 255., a: 1.0 },
            edge: Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.11 },
            shadow: vec![BoxShadow {
                color: hsla(0., 0., 0., 0.16),
                offset: point(px(0.), px(1.)),
                blur_radius: px(3.),
                spread_radius: px(0.),
                inset: false,
            }],
        }
    }
}

thread_local! {
    /// Drawn liveries for reuse; the ones it lets go of go back to GPUI on the
    /// next paint (`DrawnImages`).
    static CACHE: RefCell<DrawnImages<String>> =
        RefCell::new(DrawnImages::new(MAX_CACHE_ENTRIES, MAX_CACHE_BYTES));
}

fn quantized_width(w: f32) -> u32 {
    let clamped = w.max(1.0);
    if clamped <= 96.0 {
        clamped.round() as u32
    } else {
        ((clamped / 16.0).round() as u32 * 16).max(16)
    }
}

#[allow(clippy::too_many_arguments)]
fn cache_key(
    spec: LiverySpec,
    w: u32,
    h: u32,
    members: &[LiveryStarMember],
    activity_buckets: &[f32],
    free_span: Option<(f32, f32)>,
    preview_mode: bool,
    edge_scrim: bool,
) -> String {
    use std::fmt::Write as _;
    let mut key = format!(
        "{}:{}:{w}x{h}:{}",
        spec.family.key(),
        spec.seed,
        u8::from(edge_scrim)
    );
    match spec.family {
        LiveryFamily::Stars => {
            key.push('|');
            for m in members {
                let _ = write!(
                    key,
                    "{}:{}{},",
                    m.id,
                    u8::from(m.here),
                    u8::from(m.working)
                );
            }
            if let Some((l, r)) = free_span {
                let _ = write!(key, "|{}-{}", l.round() as i32, r.round() as i32);
            }
        }
        LiveryFamily::Signal => {
            let _ = write!(key, "|{}|", if preview_mode { 'p' } else { 'l' });
            for &v in activity_buckets {
                let _ = write!(key, "{},", (v * 20.0).round() as i32);
            }
        }
        _ => {}
    }
    key
}

#[allow(clippy::too_many_arguments)]
fn render_cached(
    spec: LiverySpec,
    logical_w: u32,
    logical_h: u32,
    members: &[LiveryStarMember],
    activity_buckets: &[f32],
    free_span: Option<(f32, f32)>,
    preview_mode: bool,
    edge_scrim: bool,
) -> Option<Arc<RenderImage>> {
    let key = cache_key(
        spec,
        logical_w,
        logical_h,
        members,
        activity_buckets,
        free_span,
        preview_mode,
        edge_scrim,
    );
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.get_or_draw(key, || {
            let opt = LiveryPaintOptions {
                members,
                activity_buckets,
                free_span,
                preview_mode,
                edge_scrim,
            };
            let raster = rasterize_livery(spec, logical_w, logical_h, &opt);
            let buf = image::RgbaImage::from_raw(
                raster.pixel_width,
                raster.pixel_height,
                raster.bgra,
            )?;
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
        })
    })
}

/// Corner radii specification for [`LiverySurface`].
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveryCorners {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl LiveryCorners {
    pub fn all(r: f32) -> Self {
        Self {
            top_left: r,
            top_right: r,
            bottom_right: r,
            bottom_left: r,
        }
    }

    pub fn top(r: f32) -> Self {
        Self {
            top_left: r,
            top_right: r,
            bottom_right: 0.0,
            bottom_left: 0.0,
        }
    }

    fn to_gpui(self) -> Corners<Pixels> {
        Corners {
            top_left: px(self.top_left),
            top_right: px(self.top_right),
            bottom_right: px(self.bottom_right),
            bottom_left: px(self.bottom_left),
        }
    }
}

/// Full-bleed or fixed-size GPUI element painting a cached Space livery texture.
#[derive(IntoElement)]
pub struct LiverySurface {
    spec: LiverySpec,
    corners: LiveryCorners,
    members: Vec<LiveryStarMember>,
    activity_buckets: Vec<f32>,
    free_span_ratio: Option<(f32, f32)>,
    preview_mode: bool,
    edge_scrim: bool,
    twinkle: bool,
    fixed_size: Option<(f32, f32)>,
    inner_border: bool,
}

impl LiverySurface {
    pub fn new(spec: LiverySpec) -> Self {
        Self {
            spec,
            corners: LiveryCorners::default(),
            members: Vec::new(),
            activity_buckets: Vec::new(),
            free_span_ratio: None,
            preview_mode: false,
            edge_scrim: false,
            twinkle: false,
            fixed_size: None,
            inner_border: false,
        }
    }

    pub fn rounded(mut self, radius: f32) -> Self {
        self.corners = LiveryCorners::all(radius);
        self
    }

    pub fn rounded_top(mut self, radius: f32) -> Self {
        self.corners = LiveryCorners::top(radius);
        self
    }

    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.fixed_size = Some((width, height));
        self
    }

    pub fn members(mut self, members: Vec<LiveryStarMember>) -> Self {
        self.members = members;
        self
    }

    pub fn activity_buckets(mut self, buckets: Vec<f32>) -> Self {
        self.activity_buckets = buckets;
        self
    }

    /// Fractional `(start, end)` open span for `stars` constellation layout.
    pub fn free_span_ratio(mut self, start: f32, end: f32) -> Self {
        self.free_span_ratio = Some((start, end));
        self
    }

    pub fn preview_mode(mut self, preview: bool) -> Self {
        self.preview_mode = preview;
        self
    }

    /// Feather-soft edge scrim under bare text & user avatars on banner surfaces.
    pub fn edge_scrim(mut self, enabled: bool) -> Self {
        self.edge_scrim = enabled;
        self
    }

    /// Animate twinkling working stars on live `stars` banners.
    pub fn twinkle(mut self, twinkle: bool) -> Self {
        self.twinkle = twinkle;
        self
    }

    /// Subtle `0.5px` dark inner frame (used on chips, patches, and swatches).
    pub fn inner_border(mut self, show: bool) -> Self {
        self.inner_border = show;
        self
    }
}

impl RenderOnce for LiverySurface {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let spec = self.spec;
        let corners = self.corners;
        let members = self.members;
        let activity_buckets = self.activity_buckets;
        let free_span_ratio = self.free_span_ratio;
        let preview_mode = self.preview_mode;
        let edge_scrim = self.edge_scrim;
        let fixed_size = self.fixed_size;

        // Precompute twinkling stars when we know approximate banner width or fixed size.
        let show_twinkle = self.twinkle
            && spec.family == LiveryFamily::Stars
            && !crate::platform::accessibility::reduce_motion()
            && members.iter().any(|m| m.working);

        let paint = canvas(
            |_, _, _| {},
            move |bounds, _, window, cx| {
                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);
                if w < 1.0 || h < 1.0 {
                    return;
                }
                let qw = quantized_width(w);
                let qh = h.round().max(1.0) as u32;
                let free_span = free_span_ratio.map(|(s, e)| (qw as f32 * s, qw as f32 * e));
                if let Some(cached) = render_cached(
                    spec,
                    qw,
                    qh,
                    &members,
                    &activity_buckets,
                    free_span,
                    preview_mode,
                    edge_scrim,
                ) {
                    let _ = window.paint_image(
                        bounds,
                        bounds,
                        corners.to_gpui(),
                        cached,
                        0,
                        false,
                    );
                }
                CACHE.with(|cache| cache.borrow_mut().release(Some(window), cx));
            },
        )
        .size_full();

        let mut root = div().relative().overflow_hidden();
        root = match fixed_size {
            Some((w, h)) => root.flex_none().w(px(w)).h(px(h)),
            None => root.size_full(),
        };
        if corners.top_left > 0.0 || corners.bottom_left > 0.0 {
            root = root
                .rounded_tl(px(corners.top_left))
                .rounded_tr(px(corners.top_right))
                .rounded_br(px(corners.bottom_right))
                .rounded_bl(px(corners.bottom_left));
        }
        root = root.child(paint);

        if show_twinkle {
            // Subtle breathing star-glint overlay centered in the open sky band.
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(7.))
                            .rounded_full()
                            .bg(Rgba {
                                r: 1.0,
                                g: 0.94,
                                b: 0.72,
                                a: 0.72,
                            })
                            .with_animation(
                                SharedString::from(format!("livery-twinkle-{}", spec.seed)),
                                Animation::new(Duration::from_millis(2200)).repeat(),
                                |d, delta| {
                                    let pulse = (delta * std::f32::consts::TAU).sin() * 0.5 + 0.5;
                                    d.opacity(0.25 + 0.75 * pulse)
                                },
                            ),
                    ),
            );
        }

        if self.inner_border {
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_tl(px(corners.top_left))
                    .rounded_tr(px(corners.top_right))
                    .rounded_br(px(corners.bottom_right))
                    .rounded_bl(px(corners.bottom_left))
                    .border(px(0.5))
                    .border_color(Rgba {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 0.22,
                    }),
            );
        }
        root
    }
}

#[cfg(test)]
mod component_tests {
    use super::*;
    use core::prelude::v1::test;
    use gpui::TestAppContext;

    struct Banner;
    impl Render for Banner {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(LiverySurface::new(LiverySpec {
                family: LiveryFamily::Topo,
                seed: 7,
            }))
        }
    }

    /// Dragging a window through many widths draws a livery per width; the
    /// ones the cache lets go of go back to GPUI instead of staying in the
    /// atlas for the life of the app.
    #[gpui::test]
    fn liveries_drawn_while_resizing_are_released(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|_, _| Banner);
        let widths = (0..80).map(|step| 120. + 16. * step as f32);
        for width in widths {
            cx.simulate_resize(size(px(width), px(40.)));
            cx.run_until_parked();
        }
        let (kept, waiting) = CACHE.with(|cache| {
            let cache = cache.borrow();
            (cache.len(), cache.waiting())
        });
        // 80 widths drawn, so some were let go of.
        assert!(kept > 0 && kept < 80 && kept <= MAX_CACHE_ENTRIES, "kept {kept}");
        assert_eq!(waiting, 0, "every livery let go of was handed back");
    }
}
