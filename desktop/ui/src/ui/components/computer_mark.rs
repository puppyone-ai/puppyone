//! The ADE retro computer family (`ade-drawer-cleanup/v1.html`, Direction B —
//! "统一画法：名人的外形，通用款的画法"):
//!
//! 12 iconic Hall-of-Fame computer silhouettes (`MacBook`, `AppleII`, `Lisa`,
//! `Mac1984`, `NextCube`, `IMacG3`, `IMacG4`, `MacPro13`, `ThinkPad`,
//! `Spectrum`, `Cray1`, `Alto`) painted in one unified flat style — solid body
//! color from the quiet product palette with true vector hollow cutouts
//! (`FillRule::EvenOdd`) for screens and chassis details so every silhouette
//! adapts cleanly to light, dark, hover, selected and themed surfaces, plus a
//! blinking screen cursor (or green chassis LED on headless machines) whenever
//! an Agent is actively working on that computer.
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use crate::ui::motion::{Loop, LoopExt};
use std::{f32::consts::PI, time::Duration};

pub use po_client::application::computers::identity::*;

/// Use the target machine's hardware mark consistently across surfaces.
pub fn peer_identity(platform: &str, name: &str) -> ComputerIdentity {
    let mut identity = ComputerIdentity::local_default();
    identity.name = Some(name.to_owned());
    match platform {
        "win32" | "windows" => {
            identity.shape = ComputerShape::ThinkPad;
            identity.color = theme::visuals::marks().windows_rgb;
        }
        "linux" => {
            identity.shape = ComputerShape::IMacG4;
            identity.color = theme::visuals::marks().linux_rgb;
        }
        _ => {}
    }
    identity
}

/// Crisp vector icon for a computer in the unified flat retro family (`v1.html` B).
#[derive(IntoElement)]
pub struct ComputerMark {
    shape: ComputerShape,
    color: u32,
    size: f32,
    busy: bool,
    attached_phone: bool,
    still: bool,
    anim_id: Option<SharedString>,
    ink_override: Option<(Rgba, bool)>,
}

impl ComputerMark {
    pub fn new(shape: ComputerShape, color: u32) -> Self {
        Self {
            shape,
            color,
            size: 16.,
            busy: false,
            attached_phone: false,
            still: false,
            anim_id: None,
            ink_override: None,
        }
    }

