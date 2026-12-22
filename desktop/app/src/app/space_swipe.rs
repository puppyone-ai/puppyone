//! Shared horizontal navigation gesture for Home spaces and the Agent sidebar.
use gpui::{ScrollDelta, TouchPhase};
use std::time::{Duration, Instant};

/// Deliberate horizontal two-finger swipe distance required to commit one Space switch.
const SWIPE_COMMIT_PX: f32 = 84.;
/// Movement distance after which the gesture locks to horizontal vs vertical scrolling.
const SWIPE_AXIS_LOCK_PX: f32 = 10.;
/// Cooldown for discrete non-trackpad mouse wheel horizontal ticks (`ScrollDelta::Lines`).
const LINE_WHEEL_COOLDOWN: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SwipePhase {
    /// Not inside an active finger touch. On macOS, AppKit momentum events arrive
    /// after `TouchPhase::Ended` as `TouchPhase::Moved`; ignoring `Moved` while
    /// `Idle` makes momentum double-triggers impossible.
    #[default]
    Idle,
    /// Active finger touch tracking horizontal displacement.
    Tracking,
    /// Finger touch identified as vertical scrolling; ignored until fingers lift.
    LockedVertical,
    /// Already committed one Space switch during this physical finger touch.
    Committed,
}

/// Native macOS-grade two-finger horizontal swipe recognizer for switching spaces.
#[derive(Clone, Debug, Default)]
pub(super) struct SpaceSwipeGesture {
    phase: SwipePhase,
    accum_x: f32,
    accum_y: f32,
    /// Damped live follow-finger offset shown while tracking before commit.
    preview_x: f32,
    line_cooldown_until: Option<Instant>,
}

impl SpaceSwipeGesture {
    /// Processes one scroll-wheel event and returns `(step, needs_notify)` where
    /// `step` is `Some(-1)` (previous Space) or `Some(1)` (next Space) at most
    /// ONCE per physical finger touch.
    pub fn on_wheel(
        &mut self,
        touch_phase: TouchPhase,
        delta: ScrollDelta,
        now: Instant,
    ) -> (Option<isize>, bool) {
        match delta {
            ScrollDelta::Lines(lines) => {
                // Discrete mouse tilt-wheel (no touch phases): strictly gated by cooldown.
                let (dx, dy) = (lines.x, lines.y);
                if dx.abs() < 1.0 || dx.abs() <= dy.abs() * 1.5 {
                    return (None, false);
                }
                if self.line_cooldown_until.is_some_and(|until| now < until) {
                    return (None, false);
                }
                self.line_cooldown_until = Some(now + LINE_WHEEL_COOLDOWN);
                let step = if dx < 0. { 1 } else { -1 };
                (Some(step), false)
            }
            ScrollDelta::Pixels(pixels) => {
                let (dx, dy) = (f32::from(pixels.x), f32::from(pixels.y));
                match touch_phase {
                    TouchPhase::Started => {
                        let had_preview = self.preview_x != 0.;
                        self.phase = SwipePhase::Tracking;
                        self.accum_x = 0.;
                        self.accum_y = 0.;
                        self.preview_x = 0.;
                        (None, had_preview)
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        let had_preview = self.preview_x != 0.;
                        self.phase = SwipePhase::Idle;
                        self.accum_x = 0.;
                        self.accum_y = 0.;
                        self.preview_x = 0.;
                        (None, had_preview)
                    }
                    TouchPhase::Moved => {
                        if self.phase != SwipePhase::Tracking {
                            // Idle (momentum tail), LockedVertical, or Committed -> ignore!
                            return (None, false);
                        }
                        self.accum_x += dx;
                        self.accum_y += dy;
                        let total = self.accum_x.abs() + self.accum_y.abs();
                        if total >= SWIPE_AXIS_LOCK_PX
                            && self.accum_y.abs() >= self.accum_x.abs() * 0.85
                        {
                            let had_preview = self.preview_x != 0.;
                            self.phase = SwipePhase::LockedVertical;
                            self.preview_x = 0.;
                            return (None, had_preview);
                        }
                        if self.accum_x.abs() >= SWIPE_COMMIT_PX {
                            let step = if self.accum_x < 0. { 1 } else { -1 };
                            self.phase = SwipePhase::Committed;
                            self.accum_x = 0.;
                            self.accum_y = 0.;
                            self.preview_x = 0.;
                            return (Some(step), true);
                        }
                        let next_preview = if self.accum_x.abs() > 8.
                            && self.accum_x.abs() > self.accum_y.abs() * 1.2
                        {
                            (self.accum_x * 0.32).clamp(-28., 28.)
                        } else {
                            0.
                        };
                        let changed = (next_preview - self.preview_x).abs() > 0.4;
                        self.preview_x = next_preview;
                        (None, changed)
                    }
                }
            }
        }
    }

    pub fn preview_offset(&self) -> f32 {
        self.preview_x
    }
}
