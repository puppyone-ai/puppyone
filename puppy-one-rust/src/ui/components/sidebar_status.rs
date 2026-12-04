//! Left-sidebar conversation status marks (`ade-sidebar-status/v1.1.html`,
//! Scheme A — "形状各不一样（推荐）"):
//!
//! Four distinct silhouettes in distinct semantic colours at 16px, right-aligned
//! on each sidebar card (and compactly summarized with counts on folded machine
//! & Space headings). Only `Running` animates:
//! - `Running`: three brand-amber rounded vertical bars jumping on a 0.9s
//!   ease-in-out equalizer wave (`scaleY(0.35)` ↔ `scaleY(1.0)`, anchored at
//!   their bottom edge, staggered by `0s`, `-0.3s`, `-0.6s`; static staggered
//!   heights under reduced motion).
//! - `Waiting`: solid accent-blue speech bubble with a white `?`.
//! - `Failed`: solid red rounded warning triangle with a white `!`.
//! - `Unread`: bold green rounded checkmark for finished-but-unseen chats.
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use std::{f32::consts::PI, time::Duration};

/// Duration of one full bar bounce cycle (`v1.1.html`: `0.9s ease-in-out infinite`).
const BAR_CYCLE: Duration = Duration::from_millis(900);

/// Geometry in 24×24 coordinates for the three bouncing bars (`v1.1.html` `P.bars`).
const BAR_XS: [f32; 3] = [4.0, 10.0, 16.0];
const BAR_WIDTH: f32 = 4.0;
const BAR_FULL_HEIGHT: f32 = 15.0;
const BAR_BOTTOM_INSET: f32 = 4.0; // `24 - (y=5 + height=15)`
const BAR_RADIUS: f32 = 2.0;
const BAR_MIN_SCALE: f32 = 0.35;

/// Snapshot phase matching `v1.1.png` when reduced motion is active.
const REDUCED_MOTION_DELTA: f32 = 0.75;

/// Semantic conversation status shown on the right of a sidebar card or folded
/// machine/Space heading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarStatusKind {
    Running,
    Waiting,
    Failed,
    Unread,
}

impl SidebarStatusKind {
    pub const ALL: [Self; 4] = [Self::Running, Self::Waiting, Self::Failed, Self::Unread];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Failed => "failed",
            Self::Unread => "unread",
        }
    }
}

/// Crisp vector status icon for the ADE left sidebar (`v1.1.html` Scheme A).
#[derive(IntoElement)]
pub struct SidebarStatusMark {
    kind: SidebarStatusKind,
    id: SharedString,
    size: f32,
}

