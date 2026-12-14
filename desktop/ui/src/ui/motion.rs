//! Timed motion shared by every animated surface: a [`Timeline`] that owners
//! sample once per painted frame (requesting the next frame while it runs),
//! a [`FrameTimeline`] for motion that must show every step even when a frame
//! comes late (the pane frames), and the dev-capture freeze that holds all of
//! them at one point.
//!
//! Owners keep their own curve and plan (the pane frames ease in and out, the
//! Explorer disclosure uses the product's trapezoid); the timeline only says
//! how far along the motion is and when it is over.
//!
//! Motion that repeats while something runs uses [`looping::Loop`], and every
//! redraw motion asks for goes through one clock ([`redraw`]).
pub mod looping;
pub mod redraw;

pub use looping::{Loop, LoopExt};

use std::time::{Duration, Instant};

/// A motion that started at some instant and lasts `duration`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    started: Instant,
    duration: Duration,
    #[cfg(any(test, feature = "test-support"))]
    controlled_elapsed: Option<Duration>,
}
impl Timeline {
    /// A motion starting now.
    pub fn start(duration: Duration) -> Self {
        Self {
            started: Instant::now(),
            duration,
            #[cfg(any(test, feature = "test-support"))]
            controlled_elapsed: None,
        }
    }
    fn elapsed(&self) -> Duration {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(elapsed) = self.controlled_elapsed {
            return elapsed;
        }
        self.started.elapsed()
    }
    /// An instance-owned test clock; only explicit advancement passes time.
    #[cfg(any(test, feature = "test-support"))]
    pub fn controlled(duration: Duration) -> Self {
        Self {
            controlled_elapsed: Some(Duration::ZERO),
            ..Self::start(duration)
        }
    }
    /// Linear progress from `0` (start) to `1` (end), or the frozen point.
    pub fn time(&self) -> f32 {
        frozen_time().unwrap_or_else(|| {
            (self.elapsed().as_secs_f32() / self.duration.as_secs_f32()).clamp(0., 1.)
        })
    }
    /// The motion is over (never while frozen).
    pub fn finished(&self) -> bool {
        frozen_time().is_none() && self.elapsed() >= self.duration
    }
    /// Tests: let `by` pass on the motion's clock.
    #[cfg(any(test, feature = "test-support"))]
    pub fn advance(&mut self, by: Duration) {
        if let Some(elapsed) = &mut self.controlled_elapsed {
            *elapsed += by;
        } else {
            self.started -= by;
        }
    }
}

/// A motion that advances with the frames that show it: the first frame
/// shows its start, and each later frame advances it by the time since the
/// previous one, at most [`FrameTimeline::MAX_STEP`]. A frame that came late
/// slows the motion down instead of skipping to its end, so a busy frame at
/// the start never turns a 360ms close into a stall and a jump.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameTimeline {
    duration: Duration,
    elapsed: Duration,
    last: Option<Instant>,
}
impl FrameTimeline {
    /// The most one frame advances: two 60 Hz frames.
    pub const MAX_STEP: Duration = Duration::from_millis(33);
    pub fn new(duration: Duration) -> Self {
        Self {
            duration,
            elapsed: Duration::ZERO,
            last: None,
        }
    }
    /// One painted frame at `now`: linear progress from `0` to `1`, or the
    /// frozen point.
    pub fn tick(&mut self, now: Instant) -> f32 {
        if let Some(last) = self.last {
            self.elapsed += now.saturating_duration_since(last).min(Self::MAX_STEP);
        }
        self.last = Some(now);
        self.time()
    }
    /// Progress so far, or the frozen point.
    pub fn time(&self) -> f32 {
        frozen_time().unwrap_or_else(|| {
            (self.elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0., 1.)
        })
    }
    /// The motion is over (never while frozen).
    pub fn finished(&self) -> bool {
        frozen_time().is_none() && self.elapsed >= self.duration
    }
    /// Tests: let `by` pass on the motion's clock.
    #[cfg(any(test, feature = "test-support"))]
    pub fn advance(&mut self, by: Duration) {
        self.elapsed += by;
    }
}

/// Shared duration for sidebar/tree disclosure expand & collapse animations
/// (`EXPLORER_MOTION_DURATION_MS`).
pub const DISCLOSURE_DURATION: Duration = Duration::from_millis(220);
/// Share of a disclosure's duration spent accelerating (and again decelerating)
/// along the symmetric jerk-limited trapezoid (`EXPLORER_MOTION_RAMP_FRACTION`).
pub const DISCLOSURE_RAMP: f32 = 0.22;

