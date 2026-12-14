//! GPUI renderer and texture cache for Cloud Computer Space liveries (涂装).
//!
//! Each livery is one picture: rasterized once via
//! [`crate::workspace::cloud::livery::rasterize_livery`] at
//! [`LIVERY_CANVAS_WIDTH`] x the banner's height (2x HiDPI) and kept by the
//! app's picture store (`ui::media::pictures`). Every banner pastes it 1:1
//! and crops it, so resizing a window or dragging a pane only moves the
//! crop; nothing is painted again. Only a new height or new live data
//! (members, activity) asks for a new picture.
//!
//! Rasterising takes tens of milliseconds in a dev build, so it runs in the
//! background; until a new picture is ready, the last one of the same
//! livery and height is shown.
use crate::workspace::cloud::livery::{
    LIVERY_CANVAS_WIDTH, LiveryAnchor, LiveryFamily, LiveryPaintOptions, LiverySpec,
    LiveryStarMember, livery_anchor, livery_edge_scrim, rasterize_livery,
};
use gpui::{prelude::*, *};
use crate::ui::motion::{Loop, LoopExt};
use crate::ui::media::{
    pictures::{self, Picture, PictureKey},
    render_image_from_bgra,
};
use std::{sync::Arc, time::Duration};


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

/// What a picture is painted from: never the banner's width.
fn cache_key(
    spec: LiverySpec,
    h: u32,
    members: &[LiveryStarMember],
    activity_buckets: &[f32],
    preview_mode: bool,
) -> String {
    use std::fmt::Write as _;
    let mut key = format!("{}:{}:{h}", spec.family.key(), spec.seed);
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
        }
        LiveryFamily::Signal => {
            let _ = write!(key, "|{}|", if preview_mode { 'p' } else { 'l' });
            for &v in activity_buckets {
                let _ = write!(key, "{},", (v * 20.0).round() as i32);
            }
            let _ = write!(key, "|{}", members.iter().filter(|m| m.working).count());
        }
        _ => {}
    }
    key
}

/// What one livery picture is drawn from (owned, for a background job).
#[derive(Clone)]
struct Drawing {
    spec: LiverySpec,
    height: u32,
    members: Vec<LiveryStarMember>,
    activity_buckets: Vec<f32>,
    preview_mode: bool,
}

impl Drawing {
    fn key(&self) -> PictureKey {
        PictureKey::new(
            "livery",
            cache_key(
                self.spec,
                self.height,
                &self.members,
                &self.activity_buckets,
                self.preview_mode,
            ),
        )
    }

    /// The same livery at this height: shown while new live data is drawn.
    fn look(&self) -> PictureKey {
        PictureKey::new("livery-look", (self.spec, self.height, self.preview_mode))
    }

    fn rasterize(self) -> Option<Arc<RenderImage>> {
        let opt = LiveryPaintOptions {
            members: &self.members,
            activity_buckets: &self.activity_buckets,
            preview_mode: self.preview_mode,
        };
        let raster = rasterize_livery(self.spec, self.height, &opt);
        render_image_from_bgra(raster.pixel_width, raster.pixel_height, raster.bgra, 0)
    }
}

/// The livery picture for `drawing`, or, while it is drawn in the
/// background, the last picture of the same look.
fn livery_picture(
    drawing: Drawing,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let (look, key) = (drawing.look(), drawing.key());
    match pictures::picture_at(look, key, window, cx, || move || drawing.rasterize()) {
        Picture::Ready(image) => Some(image),
        Picture::Pending | Picture::Missing => None,
    }
}

/// Snaps a logical coordinate to the device pixel grid.
fn snap(v: f32, scale: f32) -> f32 {
    (v * scale).round() / scale
}

/// Where the picture lies so `bounds` shows it 1:1: centred, or against the
/// right edge (Signal). Only a banner wider than the picture stretches it.
fn picture_bounds(
    bounds: Bounds<Pixels>,
    picture_height: u32,
    anchor: LiveryAnchor,
    scale: f32,
) -> Bounds<Pixels> {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    let picture_w = (LIVERY_CANVAS_WIDTH as f32).max(w);
    let picture_h = picture_height as f32;
    let left = f32::from(bounds.origin.x);
    let left = match anchor {
        LiveryAnchor::Center => left + (w - picture_w) / 2.0,
        LiveryAnchor::End => left + w - picture_w,
    };
    let top = f32::from(bounds.origin.y) + (h - picture_h) / 2.0;
    Bounds::new(
        point(px(snap(left, scale)), px(snap(top, scale))),
        size(px(picture_w), px(picture_h)),
    )
}

