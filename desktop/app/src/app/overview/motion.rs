//! One moving copy above both pane clips. The grid reports actual prepaint
//! bounds (including scrolling); the destination uses the live monitor fit.
use super::*;
use std::time::Instant;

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
        let now = Instant::now();
        let first = flight.started.is_none();
        let elapsed = now.saturating_duration_since(*flight.started.get_or_insert(now));
        let progress =
            elapsed.as_secs_f32() * 1000. / visuals::sidebar().overview_flight_ms.max(1.);
        if cx.reduce_motion()
            || progress >= 1.
            || self.agent.sessions.read(cx).active_machine() != *machine
            || !self.sidebar.read(cx).viewing_screen(cx)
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
            super::super::right_sidebar::INSPECTOR_HEADER_HEIGHT,
            window,
            cx,
        );
        let target = if machine.is_local() {
            let inset = visuals::spacing().section;
            let width = (stage.w - inset * 2.).max(1.);
            Rect::new(stage.x + inset, stage.y + inset, width, width / ASPECT)
        } else {
            self.cloud.read(cx).screen.read(cx).drawer_display(stage)
        };
        let tile = tile.unwrap_or(target);
        let returning = flight.returning;
        let rect = if returning {
            interpolate(target, tile, progress)
        } else {
            interpolate(tile, target, progress)
        };
        let flight = self.agent.overview.flight.as_ref()?;
        let glass = self.computer_glass(&flight.computer, cx);
        let fade = ((1. - progress) * 5.).min(1.);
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
                        .child(glass)
                        .when(!returning, |d| d.opacity(fade)),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/overview_motion.rs"]
mod unit_tests;