/// Position along the product's symmetric jerk-limited trapezoidal velocity
/// profile (`getExplorerMotionProgress`), both input and output normalised to
/// `0..=1`: smooth start, constant-speed middle, smooth stop.
pub fn disclosure_progress(time: f32) -> f32 {
    let time = time.clamp(0., 1.);
    let plateau = 1. / (1. - DISCLOSURE_RAMP);
    if time < DISCLOSURE_RAMP {
        let ramp = time / DISCLOSURE_RAMP;
        return DISCLOSURE_RAMP * plateau * (ramp.powi(3) - 0.5 * ramp.powi(4));
    }
    if time > 1. - DISCLOSURE_RAMP {
        return 1. - disclosure_progress(1. - time);
    }
    DISCLOSURE_RAMP * plateau * 0.5 + (time - DISCLOSURE_RAMP) * plateau
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` at linear progress `t`: the curve is
/// solved for x by bisection, then evaluated for y.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let curve = |p1: f32, p2: f32, s: f32| {
        3. * (1. - s) * (1. - s) * s * p1 + 3. * (1. - s) * s * s * p2 + s * s * s
    };
    let (mut low, mut high) = (0f32, 1f32);
    for _ in 0..24 {
        let mid = (low + high) / 2.;
        if curve(x1, x2, mid) < t {
            low = mid;
        } else {
            high = mid;
        }
    }
    curve(y1, y2, (low + high) / 2.)
}
/// CSS `ease-in-out`.
pub fn ease_in_out(t: f32) -> f32 {
    cubic_bezier(0.42, 0., 0.58, 1., t)
}

/// Dev-capture only: `PUPPYONE_MOTION_AT=<0..1>` holds every motion at that
/// point of its timeline, so a capture shows one exact frame.
#[cfg(feature = "dev-capture")]
pub fn frozen_time() -> Option<f32> {
    static AT: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *AT.get_or_init(|| {
        std::env::var("PUPPYONE_MOTION_AT")
            .ok()
            .and_then(|at| at.parse().ok())
    })
}
#[cfg(not(feature = "dev-capture"))]
pub fn frozen_time() -> Option<f32> {
    None
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_timeline_runs_from_zero_to_one_and_then_finishes() {
        let mut timeline = Timeline::controlled(Duration::from_millis(200));
        assert_eq!(timeline.time(), 0.);
        assert!(!timeline.finished());
        timeline.advance(Duration::from_millis(100));
        assert_eq!(timeline.time(), 0.5);
        assert!(!timeline.finished());
        timeline.advance(Duration::from_millis(150));
        assert_eq!(timeline.time(), 1.);
        assert!(timeline.finished());
    }

    #[test]
    fn a_frame_timeline_starts_at_its_first_frame_and_absorbs_a_late_one() {
        let start = Instant::now();
        let mut timeline = FrameTimeline::new(Duration::from_millis(360));
        // However late the first frame is, it shows the start.
        assert_eq!(timeline.tick(start + Duration::from_millis(400)), 0.);
        // A 300ms hitch advances it by one step only.
        let late = start + Duration::from_millis(700);
        let after = timeline.tick(late);
        assert!((after - 33. / 360.).abs() < 1e-3, "{after}");
        // Frames on time advance by their own interval, to the end.
        let mut now = late;
        while !timeline.finished() {
            now += Duration::from_millis(16);
            timeline.tick(now);
        }
        assert_eq!(timeline.time(), 1.);
    }

    #[test]
    fn css_curves_hold_their_ends_and_shape() {
        for t in [0., 1.] {
            assert!((cubic_bezier(0.2, 0.7, 0.2, 1., t) - t).abs() < 1e-4);
            assert!((ease_in_out(t) - t).abs() < 1e-4);
        }
        assert!((ease_in_out(0.5) - 0.5).abs() < 1e-3);
        // `cubic-bezier(0.2, 0.7, 0.2, 1)` is front-loaded.
        assert!(cubic_bezier(0.2, 0.7, 0.2, 1., 0.25) > 0.6);
    }

    #[test]
    fn disclosure_progress_is_a_symmetric_jerk_limited_trapezoid() {
        assert_eq!(disclosure_progress(0.), 0.);
        assert!((disclosure_progress(1.) - 1.).abs() < 1e-6);
        assert!((disclosure_progress(0.5) - 0.5).abs() < 1e-6);
        for step in 1..50 {
            let t = step as f32 / 50.;
            assert!(
                (disclosure_progress(t) + disclosure_progress(1. - t) - 1.).abs() < 1e-5,
                "symmetric at {t}"
            );
            assert!(
                disclosure_progress(t) > disclosure_progress(t - 0.02),
                "monotonic at {t}"
            );
        }
        assert!(disclosure_progress(0.1) < 0.1);
        let speed = (disclosure_progress(0.55) - disclosure_progress(0.45)) / 0.1;
        assert!((speed - 1. / (1. - DISCLOSURE_RAMP)).abs() < 1e-4);
    }
}
