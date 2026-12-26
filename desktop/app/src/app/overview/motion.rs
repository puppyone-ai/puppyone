//! Two transitions use the same measured screen positions and easing: reflow
//! within Home, and a single monitor flying across panes on workspace navigation.
use super::*;
use std::time::Instant;

/// FLIP for Home's grid ↔ strip and strip ↔ monitor transitions. Retain only
/// rectangles, never a second monitor, decoder, or stale image of a computer.
pub(super) struct Reflow {
    from: Rc<HashMap<Machine, Rect>>,
    front: Machine,
    start: Option<Instant>,
}

impl Overview {
    pub(in crate::app) fn begin_reflow(&mut self, front: &Machine, cx: &App) {
        self.reflow = None;
        if cx.reduce_motion() || !self.tiles.borrow().contains_key(front) {
            return;
        }
        self.reflow = Some(Reflow {
            from: Rc::new(std::mem::take(&mut *self.tiles.borrow_mut())),
            front: front.clone(),
            start: None,
        });
    }

    pub(super) fn measure_tile(
        &self,
        machine: &Machine,
        monitor: Option<Entity<crate::features::screen::MachineScreen>>,
    ) -> AnyElement {
        let tiles = self.tiles.clone();
        let machine = machine.clone();
        canvas(
            move |b, _, cx| {
                let rect = Rect::new(
                    b.origin.x.into(),
                    b.origin.y.into(),
                    b.size.width.into(),
                    b.size.height.into(),
                );
                let rect = monitor.map_or(rect, |m| m.read(cx).monitor_picture(rect));
                tiles.borrow_mut().insert(machine, rect);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
}

impl Scene<'_> {
    /// The destination is laid out first. This last sibling reads its measured
    /// window coordinates in the same prepaint pass, including scroll offsets.
    pub(super) fn screen_reflow(
        &mut self,
        computers: &[Computer],
        in_end: bool,
        window: &Window,
        cx: &Context<Shell>,
    ) -> Option<AnyElement> {
        let motion = self.agent.overview.reflow.as_mut()?;
        let now = cx.background_executor().now();
        let elapsed = now.saturating_duration_since(*motion.start.get_or_insert(now));
        let progress =
            elapsed.as_secs_f32() * 1000. / visuals::sidebar().overview_flight_ms.max(1.);
        if cx.reduce_motion() || progress >= 1. || self.cloud.read(cx).screen_expanded(cx) {
            self.agent.overview.reflow = None;
            return None;
        }
        let from = motion.from.clone();
        let front = motion.front.clone();
        let tiles = self.agent.overview.tiles.clone();
        let fade = ((1. - progress) * 4.).min(1.);
        let mut pictures: Vec<_> = computers
            .iter()
            .filter(|m| from.contains_key(&m.machine))
            .map(|m| (m.machine.clone(), self.transition_glass(m, true, fade, cx)))
            .collect();
        pictures.sort_by_key(|(machine, _)| *machine == front);
        let t = cx.palette();
        let bg = if in_end { t.auxiliary() } else { t.canvas };
        window.request_animation_frame();
        Some(
            crate::ui::layout::with_bounds("ade-home-transition", move |bounds, _, _| {
                let mut positions = tiles.borrow_mut();
                let mut layer = div()
                    .debug_selector(|| "ade-home-screen-transition".into())
                    .size_full()
                    .relative()
                    .overflow_hidden()
                    .occlude()
                    .bg(theme::alpha(bg, fade));
                for (machine, glass) in pictures {
                    let Some(dst) = positions.get_mut(&machine) else {
                        continue;
                    };
                    let mut rect = interpolate(from[&machine], *dst, progress);
                    // Rapidly picking a different screen should start at the visible
                    // position, not snap to the previous animation's endpoint.
                    *dst = rect;
                    rect.x -= f32::from(bounds.origin.x);
                    rect.y -= f32::from(bounds.origin.y);
                    if rect.right() > 0.
                        && rect.bottom() > 0.
                        && rect.x < f32::from(bounds.size.width)
                        && rect.y < f32::from(bounds.size.height)
                    {
                        layer = layer.child(
                            at(rect)
                                .when(machine == front, |d| {
                                    d.debug_selector(|| "ade-home-zooming-screen".into())
                                })
                                .child(glass),
                        );
                    }
                }
                layer.into_any_element()
            })
            .absolute()
            .top(px(theme::HEADER))
            .bottom_0()
            .left_0()
            .right_0()
            .into_any_element(),
        )
    }
}

pub(super) struct Flight {
    pub computer: Computer,
    returning: bool,
    started: Option<Instant>,
}

impl Flight {
    pub(super) fn new(computer: Computer, returning: bool) -> Self {
        Self {
            computer,
            returning,
            started: None,
        }
    }
}

fn interpolate(from: Rect, to: Rect, progress: f32) -> Rect {
    let eased = 1. - (1. - progress).powi(4);
    let mix = |a: f32, b: f32| a + (b - a) * eased;
    Rect::new(
        mix(from.x, to.x),
        mix(from.y, to.y),
        mix(from.w, to.w),
        mix(from.h, to.h),
    )
}

impl Scene<'_> {
    pub(in crate::app) fn overview_flight(
        &mut self,
        frame: &views::ViewFrame<'_>,
        window: &mut Window,
        cx: &Context<Shell>,
    ) -> Option<AnyElement> {
        let overview = &mut self.agent.overview;
        let flight = overview.flight.as_mut()?;
        let machine = &flight.computer.machine;
        let now = cx.background_executor().now();
        let first = flight.started.is_none();
        let elapsed = now.saturating_duration_since(*flight.started.get_or_insert(now));
        let progress =
            elapsed.as_secs_f32() * 1000. / visuals::sidebar().overview_flight_ms.max(1.);
        if cx.reduce_motion()
            || progress >= 1.
            || self.agent.sessions.read(cx).active_machine() != *machine
            || (!flight.returning && !self.sidebar.read(cx).viewing_screen(cx))
            || self.cloud.read(cx).screen_expanded(cx)
        {
            overview.cancel_flight();
            return None;
        }
        window.request_animation_frame();
        let tile = overview.tiles.borrow().get(machine).copied();
        // Keep the picture at the drawer for the first reverse frame while
        // the freshly laid-out grid measures its destination during prepaint.
        if tile.is_none() && !(first && flight.returning) {
            overview.cancel_flight();
            return None;
        }
        let stage = chrome::seam::end_drawer_body(
            frame.layout.auxiliary,
            frame.headerless,
            super::super::right_sidebar::inspector_header_height(),
            window,
            cx,
        );
        let target = self.cloud.read(cx).screen.read(cx).drawer_display(stage);
        let tile = tile.unwrap_or(target);
        let returning = flight.returning;
        let rect = if returning {
            interpolate(target, tile, progress)
        } else {
            interpolate(tile, target, progress)
        };
        let flight = self.agent.overview.flight.as_ref()?;
        let fade = if returning {
            1.
        } else {
            ((1. - progress) * 5.).min(1.)
        };
        let glass = self.transition_glass(&flight.computer, false, fade, cx);
        let mut backdrop = frame.layout.editor;
        backdrop.w = (frame.w - backdrop.x).max(0.);
        Some(
            div()
                .absolute()
                .inset_0()
                .when(!returning, |d| {
                    d.child(at(target).bg(cx.palette().sidebar).opacity(fade))
                })
                .child(
                    at(backdrop)
                        .bg(cx.palette().canvas)
                        .opacity((1. - progress).powi(3)),
                )
                .child(
                    at(rect)
                        .debug_selector(|| "ade-overview-flight".into())
                        .child(glass),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/overview_motion.rs"]
mod unit_tests;