    pub fn from_identity(identity: &ComputerIdentity) -> Self {
        Self::new(identity.shape, identity.color)
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Overrides the silhouette fill color & surface polarity (used when
    /// placing the icon directly on a patterned livery banner without a pill).
    pub fn ink(mut self, color: Rgba, on_dark: bool) -> Self {
        self.ink_override = Some((color, on_dark));
        self
    }

    /// Keep the original silhouette and cut a corner out for an attached phone.
    pub fn attached_phone(mut self, attached: bool) -> Self {
        self.attached_phone = attached;
        self
    }

    /// Shows the blinking screen cursor (or chassis LED) while an Agent works
    /// on this computer. Pass a stable `anim_id` per slot.
    pub fn busy(mut self, busy: bool, anim_id: impl Into<SharedString>) -> Self {
        self.busy = busy;
        self.anim_id = Some(anim_id.into());
        self
    }

    /// Suppresses the busy blink indicator (e.g. in picker previews or crumbs).
    pub fn still(mut self, still: bool) -> Self {
        self.still = still;
        self
    }
}

fn with_alpha(c: Rgba, a: f32) -> Rgba {
    Rgba { a, ..c }
}

enum ShapeLayer {
    Quad {
        bounds: Bounds<Pixels>,
        corner_radius: Pixels,
        color: Rgba,
    },
    Path {
        path: Path<Pixels>,
        color: Rgba,
    },
}

impl ShapeLayer {
    #[cfg(test)]
    fn color(&self) -> Rgba {
        match self {
            Self::Quad { color, .. } | Self::Path { color, .. } => *color,
        }
    }

    fn paint(self, window: &mut Window) {
        match self {
            Self::Quad {
                bounds,
                corner_radius,
                color,
            } => window.paint_quad(fill(bounds, color).corner_radii(corner_radius)),
            Self::Path { path, color } => window.paint_path(path, color),
        }
    }
}

fn even_odd_builder() -> PathBuilder {
    PathBuilder::fill().with_style(PathStyle::Fill(
        FillOptions::even_odd().with_tolerance(0.05),
    ))
}

fn map_pt(origin: Point<Pixels>, scale: f32, x: f32, y: f32) -> Point<Pixels> {
    point(origin.x + px(x * scale), origin.y + px(y * scale))
}

#[allow(clippy::too_many_arguments)]
fn push_rounded_rect(
    pb: &mut PathBuilder,
    origin: Point<Pixels>,
    scale: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rx: f32,
) {
    let pt = |px_x: f32, px_y: f32| map_pt(origin, scale, px_x, px_y);
    let r = rx.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 1e-3 {
        pb.move_to(pt(x, y));
        pb.line_to(pt(x + w, y));
        pb.line_to(pt(x + w, y + h));
        pb.line_to(pt(x, y + h));
        pb.close();
        return;
    }
    let rad = point(px(r * scale), px(r * scale));
    let flat_w = w > r * 2. + 1e-3;
    let flat_h = h > r * 2. + 1e-3;
    pb.move_to(pt(x + r, y));
    if flat_w {
        pb.line_to(pt(x + w - r, y));
    }
    pb.arc_to(rad, px(0.), false, true, pt(x + w, y + r));
    if flat_h {
        pb.line_to(pt(x + w, y + h - r));
    }
    pb.arc_to(rad, px(0.), false, true, pt(x + w - r, y + h));
    if flat_w {
        pb.line_to(pt(x + r, y + h));
    }
    pb.arc_to(rad, px(0.), false, true, pt(x, y + h - r));
    if flat_h {
        pb.line_to(pt(x, y + r));
    }
    pb.arc_to(rad, px(0.), false, true, pt(x + r, y));
    pb.close();
}

fn push_ellipse(
    pb: &mut PathBuilder,
    origin: Point<Pixels>,
    scale: f32,
    cx_p: f32,
    cy_p: f32,
    rx: f32,
    ry: f32,
) {
    const SEGMENTS: usize = 32;
    pb.move_to(map_pt(origin, scale, cx_p + rx, cy_p));
    for i in 1..SEGMENTS {
        let theta = (i as f32 / SEGMENTS as f32) * 2. * PI;
        pb.line_to(map_pt(
            origin,
            scale,
            cx_p + rx * theta.cos(),
            cy_p + ry * theta.sin(),
        ));
    }
    pb.close();
}

fn push_polygon(pb: &mut PathBuilder, origin: Point<Pixels>, scale: f32, pts: &[(f32, f32)]) {
    if let Some(&(first_x, first_y)) = pts.first() {
        pb.move_to(map_pt(origin, scale, first_x, first_y));
        for &(x, y) in &pts[1..] {
            pb.line_to(map_pt(origin, scale, x, y));
        }
        pb.close();
    }
}

/// Traces a front-facing cylinder wall bounded at the top by the lower arc of
/// the cap ellipse `(cx, top_y, rx, top_ry)` and at the bottom either by a flat
/// edge (`bottom_ry == 0`) or the lower arc of `(cx, bottom_y, rx, bottom_ry)`.
#[allow(clippy::too_many_arguments)]
fn push_cylinder_wall(
    pb: &mut PathBuilder,
    origin: Point<Pixels>,
    scale: f32,
    cx_p: f32,
    top_y: f32,
    bottom_y: f32,
    rx: f32,
    top_ry: f32,
    bottom_ry: f32,
) {
    const HALF_SEGMENTS: usize = 16;
    pb.move_to(map_pt(origin, scale, cx_p - rx, top_y));
    for i in 1..=HALF_SEGMENTS {
        let theta = PI * (1. - i as f32 / HALF_SEGMENTS as f32);
        pb.line_to(map_pt(
            origin,
            scale,
            cx_p + rx * theta.cos(),
            top_y + top_ry * theta.sin(),
        ));
    }
    pb.line_to(map_pt(origin, scale, cx_p + rx, bottom_y));
    if bottom_ry > 1e-3 {
        for i in 1..=HALF_SEGMENTS {
            let theta = PI * (i as f32 / HALF_SEGMENTS as f32);
            pb.line_to(map_pt(
                origin,
                scale,
                cx_p + rx * theta.cos(),
                bottom_y + bottom_ry * theta.sin(),
            ));
        }
    } else {
        pb.line_to(map_pt(origin, scale, cx_p - rx, bottom_y));
    }
    pb.close();
}

/// Builds the flat silhouette layers for `shape` with true transparent
/// (`FillRule::EvenOdd`) cutouts for every screen, floppy slot, keyboard row,
/// stripe, flute, TrackPoint and vent so the mark adapts to any surface.
// Path coordinates such as `3.14` are drawing points, not π.
#[allow(clippy::approx_constant)]
fn build_shape_layers(
    shape: ComputerShape,
    origin: Point<Pixels>,
    scale: f32,
    body_color: Rgba,
    dark: bool,
) -> Vec<ShapeLayer> {
    let mut layers = Vec::with_capacity(6);
    let pt = |x: f32, y: f32| map_pt(origin, scale, x, y);
    let push_quad = |layers: &mut Vec<ShapeLayer>, x: f32, y: f32, w: f32, h: f32, rx: f32, c: Rgba| {
        layers.push(ShapeLayer::Quad {
            bounds: Bounds::new(pt(x, y), gpui::size(px(w * scale), px(h * scale))),
            corner_radius: px(rx * scale),
            color: c,
        });
    };
    let push_built = |layers: &mut Vec<ShapeLayer>, pb: PathBuilder, c: Rgba| {
        if let Ok(path) = pb.build() {
            layers.push(ShapeLayer::Path { path, color: c });
        }
    };
    let push_poly = |layers: &mut Vec<ShapeLayer>, pts: &[(f32, f32)], c: Rgba| {
        let mut pb = PathBuilder::fill();
        push_polygon(&mut pb, origin, scale, pts);
        push_built(layers, pb, c);
    };

    match shape {
        ComputerShape::MacBook => {
            let mut lid = even_odd_builder();
            push_rounded_rect(&mut lid, origin, scale, 3.0, 3.5, 18.0, 12.5, 2.0);
            push_rounded_rect(&mut lid, origin, scale, 4.6, 5.0, 14.8, 9.4, 1.0);
            push_built(&mut layers, lid, body_color);
            push_quad(&mut layers, 1.0, 17.0, 22.0, 2.6, 1.3, body_color);
        }
        ComputerShape::AppleII => {
            let mut monitor = even_odd_builder();
            push_rounded_rect(&mut monitor, origin, scale, 6.0, 1.8, 12.0, 10.6, 1.6);
            push_rounded_rect(&mut monitor, origin, scale, 7.6, 3.4, 8.8, 7.4, 0.9);
            push_built(&mut layers, monitor, body_color);
            push_quad(
                &mut layers,
                8.4,
                12.4,
                7.2,
                2.2,
                0.0,
                with_alpha(body_color, 0.7),
            );
            let mut wedge = even_odd_builder();
            wedge.move_to(pt(2.6, 14.6));
            wedge.line_to(pt(21.4, 14.6));
            wedge.arc_to(
                point(px(1.0 * scale), px(1.0 * scale)),
                px(0.),
                false,
                true,
                pt(22.36, 15.87),
            );
            wedge.line_to(pt(20.86, 21.07));
            wedge.arc_to(
                point(px(1.0 * scale), px(1.0 * scale)),
                px(0.),
                false,
                true,
                pt(19.90, 21.80),
            );
            wedge.line_to(pt(4.10, 21.80));
            wedge.arc_to(
                point(px(1.0 * scale), px(1.0 * scale)),
                px(0.),
                false,
                true,
                pt(3.14, 21.07),
            );
            wedge.line_to(pt(1.64, 15.87));
            wedge.arc_to(
                point(px(1.0 * scale), px(1.0 * scale)),
                px(0.),
                false,
                true,
                pt(2.6, 14.6),
            );
            wedge.close();
            // Keyboard bar cutouts punched through the wedge chassis.
            push_rounded_rect(&mut wedge, origin, scale, 5.2, 16.8, 13.6, 1.1, 0.55);
            push_rounded_rect(&mut wedge, origin, scale, 5.8, 19.0, 12.4, 1.1, 0.55);
            push_built(&mut layers, wedge, body_color);
        }
        ComputerShape::Lisa => {
            let mut body = even_odd_builder();
            push_rounded_rect(&mut body, origin, scale, 1.5, 4.0, 21.0, 13.0, 1.8);
            push_rounded_rect(&mut body, origin, scale, 3.2, 5.7, 10.6, 8.4, 0.8);
            // Dual Twiggy floppy slots punched cleanly through the bezel.
            push_rounded_rect(&mut body, origin, scale, 15.6, 6.6, 5.0, 1.3, 0.4);
            push_rounded_rect(&mut body, origin, scale, 15.6, 10.8, 5.0, 1.3, 0.4);
            push_built(&mut layers, body, body_color);
            push_quad(&mut layers, 4.0, 18.6, 16.0, 3.0, 1.0, body_color);
        }
        ComputerShape::Mac1984 => {
            // Paint the recessed foot first so the opaque chassis sits cleanly over its top edge.
            push_quad(
                &mut layers,
                5.5,
                19.4,
                13.0,
                3.0,
                1.0,
                with_alpha(body_color, 0.7),
            );
            let mut body = even_odd_builder();
            push_rounded_rect(&mut body, origin, scale, 4.0, 1.5, 16.0, 18.5, 2.6);
            push_rounded_rect(&mut body, origin, scale, 6.4, 3.6, 11.2, 9.0, 1.4);
            push_rounded_rect(&mut body, origin, scale, 12.6, 15.3, 4.8, 1.2, 0.6);
            push_built(&mut layers, body, body_color);
        }
        ComputerShape::NextCube => {
            // Keep top-down 3D lighting natural on both light and dark surfaces:
            // on light grounds lower alpha reads brighter; on dark grounds higher alpha reads brighter.
            let (top_alpha, left_alpha, right_alpha) = if dark {
                (1.0, 0.76, 0.52)
            } else {
                (0.55, 1.0, 0.80)
            };
            push_poly(
                &mut layers,
                &[(12.0, 2.0), (21.0, 6.6), (12.0, 11.2), (3.0, 6.6)],
                with_alpha(body_color, top_alpha),
            );
            push_poly(
                &mut layers,
                &[(3.0, 6.6), (12.0, 11.2), (12.0, 22.0), (3.0, 17.4)],
                with_alpha(body_color, left_alpha),
            );
            push_poly(
                &mut layers,
                &[(12.0, 11.2), (21.0, 6.6), (21.0, 17.4), (12.0, 22.0)],
                with_alpha(body_color, right_alpha),
            );
        }
        ComputerShape::IMacG3 => {
            push_poly(
                &mut layers,
                &[(8.6, 19.4), (15.4, 19.4), (16.4, 22.0), (7.6, 22.0)],
                with_alpha(body_color, 0.7),
            );
            let mut shell = even_odd_builder();
            shell.move_to(pt(6.0, 2.0));
            shell.line_to(pt(18.0, 2.0));
            shell.arc_to(
                point(px(4.0 * scale), px(4.0 * scale)),
                px(0.),
                false,
                true,
                pt(22.0, 6.0),
            );
            shell.line_to(pt(22.0, 14.4));
            shell.cubic_bezier_to(pt(16.0, 19.6), pt(22.0, 17.4), pt(19.4, 19.6));
            shell.line_to(pt(8.0, 19.6));
            shell.cubic_bezier_to(pt(2.0, 14.4), pt(4.6, 19.6), pt(2.0, 17.4));
            shell.line_to(pt(2.0, 6.0));
            shell.arc_to(
                point(px(4.0 * scale), px(4.0 * scale)),
                px(0.),
                false,
                true,
                pt(6.0, 2.0),
            );
            shell.close();
            push_rounded_rect(&mut shell, origin, scale, 5.0, 4.0, 14.0, 9.6, 1.4);
            push_built(&mut layers, shell, body_color);
        }
        ComputerShape::IMacG4 => {
            // Half-dome base: M5 22.2 a7 4.4 0 0 1 14 0 z
            const STEPS: usize = 24;
            let mut dome = Vec::with_capacity(STEPS + 1);
            for i in 0..=STEPS {
                let theta = PI * (1. - i as f32 / STEPS as f32);
                dome.push((12.0 + 7.0 * theta.cos(), 22.2 - 4.4 * theta.sin()));
            }
            push_poly(&mut layers, &dome, with_alpha(body_color, 0.7));
            // Stem sits strictly inside the bottom bezel (`11.4..12.8`) so it never crosses the hollow screen.
            push_quad(&mut layers, 11.2, 12.2, 1.6, 6.4, 0.8, body_color);
            let mut display = even_odd_builder();
            push_rounded_rect(&mut display, origin, scale, 3.5, 2.0, 17.0, 10.8, 1.6);
            push_rounded_rect(&mut display, origin, scale, 4.9, 3.4, 14.2, 8.0, 0.8);
            push_built(&mut layers, display, body_color);
        }
        ComputerShape::MacPro13 => {
            let mut top_ring = even_odd_builder();
            push_ellipse(&mut top_ring, origin, scale, 12.0, 3.6, 5.5, 1.7);
            push_ellipse(&mut top_ring, origin, scale, 12.0, 3.6, 2.6, 0.8);
            let mut wall = PathBuilder::fill();
            push_cylinder_wall(&mut wall, origin, scale, 12.0, 3.6, 20.4, 5.5, 1.55, 1.7);
            // Draw the translucent face before the opaque one so the tiny rim tuck leaves zero seam.
            if dark {
                push_built(&mut layers, wall, with_alpha(body_color, 0.78));
                push_built(&mut layers, top_ring, body_color);
            } else {
                push_built(&mut layers, top_ring, with_alpha(body_color, 0.60));
                push_built(&mut layers, wall, body_color);
            }
        }
        ComputerShape::ThinkPad => {
            let mut lid = even_odd_builder();
            push_rounded_rect(&mut lid, origin, scale, 3.0, 3.5, 18.0, 12.5, 1.0);
            push_rounded_rect(&mut lid, origin, scale, 4.6, 5.0, 14.8, 9.4, 0.5);
            push_built(&mut layers, lid, body_color);
            let mut base = even_odd_builder();
            push_rounded_rect(&mut base, origin, scale, 1.0, 17.0, 22.0, 2.6, 0.9);
            // Iconic center TrackPoint punched through the deck.
            push_ellipse(&mut base, origin, scale, 12.0, 18.3, 0.95, 0.95);
            push_built(&mut layers, base, body_color);
        }
        ComputerShape::Spectrum => {
            let mut body = even_odd_builder();
            push_rounded_rect(&mut body, origin, scale, 1.5, 7.5, 21.0, 10.0, 1.6);
            push_rounded_rect(&mut body, origin, scale, 3.5, 9.4, 11.0, 1.1, 0.5);
            push_rounded_rect(&mut body, origin, scale, 3.5, 11.6, 11.0, 1.1, 0.5);
            push_rounded_rect(&mut body, origin, scale, 5.6, 13.8, 8.9, 1.1, 0.5);
            // Four diagonal rainbow stripes tucked cleanly inside the right deck.
            for i in 0..4 {
                let x0 = 15.1 + i as f32 * 1.25;
                push_polygon(
                    &mut body,
                    origin,
                    scale,
                    &[
                        (x0, 16.2),
                        (x0 + 1.65, 10.8),
                        (x0 + 2.37, 10.8),
                        (x0 + 0.72, 16.2),
                    ],
                );
            }
            push_built(&mut layers, body, body_color);
        }
        ComputerShape::Cray1 => {
            let mut cap = PathBuilder::fill();
            push_ellipse(&mut cap, origin, scale, 12.0, 2.6, 6.0, 1.4);
            let mut column = even_odd_builder();
            push_cylinder_wall(&mut column, origin, scale, 12.0, 2.6, 16.2, 6.0, 1.28, 0.0);
            // Three architectural column flutes strictly inside the front cylinder wall.
            push_rounded_rect(&mut column, origin, scale, 8.65, 4.25, 0.7, 11.45, 0.35);
            push_rounded_rect(&mut column, origin, scale, 11.65, 4.40, 0.7, 11.30, 0.35);
            push_rounded_rect(&mut column, origin, scale, 14.65, 4.25, 0.7, 11.45, 0.35);
            if dark {
                push_built(&mut layers, column, with_alpha(body_color, 0.78));
                push_built(&mut layers, cap, body_color);
            } else {
                push_built(&mut layers, cap, with_alpha(body_color, 0.65));
                push_built(&mut layers, column, body_color);
            }
            // Love-seat bench base: M3 16.2 h18 a1 1 0 0 1 1 1 v2.6 a2.6 2.6 0 0 1 -2.6 2.6 H4.6 A2.6 2.6 0 0 1 2 19.8 v-2.6 a1 1 0 0 1 1 -1 z
            let mut bench = PathBuilder::fill();
            bench.move_to(pt(3.0, 16.2));
            bench.line_to(pt(21.0, 16.2));
            bench.arc_to(
                point(px(1.0 * scale), px(1.0 * scale)),
                px(0.),
                false,
                true,
                pt(22.0, 17.2),
            );
            bench.line_to(pt(22.0, 19.8));
            bench.arc_to(
                point(px(2.6 * scale), px(2.6 * scale)),
                px(0.),
                false,
                true,
                pt(19.4, 22.4),
            );
            bench.line_to(pt(4.6, 22.4));
            bench.arc_to(
                point(px(2.6 * scale), px(2.6 * scale)),
                px(0.),
                false,
                true,
                pt(2.0, 19.8),
            );
            bench.line_to(pt(2.0, 17.2));
            bench.arc_to(
                point(px(1.0 * scale), px(1.0 * scale)),
                px(0.),
                false,
                true,
                pt(3.0, 16.2),
            );
            bench.close();
            push_built(&mut layers, bench, with_alpha(body_color, 0.60));
        }
        ComputerShape::Alto => {
            let mut monitor = even_odd_builder();
            push_rounded_rect(&mut monitor, origin, scale, 6.0, 1.4, 12.0, 15.4, 1.4);
            push_rounded_rect(&mut monitor, origin, scale, 7.4, 2.8, 9.2, 12.4, 0.6);
            push_built(&mut layers, monitor, body_color);
            push_quad(&mut layers, 3.0, 18.6, 18.0, 3.2, 1.0, body_color);
        }
    }

    layers
}

impl RenderOnce for ComputerMark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let size = self.size;
        let scale = size / 24.;
        let (body_color, dark) = match self.ink_override {
            Some((ink, on_dark)) => (ink, on_dark),
            None => {
                let dark = cx.is_dark();
                (theme::computer_mark_body(self.color, dark), dark)
            }
        };
        let show_busy = self.busy && !self.still;

        let art = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let paint_computer = |window: &mut Window| {
                    for layer in build_shape_layers(shape, bounds.origin, scale, body_color, dark) {
                        layer.paint(window);
                    }
                };
                if !self.attached_phone {
                    paint_computer(window);
                    return;
                }
                // Two disjoint clips make a transparent notch on every themed
                // surface without guessing the selected or hovered background.
                for (x, y, w, h) in [(0., 0., 24., 9.6), (0., 9.6, 15.4, 14.4)] {
                    let clip = Bounds::new(
                        map_pt(bounds.origin, scale, x, y),
                        gpui::size(px(w * scale), px(h * scale)),
                    );
                    window.with_content_mask(Some(ContentMask { bounds: clip }), paint_computer);
                }
                let mut phone = even_odd_builder();
                push_rounded_rect(&mut phone, bounds.origin, scale, 17.2, 11.4, 8.4, 13.4, 2.);
                push_rounded_rect(&mut phone, bounds.origin, scale, 18.8, 13.2, 5.2, 8.6, 0.5);
                if let Ok(path) = phone.build() {
                    window.paint_path(path, body_color);
                }
            },
        )
        .size(px(size));

        let busy_overlay: Option<AnyElement> = if show_busy {
            let dot_el = if let Some((sx, sy, _, sh)) = shape.screen() {
                div()
                    .absolute()
                    .left(px((sx + 1.5) * scale))
                    .top(px((sy + sh - 3.4) * scale))
                    .w(px((2.4 * scale).max(1.5)))
                    .h(px((1.6 * scale).max(1.2)))
                    .rounded(px(0.4 * scale))
                    .bg(body_color)
            } else if let Some((lx, ly)) = shape.led() {
                let r = 1.15 * scale;
                div()
                    .absolute()
                    .left(px(lx * scale - r))
                    .top(px(ly * scale - r))
                    .size(px((r * 2.).max(2.)))
                    .rounded_full()
                    .bg(theme::computer_mark_led())
            } else {
                return div().size(px(size)).flex_none().child(art);
            };
            if cx.reduce_motion() {
                Some(dot_el.into_any_element())
            } else {
                let id = self
                    .anim_id
                    .unwrap_or_else(|| SharedString::from(format!("computer-busy-{}", shape.id())));
                Some(
                    dot_el
                        .looping(
                            ElementId::Name(id),
                            Loop::steps(Duration::from_millis(1100), 2),
                            |el, delta| el.opacity(if delta < 0.5 { 1. } else { 0. }),
                        )
                        .into_any_element(),
                )
            }
        } else {
            None
        };

        div()
            .relative()
            .size(px(size))
            .flex_none()
            .child(art)
            .children(busy_overlay)
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/ui/unit/po_ui/components/computer_mark.rs"]
mod unit_tests;
