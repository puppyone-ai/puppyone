//! One clock for every redraw that motion asks for.
//!
//! A moving surface says when its picture next changes
//! ([`redraw_at`]); the clock wakes once for the earliest of those moments
//! and redraws every view that is due by then, together. Views that ask for
//! nearby moments share one redraw, and nothing wakes when nothing moves.
use gpui::{App, EntityId, Global, Window};
use std::{collections::HashMap, time::Instant};

/// Views due within this of the moment the clock wakes are redrawn with it
/// (a 120 Hz frame), so motion at nearby paces shares redraws.
const SLACK: std::time::Duration = std::time::Duration::from_millis(8);

#[derive(Default)]
struct Redraws {
    /// The earliest moment each view asked to be redrawn at.
    due: HashMap<EntityId, Instant>,
    /// The moment the clock is set to wake at.
    armed: Option<Instant>,
}

impl Global for Redraws {}

/// Redraws the view being drawn at `when` (or a few milliseconds earlier,
/// with other views due then). Ask again on each draw to keep moving.
pub fn redraw_at(when: Instant, window: &Window, cx: &mut App) {
    let view = window.current_view();
    let redraws = cx.default_global::<Redraws>();
    let due = redraws.due.entry(view).or_insert(when);
    if when < *due {
        *due = when;
    }
    arm(cx);
}

/// Views waiting for a redraw (tests and diagnostics).
pub fn waiting(cx: &mut App) -> usize {
    cx.default_global::<Redraws>().due.len()
}

/// Sets the clock for the earliest due moment, unless it is already set at
/// or before it.
fn arm(cx: &mut App) {
    let redraws = cx.default_global::<Redraws>();
    let Some(earliest) = redraws.due.values().min().copied() else {
        return;
    };
    if redraws.armed.is_some_and(|armed| armed <= earliest) {
        return;
    }
    redraws.armed = Some(earliest);
    let executor = cx.background_executor().clone();
    let wait = earliest.saturating_duration_since(executor.now());
    cx.spawn(async move |cx| {
        executor.timer(wait).await;
        cx.update(|cx| wake(earliest, cx));
    })
    .detach();
}

fn wake(set_for: Instant, cx: &mut App) {
    let now = cx.background_executor().now();
    let redraws = cx.default_global::<Redraws>();
    if redraws.armed == Some(set_for) {
        redraws.armed = None;
    }
    let mut views = Vec::new();
    redraws.due.retain(|view, due| {
        let ready = *due <= now + SLACK;
        if ready {
            views.push(*view);
        }
        !ready
    });
    for view in views {
        cx.notify(view);
    }
    arm(cx);
}
