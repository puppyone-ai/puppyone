//! Pane open / close motion: port of `CollapsiblePaneFrame` and
//! `collapsible-pane.css`.
//!
//! Opening or closing the Explorer or the right sidebar moves the pane's
//! frame over 360ms (`--po-pane-motion-*`: `cubic-bezier(0.42, 0, 0.58, 1)`)
//! while the main pane follows. The frame's width is the only value that
//! moves: the content keeps its open width at the pane's outer edge (start
//! for the Explorer, end for the right sidebar), so rows and labels never
//! reflow mid-motion, and a closing pane stays painted until its frame has
//! closed. Window resizes and sash drags are direct manipulation and do not
//! animate, nor does anything when the system asks for reduced motion. A
//! toggle during the motion starts from what is on screen, so it reverses
//! smoothly.
//!
//! The motion runs on a [`FrameTimeline`]: it starts at the first frame that
//! shows it, and a late frame slows it down instead of skipping to its end.
use crate::ui::motion::FrameTimeline;
use gpui_kit::base::motion::Easing;
use std::time::{Duration, Instant};

/// `--po-pane-motion-duration`.
const DURATION: Duration = Duration::from_millis(360);

/// The Explorer's and the right sidebar's widths, in that order.
pub(super) type Widths = (f32, f32);

/// Explicit 4-state presentation phase of a collapsible side pane.
///
/// Separates committed logical intent (`open`) from mid-motion visual
/// presentation (`Opening` / `Closing`), so top-bar triggers, drawer chrome,
/// and hover locks react to one authoritative phase instead of guessing from
/// combinations of `open` and `frame.is_some()`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::app) enum PanePhase {
    /// Committed closed and fully settled off-screen (`width <= 0.5`).
    #[default]
    Closed,
    /// Committed open and actively animating in (`progress` in `0.0..=1.0`).
    Opening(f32),
    /// Committed open and fully settled on-screen.
    Open,
    /// Committed closed and actively animating out (`progress` in `0.0..=1.0`).
    Closing(f32),
}

/// Coarse 4-state discriminant of [`PanePhase`] without the per-frame `f32`
/// progress scalar, suitable for change-detection caches (`TopChromeState`) so
/// cached subtrees do not invalidate on every animation tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum PanePhaseKind {
    #[default]
    Closed,
    Opening,
    Open,
    Closing,
}

impl PanePhaseKind {
    pub const fn is_settled_closed(self) -> bool {
        matches!(self, Self::Closed)
    }
}

impl PanePhase {
    /// Coarse discriminant without the per-frame progress scalar.
    pub const fn kind(self) -> PanePhaseKind {
        match self {
            Self::Closed => PanePhaseKind::Closed,
            Self::Opening(_) => PanePhaseKind::Opening,
            Self::Open => PanePhaseKind::Open,
            Self::Closing(_) => PanePhaseKind::Closing,
        }
    }

    /// Settled phase matching a committed `open` boolean with no active motion.
    pub const fn settled(open: bool) -> Self {
        if open { Self::Open } else { Self::Closed }
    }

    /// True when the pane is committed open (`Opening` or `Open`).
    #[cfg_attr(not(test), allow(dead_code))]
    pub const fn is_committed_open(self) -> bool {
        matches!(self, Self::Opening(_) | Self::Open)
    }

    /// True when the pane is fully settled closed (`Closed`).
    pub const fn is_settled_closed(self) -> bool {
        matches!(self, Self::Closed)
    }

    /// True when the pane is actively sliding out (`Closing`).
    pub const fn is_closing(self) -> bool {
        matches!(self, Self::Closing(_))
    }

    /// True when the pane is mid-transition (`Opening` or `Closing`).
    #[cfg_attr(not(test), allow(dead_code))]
    pub const fn is_animating(self) -> bool {
        matches!(self, Self::Opening(_) | Self::Closing(_))
    }
}

