//! Small activity indicators.
//!
//! A spinner turns in twelve steps on one shared clock instead of animating
//! every frame. In GPUI a view that asks for the next frame re-renders with
//! every view above it, so a per-frame spinner re-renders the whole window
//! about 120 times a second for as long as it shows. The shared clock ticks
//! about 13 times a second and wakes only the views that drew a spinner in
//! the frame before.
use gpui::{prelude::*, *};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

/// One turn, as before: 900 ms.
const TURN: Duration = Duration::from_millis(900);
/// The turn's steps (a classic activity indicator's twelve).
const STEPS: u32 = 12;

/// The App's one spinner clock: the views that drew a spinner since the last
/// tick, and whether a tick is already scheduled.
struct Clock {
    epoch: Instant,
    pending: bool,
    views: HashSet<EntityId>,
}
impl Global for Clock {}

/// The step to draw now, after asking for a repaint of the current view at
/// the next step (none while motion is reduced).
fn step(window: &mut Window, cx: &mut App) -> u32 {
    if !cx.has_global::<Clock>() {
        cx.set_global(Clock {
            epoch: Instant::now(),
            pending: false,
            views: HashSet::new(),
        });
    }
    if cx.reduce_motion() {
        return 0;
    }
    let tick = TURN / STEPS;
    let clock = cx.global_mut::<Clock>();
    clock.views.insert(window.current_view());
    let elapsed = clock.epoch.elapsed();
    if !clock.pending {
        clock.pending = true;
        let timer = cx.background_executor().timer(tick);
        cx.spawn(async move |cx| {
            timer.await;
            cx.update(|cx| {
                let clock = cx.global_mut::<Clock>();
                clock.pending = false;
                for view in std::mem::take(&mut clock.views) {
                    cx.notify(view);
                }
            });
        })
        .detach();
    }
    ((elapsed.as_millis() / tick.as_millis().max(1)) % STEPS as u128) as u32
}

/// `.desktop-terminal-launcher-discovery-spinner`: a ring in `track` whose
/// top arc in `color` turns once every 900ms, in twelve steps.
#[derive(IntoElement)]
pub struct Spinner {
    id: ElementId,
    size: Pixels,
    track: Hsla,
    color: Hsla,
}
impl Spinner {
    pub fn new(id: impl Into<ElementId>, track: impl Into<Hsla>, color: impl Into<Hsla>) -> Self {
        Self {
            id: id.into(),
            size: px(11.),
            track: track.into(),
            color: color.into(),
        }
    }
}
impl RenderOnce for Spinner {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let turn = step(window, cx) as f32 / STEPS as f32;
        div()
            .id(self.id)
            .relative()
            .size(self.size)
            .child(
                svg()
                    .path("icons/spinner-track.svg")
                    .absolute()
                    .size(self.size)
                    .text_color(self.track),
            )
            .child(
                svg()
                    .path("icons/spinner-arc.svg")
                    .absolute()
                    .size(self.size)
                    .text_color(self.color)
                    .with_transformation(Transformation::rotate(radians(
                        turn * std::f32::consts::TAU,
                    ))),
            )
    }
}