/// The edge scrim over the banner's own width: linear bands between the
/// scrim's stops, edges on device pixels so bands meet without seams.
fn paint_edge_scrim(
    bounds: Bounds<Pixels>,
    spec: LiverySpec,
    corners: LiveryCorners,
    window: &mut Window,
) {
    let scrim = livery_edge_scrim(spec.family, spec.seed);
    let scale = window.scale_factor();
    let left = f32::from(bounds.origin.x);
    let w = f32::from(bounds.size.width);
    for pair in scrim.stops.windows(2) {
        let ((u0, a0), (u1, a1)) = (pair[0], pair[1]);
        if a0 <= 0.0 && a1 <= 0.0 {
            continue;
        }
        let x0 = snap(left + w * u0, scale);
        let x1 = snap(left + w * u1, scale);
        if x1 <= x0 {
            continue;
        }
        let band = Bounds::new(
            point(px(x0), bounds.origin.y),
            size(px(x1 - x0), bounds.size.height),
        );
        let first = u0 <= 0.0;
        let last = u1 >= 1.0;
        let radii = Corners {
            top_left: px(if first { corners.top_left } else { 0.0 }),
            bottom_left: px(if first { corners.bottom_left } else { 0.0 }),
            top_right: px(if last { corners.top_right } else { 0.0 }),
            bottom_right: px(if last { corners.bottom_right } else { 0.0 }),
        };
        window.paint_quad(
            fill(
                band,
                linear_gradient(
                    90.,
                    linear_color_stop(livery_rgba(scrim.veil, a0), 0.),
                    linear_color_stop(livery_rgba(scrim.veil, a1), 1.),
                ),
            )
            .corner_radii(radii),
        );
    }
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
                let height = h.round().max(1.0) as u32;
                let drawing = Drawing {
                    spec,
                    height,
                    members,
                    activity_buckets,
                    preview_mode,
                };
                if let Some(image) = livery_picture(drawing, window, cx) {
                    let anchor = livery_anchor(spec.family);
                    let image_bounds =
                        picture_bounds(bounds, height, anchor, window.scale_factor());
                    let _ = window.paint_image(
                        bounds,
                        image_bounds,
                        corners.to_gpui(),
                        image,
                        0,
                        false,
                    );
                }
                if edge_scrim {
                    paint_edge_scrim(bounds, spec, corners, window);
                }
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
                            .looping(
                                SharedString::from(format!("livery-twinkle-{}", spec.seed)),
                                Loop::breathe(Duration::from_millis(2200)),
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

    /// Dragging a window through many widths paints no new livery: one
    /// picture per height, pasted and cropped at every width.
    #[gpui::test]
    fn resizing_a_banner_paints_no_new_livery(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|_, _| Banner);
        cx.run_until_parked();
        for step in 0..80 {
            cx.simulate_resize(size(px(120. + 7. * step as f32), px(40.)));
            cx.run_until_parked();
        }
        let census = cx.update(|_, cx| pictures::census(cx));
        assert_eq!((census.running, census.queued), (0, 0));
        // The window's first height and the 40 pt it was resized to.
        assert_eq!((census.kept, census.places), (2, 2), "{census:?}");
    }

    /// The picture lies centred (or against the right edge for Signal) so a
    /// banner shows it 1:1, on device pixels.
    #[test]
    fn banners_crop_the_picture_without_scaling_it() {
        let bounds = Bounds::new(point(px(100.5), px(20.)), size(px(401.), px(48.)));
        let centred = picture_bounds(bounds, 48, LiveryAnchor::Center, 2.0);
        assert_eq!(centred.size, size(px(LIVERY_CANVAS_WIDTH as f32), px(48.)));
        assert_eq!(centred.origin, point(px(100.5 + (401. - 960.) / 2.), px(20.)));
        let end = picture_bounds(bounds, 48, LiveryAnchor::End, 2.0);
        assert_eq!(end.origin.x + end.size.width, bounds.origin.x + bounds.size.width);
        // Wider than the picture: stretched to cover, never a gap.
        let wide = Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(48.)));
        assert_eq!(picture_bounds(wide, 48, LiveryAnchor::Center, 2.0), wide);
    }
}