fn phase_for(open: bool, shown: f32, target: f32, animating: bool, t: f32) -> PanePhase {
    if !animating {
        return PanePhase::settled(open);
    }
    if open {
        if shown < target - 0.5 {
            PanePhase::Opening(t)
        } else {
            PanePhase::Open
        }
    } else if shown > 0.5 {
        PanePhase::Closing(t)
    } else {
        PanePhase::Closed
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The frames this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MotionFrame {
    /// The frames' widths on screen.
    pub shown: Widths,
    /// While they move: the widths they started from (the content planes
    /// keep the wider of these and the target).
    pub from: Option<Widths>,
    /// Authoritative 4-state presentation phase for `(start, end)`.
    pub phases: (PanePhase, PanePhase),
}

#[derive(Default)]
pub(super) struct PaneMotion {
    /// Which panes were open at the last frame.
    open: Option<(bool, bool)>,
    /// The widths the last frame showed.
    shown: Option<Widths>,
    /// Where the running motion started, and its timeline.
    running: Option<(Widths, FrameTimeline)>,
}
impl PaneMotion {
    /// `target`: the settled widths of the panes `open` now; `now`: this
    /// frame's time.
    pub fn frame(
        &mut self,
        open: (bool, bool),
        target: Widths,
        animate: bool,
        now: Instant,
    ) -> MotionFrame {
        if self.open != Some(open) {
            self.running = self
                .shown
                .filter(|_| animate && self.open.is_some())
                .map(|shown| (shown, FrameTimeline::new(DURATION)));
            self.open = Some(open);
        }
        let Some((from, timeline)) = self.running.as_mut().filter(|_| animate) else {
            self.running = None;
            self.shown = Some(target);
            return MotionFrame {
                shown: target,
                from: None,
                phases: (PanePhase::settled(open.0), PanePhase::settled(open.1)),
            };
        };
        let from = *from;
        let t = Easing::EaseInOut.sample(timeline.tick(now));
        let finished = timeline.finished();
        if finished {
            self.running = None;
        }
        let shown = (lerp(from.0, target.0, t), lerp(from.1, target.1, t));
        self.shown = Some(shown);
        let animating = !finished;
        let phases = (
            phase_for(open.0, shown.0, target.0, animating, t),
            phase_for(open.1, shown.1, target.1, animating, t),
        );
        MotionFrame {
            shown,
            from: Some(from),
            phases,
        }
    }
    /// A frame is moving (more frames are needed).
    pub fn running(&self) -> bool {
        self.running.is_some()
    }
    /// Tests: let `by` pass on the running motion's clock.
    #[cfg(test)]
    pub fn advance(&mut self, by: Duration) {
        if let Some((_, timeline)) = &mut self.running {
            timeline.advance(by);
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn closing_moves_the_frame_from_what_was_shown() {
        let mut motion = PaneMotion::default();
        let now = Instant::now();
        let settled = motion.frame((true, false), (320., 0.), true, now);
        assert_eq!(settled.shown, (320., 0.));
        assert!(!motion.running(), "the first frame settles");
        // The first frame of the close still shows the open pane.
        let first = motion.frame((false, false), (0., 0.), true, now);
        assert_eq!(first.shown, (320., 0.));
        assert_eq!(first.from, Some((320., 0.)));
        assert!(motion.running());
        let mid = motion.frame((false, false), (0., 0.), true, now + DURATION / 2);
        assert!(mid.shown.0 > 0. && mid.shown.0 < 320.);
        motion.advance(DURATION);
        let last = motion.frame((false, false), (0., 0.), true, now + DURATION);
        assert_eq!(last.shown, (0., 0.));
        assert!(!motion.running());
    }

    #[test]
    fn a_toggle_mid_motion_reverses_from_the_screen() {
        let mut motion = PaneMotion::default();
        let now = Instant::now();
        motion.frame((true, false), (320., 0.), true, now);
        motion.frame((false, false), (0., 0.), true, now);
        let mid = motion.frame((false, false), (0., 0.), true, now + DURATION / 2);
        let back = motion.frame((true, false), (320., 0.), true, now + DURATION / 2);
        assert_eq!(back.from, Some(mid.shown));
        assert_eq!(back.shown, mid.shown);
    }

    #[test]
    fn resizes_and_reduced_motion_do_not_animate() {
        let mut motion = PaneMotion::default();
        let now = Instant::now();
        motion.frame((true, false), (320., 0.), true, now);
        assert_eq!(
            motion.frame((true, false), (280., 0.), true, now).shown,
            (280., 0.)
        );
        let closed = motion.frame((false, false), (0., 0.), false, now);
        assert_eq!(closed.shown, (0., 0.));
        assert_eq!(closed.phases, (PanePhase::Closed, PanePhase::Closed));
        assert!(!motion.running());
    }

    #[test]
    fn pane_phase_tracks_full_open_close_and_mid_motion_reversals() {
        let mut motion = PaneMotion::default();
        let now = Instant::now();
        // Cold start settles immediately.
        let cold = motion.frame((true, false), (320., 0.), true, now);
        assert_eq!(cold.phases, (PanePhase::Open, PanePhase::Closed));
        assert!(cold.phases.1.is_settled_closed());

        // Frame 0 of opening right pane immediately enters Opening(0.0) even
        // while shown width is still 0px, so collapsed triggers hide on frame 0.
        let open_start = motion.frame((true, true), (320., 420.), true, now);
        assert_eq!(open_start.shown.1, 0.);
        assert_eq!(open_start.phases.1, PanePhase::Opening(0.));
        assert!(open_start.phases.1.is_committed_open());
        assert!(!open_start.phases.1.is_settled_closed());
        assert!(open_start.phases.1.is_animating());

        // Mid-open: Opening(t) with 0 < t < 1.
        let open_mid = motion.frame((true, true), (320., 420.), true, now + DURATION / 2);
        assert!(matches!(open_mid.phases.1, PanePhase::Opening(p) if p > 0. && p < 1.));

        // Settled open.
        motion.advance(DURATION);
        let open_end = motion.frame((true, true), (320., 420.), true, now + DURATION);
        assert_eq!(open_end.phases.1, PanePhase::Open);
        assert!(!open_end.phases.1.is_animating());

        // Frame 0 of closing right pane enters Closing(0.0) while full width stays visible.
        let close_start = motion.frame((true, false), (320., 0.), true, now + DURATION);
        assert_eq!(close_start.shown.1, 420.);
        assert_eq!(close_start.phases.1, PanePhase::Closing(0.));
        assert!(close_start.phases.1.is_closing());
        assert!(!close_start.phases.1.is_settled_closed());

        // Mid-close: still Closing(t).
        let close_mid = motion.frame(
            (true, false),
            (320., 0.),
            true,
            now + DURATION + DURATION / 2,
        );
        assert!(matches!(close_mid.phases.1, PanePhase::Closing(p) if p > 0. && p < 1.));

        // Mid-close reversal back to open flips immediately to Opening.
        let reversed = motion.frame(
            (true, true),
            (320., 420.),
            true,
            now + DURATION + DURATION / 2,
        );
        assert!(matches!(reversed.phases.1, PanePhase::Opening(_)));
        assert!(!reversed.phases.1.is_closing());

        // Reduced motion skips transitional phases cleanly.
        let reduced = motion.frame((true, false), (320., 0.), false, now + DURATION * 2);
        assert_eq!(reduced.phases.1, PanePhase::Closed);
    }
}