impl SidebarStatusMark {
    pub fn new(kind: SidebarStatusKind, id: impl Into<SharedString>) -> Self {
        Self {
            kind,
            id: id.into(),
            size: 16.,
        }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

/// Smooth ease-in-out height scale matching `v1.1.html` `@keyframes bar`:
/// `0%, 100% => 0.35`, `50% => 1.0`, staggered by CSS delays `0s`, `-0.3s`,
/// `-0.6s` over a `0.9s` cycle (advancing bars 1 and 2 by `+1/3` and `+2/3`).
pub(crate) fn bar_scale_y(delta: f32, index: usize) -> f32 {
    let phase = (delta + index as f32 / 3.0).rem_euclid(1.0);
    let wave = 0.5 - 0.5 * (2.0 * PI * phase).cos();
    BAR_MIN_SCALE + (1.0 - BAR_MIN_SCALE) * wave
}

enum DrawOp {
    Fill { path: Path<Pixels>, color: Rgba },
    Quad {
        bounds: Bounds<Pixels>,
        radius: Pixels,
        color: Rgba,
    },
}

impl DrawOp {
    fn paint(self, window: &mut Window) {
        match self {
            Self::Fill { path, color } => window.paint_path(path, color),
            Self::Quad {
                bounds,
                radius,
                color,
            } => window.paint_quad(fill(bounds, color).corner_radii(radius)),
        }
    }
}

fn map_pt(origin: Point<Pixels>, scale: f32, x: f32, y: f32) -> Point<Pixels> {
    point(origin.x + px(x * scale), origin.y + px(y * scale))
}

fn push_ellipse(
    pb: &mut PathBuilder,
    origin: Point<Pixels>,
    scale: f32,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    segments: usize,
) {
    for i in 0..segments {
        let theta = (i as f32 / segments as f32) * 2. * PI;
        let x = cx + rx * theta.cos();
        let y = cy + ry * theta.sin();
        let p = map_pt(origin, scale, x, y);
        if i == 0 {
            pb.move_to(p);
        } else {
            pb.line_to(p);
        }
    }
    pb.close();
}

fn push_circle_op(
    ops: &mut Vec<DrawOp>,
    origin: Point<Pixels>,
    scale: f32,
    cx: f32,
    cy: f32,
    r: f32,
    color: Rgba,
) {
    let mut pb = PathBuilder::fill();
    push_ellipse(&mut pb, origin, scale, cx, cy, r, r, 20);
    if let Ok(path) = pb.build() {
        ops.push(DrawOp::Fill { path, color });
    }
}

/// Builds vector draw operations for static icons (`Waiting`, `Failed`, `Unread`)
/// and a static snapshot of `Running` bars (used for tests).
fn build_static_ops(
    kind: SidebarStatusKind,
    origin: Point<Pixels>,
    scale: f32,
    t: &theme::Theme,
) -> Vec<DrawOp> {
    let pt = |x: f32, y: f32| map_pt(origin, scale, x, y);
    let badge_ink = theme::sidebar_status_badge_ink();
    let mut ops = Vec::with_capacity(6);

    match kind {
        SidebarStatusKind::Running => {
            let color = theme::sidebar_status_running(t.dark);
            for (idx, x) in BAR_XS.into_iter().enumerate() {
                let h = BAR_FULL_HEIGHT * bar_scale_y(REDUCED_MOTION_DELTA, idx);
                let top = 24.0 - BAR_BOTTOM_INSET - h;
                ops.push(DrawOp::Quad {
                    bounds: Bounds::new(
                        pt(x, top),
                        gpui::size(px(BAR_WIDTH * scale), px(h * scale)),
                    ),
                    radius: px(BAR_RADIUS * scale),
                    color,
                });
            }
        }
        SidebarStatusKind::Waiting => {
            // Solid accent-blue speech bubble (`v1.1.html` `P.ask`).
            let r3 = point(px(3.0 * scale), px(3.0 * scale));
            let mut bubble = PathBuilder::fill();
            bubble.move_to(pt(5.5, 3.5));
            bubble.line_to(pt(18.5, 3.5));
            bubble.arc_to(r3, px(0.), false, true, pt(21.5, 6.5));
            bubble.line_to(pt(21.5, 14.5));
            bubble.arc_to(r3, px(0.), false, true, pt(18.5, 17.5));
            bubble.line_to(pt(11.0, 17.5));
            bubble.line_to(pt(6.4, 21.1));
            bubble.cubic_bezier_to(pt(5.2, 20.5), pt(5.9, 21.5), pt(5.2, 21.1));
            bubble.line_to(pt(5.2, 17.5));
            bubble.arc_to(r3, px(0.), false, true, pt(2.5, 14.5));
            bubble.line_to(pt(2.5, 6.5));
            bubble.arc_to(r3, px(0.), false, true, pt(5.5, 3.5));
            bubble.close();
            if let Ok(path) = bubble.build() {
                ops.push(DrawOp::Fill {
                    path,
                    color: t.accent,
                });
            }
            // Crisp white `?` stroke with explicit rounded caps.
            let stroke_w = 1.9 * scale;
            let mut q = PathBuilder::stroke(px(stroke_w));
            q.move_to(pt(9.6, 8.6));
            q.arc_to(
                point(px(2.4 * scale), px(2.4 * scale)),
                px(0.),
                true,
                true,
                pt(12.9, 10.8),
            );
            q.cubic_bezier_to(pt(12.0, 12.1), pt(12.3, 11.1), pt(12.0, 11.5));
            q.line_to(pt(12.0, 12.5));
            if let Ok(path) = q.build() {
                ops.push(DrawOp::Fill {
                    path,
                    color: badge_ink,
                });
            }
            push_circle_op(&mut ops, origin, scale, 9.6, 8.6, 0.95, badge_ink);
            push_circle_op(&mut ops, origin, scale, 12.0, 12.5, 0.95, badge_ink);
            push_circle_op(&mut ops, origin, scale, 12.0, 15.1, 1.1, badge_ink);
        }
        SidebarStatusKind::Failed => {
            // Solid red rounded warning triangle (`v1.1.html` `P.warn`).
            let r2 = point(px(2.0 * scale), px(2.0 * scale));
            let mut tri = PathBuilder::fill();
            tri.move_to(pt(10.3, 3.6));
            tri.arc_to(r2, px(0.), false, true, pt(13.7, 3.6));
            tri.line_to(pt(21.7, 17.2));
            tri.arc_to(r2, px(0.), false, true, pt(20.0, 20.2));
            tri.line_to(pt(4.0, 20.2));
            tri.arc_to(r2, px(0.), false, true, pt(2.3, 17.2));
            tri.close();
            if let Ok(path) = tri.build() {
                ops.push(DrawOp::Fill {
                    path,
                    color: t.danger,
                });
            }
            // White `!` vertical pill + dot.
            ops.push(DrawOp::Quad {
                bounds: Bounds::new(pt(10.9, 7.5), gpui::size(px(2.2 * scale), px(7.2 * scale))),
                radius: px(1.1 * scale),
                color: badge_ink,
            });
            push_circle_op(&mut ops, origin, scale, 12.0, 16.9, 1.2, badge_ink);
        }
        SidebarStatusKind::Unread => {
            // Bold rounded green checkmark (`v1.1.html` `P.check`).
            let mut check = PathBuilder::stroke(px(3.0 * scale));
            check.move_to(pt(4.5, 12.8));
            check.line_to(pt(9.3, 17.5));
            check.line_to(pt(19.5, 7.0));
            if let Ok(path) = check.build() {
                ops.push(DrawOp::Fill {
                    path,
                    color: t.success,
                });
            }
            // Explicit round caps & vertex joint matching `stroke-linecap/linejoin="round"`.
            push_circle_op(&mut ops, origin, scale, 4.5, 12.8, 1.5, t.success);
            push_circle_op(&mut ops, origin, scale, 9.3, 17.5, 1.5, t.success);
            push_circle_op(&mut ops, origin, scale, 19.5, 7.0, 1.5, t.success);
        }
    }

    ops
}

fn render_bars(scale: f32, color: Rgba, delta: f32) -> impl Iterator<Item = Div> {
    BAR_XS.into_iter().enumerate().map(move |(idx, x)| {
        let h = BAR_FULL_HEIGHT * bar_scale_y(delta, idx) * scale;
        div()
            .absolute()
            .left(px(x * scale))
            .bottom(px(BAR_BOTTOM_INSET * scale))
            .w(px(BAR_WIDTH * scale))
            .h(px(h))
            .rounded(px(BAR_RADIUS * scale))
            .bg(color)
    })
}

impl RenderOnce for SidebarStatusMark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.palette();
        let size = self.size;
        let scale = size / 24.;
        let kind = self.kind;
        let selector = format!("sidebar-status-{}-{}", kind.slug(), self.id);

        if kind == SidebarStatusKind::Running {
            let color = theme::sidebar_status_running(t.dark);
            let reduce_motion = cx.reduce_motion();
            let host = div()
                .debug_selector(move || selector)
                .relative()
                .size(px(size))
                .flex_none();
            if reduce_motion {
                return host
                    .children(render_bars(scale, color, REDUCED_MOTION_DELTA))
                    .into_any_element();
            }
            let anim_id = SharedString::from(format!("{}-bars", self.id));
            return host
                .with_animation(
                    ElementId::Name(anim_id),
                    Animation::new(BAR_CYCLE).repeat(),
                    move |el, delta| el.children(render_bars(scale, color, delta)),
                )
                .into_any_element();
        }

        let art = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                for op in build_static_ops(kind, bounds.origin, scale, &t) {
                    op.paint(window);
                }
            },
        )
        .size(px(size));

        div()
            .debug_selector(move || selector)
            .size(px(size))
            .flex_none()
            .child(art)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BAR_MIN_SCALE, SidebarStatusKind, bar_scale_y, build_static_ops,
    };
    use crate::theme;
    use gpui::{Point, point, px};

    #[test]
    fn bar_wave_bounces_between_bounds_with_staggered_phases() {
        // Bar 0 starts at min scale (0.35), peaks at delta = 0.5 (1.0), returns to 0.35 at 1.0.
        assert!((bar_scale_y(0.0, 0) - BAR_MIN_SCALE).abs() < 1e-4);
        assert!((bar_scale_y(0.5, 0) - 1.0).abs() < 1e-4);
        assert!((bar_scale_y(1.0, 0) - BAR_MIN_SCALE).abs() < 1e-4);

        // Each bar peaks at its own staggered instant (`0s`, `-0.3s`, `-0.6s` over `0.9s`).
        for idx in 0..3 {
            let peak_delta = (0.5 - idx as f32 / 3.0).rem_euclid(1.0);
            assert!(
                (bar_scale_y(peak_delta, idx) - 1.0).abs() < 1e-4,
                "bar {idx} peak at delta={peak_delta}"
            );
            let trough_delta = (1.0 - idx as f32 / 3.0).rem_euclid(1.0);
            assert!(
                (bar_scale_y(trough_delta, idx) - BAR_MIN_SCALE).abs() < 1e-4,
                "bar {idx} trough at delta={trough_delta}"
            );
        }
    }

    #[test]
    fn all_four_sidebar_status_icons_tessellate_cleanly() {
        let origin: Point<_> = point(px(0.), px(0.));
        for t in [theme::Theme::new(false), theme::Theme::new(true)] {
            for kind in SidebarStatusKind::ALL {
                let ops = build_static_ops(kind, origin, 16. / 24., &t);
                assert!(
                    !ops.is_empty(),
                    "status {kind:?} should emit draw operations"
                );
            }
        }
    }
}
