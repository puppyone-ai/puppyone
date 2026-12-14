//! Left-sidebar conversation status marks (`ade-sidebar-redesign/language.html`):
//! one quiet vocabulary for every sidebar layout, where colour is kept for the
//! two states that need the person.
//! - `Running`: a ring whose arc turns once a second, in the text ink (still
//!   under reduced motion).
//! - `Waiting`: an amber dot inside a soft amber halo.
//! - `Failed`: a red dot.
//! - `Unread`: a small dot in the text ink.
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use crate::ui::motion::{Loop, LoopExt};
use std::{f32::consts::PI, time::Duration};

/// One full turn of the `Running` ring's arc.
const RING_TURN: Duration = Duration::from_millis(1100);
/// The ring's diameter as a share of the mark's slot.
const RING_SHARE: f32 = 0.72;

/// Dot radii in 24×24 slot coordinates.
const HALO_RADIUS: f32 = 8.4;
const DOT_RADIUS: f32 = 4.6;
const UNREAD_RADIUS: f32 = 3.9;

/// Semantic conversation status shown on a sidebar card, a folded heading or a
/// computer tile.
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

/// Vector status mark for the ADE left sidebar.
#[derive(IntoElement)]
pub struct SidebarStatusMark {
    kind: SidebarStatusKind,
    id: SharedString,
    size: f32,
    ink: Option<Rgba>,
}

impl SidebarStatusMark {
    pub fn new(kind: SidebarStatusKind, id: impl Into<SharedString>) -> Self {
        Self {
            kind,
            id: id.into(),
            size: 16.,
            ink: None,
        }
    }

    /// Waiting and failure keep their semantic colours.
    pub fn ink(mut self, ink: Rgba) -> Self {
        self.ink = Some(ink);
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

/// One filled circle in 24×24 slot coordinates scaled into `origin`.
struct Dot {
    cx: f32,
    cy: f32,
    r: f32,
    color: Rgba,
}

/// The dots a static mark paints (`Waiting`, `Failed`, `Unread`); `Running`
/// is drawn by its ring instead and paints none.
fn dots(kind: SidebarStatusKind, t: &theme::Theme) -> Vec<Dot> {
    let dot = |r: f32, color: Rgba| Dot {
        cx: 12.,
        cy: 12.,
        r,
        color,
    };
    match kind {
        SidebarStatusKind::Running => Vec::new(),
        SidebarStatusKind::Waiting => {
            let amber = theme::sidebar_status_waiting(t.dark);
            vec![
                dot(HALO_RADIUS, theme::alpha(amber, 0.22)),
                dot(DOT_RADIUS, amber),
            ]
        }
        SidebarStatusKind::Failed => vec![dot(DOT_RADIUS, theme::sidebar_status_failed(t.dark))],
        SidebarStatusKind::Unread => vec![dot(UNREAD_RADIUS, t.text)],
    }
}

fn dot_path(origin: Point<Pixels>, scale: f32, dot: &Dot) -> Option<Path<Pixels>> {
    const SEGMENTS: usize = 24;
    let mut pb = PathBuilder::fill();
    for i in 0..SEGMENTS {
        let theta = (i as f32 / SEGMENTS as f32) * 2. * PI;
        let p = point(
            origin.x + px((dot.cx + dot.r * theta.cos()) * scale),
            origin.y + px((dot.cy + dot.r * theta.sin()) * scale),
        );
        if i == 0 {
            pb.move_to(p);
        } else {
            pb.line_to(p);
        }
    }
    pb.close();
    pb.build().ok()
}

/// The `Running` ring: a faint track with an ink arc, turning unless the
/// person asked for reduced motion.
fn ring(id: SharedString, size: f32, t: &theme::Theme, still: bool) -> AnyElement {
    let ring = (size * RING_SHARE).round().max(7.);
    let arc = svg()
        .path("icons/spinner-arc.svg")
        .absolute()
        .size(px(ring))
        .text_color(t.text);
    let arc = if still {
        arc.into_any_element()
    } else {
        arc.looping(
            ElementId::Name(id),
            Loop::turn(RING_TURN),
            |arc, delta| {
                arc.with_transformation(Transformation::rotate(radians(
                    delta * std::f32::consts::TAU,
                )))
            },
        )
        .into_any_element()
    };
    div()
        .relative()
        .size(px(ring))
        .child(
            svg()
                .path("icons/spinner-track.svg")
                .absolute()
                .size(px(ring))
                .text_color(theme::alpha(t.muted, 0.38)),
        )
        .child(arc)
        .into_any_element()
}

impl RenderOnce for SidebarStatusMark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut t = cx.palette();
        if let Some(ink) = self.ink {
            t.text = ink;
        }
        let size = self.size;
        let kind = self.kind;
        let selector = format!("sidebar-status-{}-{}", kind.slug(), self.id);
        let host = div()
            .debug_selector(move || selector)
            .size(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center();

        if kind == SidebarStatusKind::Running {
            let still = cx.reduce_motion();
            let id = SharedString::from(format!("{}-ring", self.id));
            return host.child(ring(id, size, &t, still)).into_any_element();
        }

        let scale = size / 24.;
        let art = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                for dot in dots(kind, &t) {
                    if let Some(path) = dot_path(bounds.origin, scale, &dot) {
                        window.paint_path(path, dot.color);
                    }
                }
            },
        )
        .size(px(size));
        host.child(art).into_any_element()
    }
}

#[cfg(test)]
mod unit_tests {
    use super::{SidebarStatusKind, dot_path, dots};
    use crate::theme;
    use gpui::{Point, point, px};

    #[test]
    fn colour_is_kept_for_the_states_that_need_the_person() {
        for t in [theme::Theme::new(false), theme::Theme::new(true)] {
            let fill = |kind| dots(kind, &t).last().map(|d| d.color);
            assert_eq!(fill(SidebarStatusKind::Waiting), Some(theme::sidebar_status_waiting(t.dark)));
            assert_eq!(fill(SidebarStatusKind::Failed), Some(theme::sidebar_status_failed(t.dark)));
            assert_eq!(fill(SidebarStatusKind::Unread), Some(t.text));
            assert!(dots(SidebarStatusKind::Running, &t).is_empty(), "running is a ring, not a dot");
        }
    }

    #[test]
    fn every_dot_tessellates_cleanly() {
        let origin: Point<_> = point(px(0.), px(0.));
        for t in [theme::Theme::new(false), theme::Theme::new(true)] {
            for kind in SidebarStatusKind::ALL {
                for dot in dots(kind, &t) {
                    assert!(dot_path(origin, 16. / 24., &dot).is_some(), "{kind:?}");
                }
            }
        }
    }
}
