//! Disclosure motion for [`AgentSidebar`]: mirrors IDE View's Explorer
//! disclosure feel (220ms symmetric jerk-limited trapezoid curve, smooth
//! chevron rotation, top-to-bottom reveal on open and inert bottom-to-top
//! retraction on close, seamless mid-flight reversal, hydration guard, and
//! full reduced-motion compliance).
use crate::ui::motion::{DISCLOSURE_DURATION, Timeline, disclosure_progress};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Transition {
    from: f32,
    to: f32,
    timeline: Timeline,
}

impl Transition {
    fn openness(&self) -> f32 {
        let eased = disclosure_progress(self.timeline.time());
        (self.from + (self.to - self.from) * eased).clamp(0., 1.)
    }

    fn finished(&self) -> bool {
        self.timeline.finished()
    }
}

/// One collapsible group's painted disclosure state for the current frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DisclosureFrame {
    /// `0.0` (folded) through `1.0` (expanded), eased along the trapezoid curve.
    pub openness: f32,
    /// Whether the group is actively transitioning this frame.
    pub animating: bool,
    /// Logically closed, yet still painting inert retracting ghost rows.
    pub closing_ghost: bool,
}

/// Tracks committed fold states and active disclosure timelines across all
/// collapsible groups (This Mac, each Cloud Computer, and every Space).
#[derive(Default)]
pub(in crate::app) struct SidebarMotion {
    hydrated: bool,
    committed: HashMap<String, bool>,
    transitions: HashMap<String, Transition>,
}

impl SidebarMotion {
    /// Commits each group's current open state and updates active timelines.
    ///
    /// - `suspend`: active search temporarily forces groups open without
    ///   changing the user's fold arrangement; cancel transitions and preserve
    ///   committed fold states so clearing search never plays bogus animations.
    /// - `animate`: false when reduced motion is enabled.
    ///
    /// Returns `true` while at least one transition is still running and the
    /// sidebar must request the next animation frame.
    pub(super) fn sync(&mut self, groups: &[(&str, bool)], suspend: bool, animate: bool) -> bool {
        self.sync_with(groups, suspend, animate, Timeline::start)
    }

    fn sync_with(
        &mut self,
        groups: &[(&str, bool)],
        suspend: bool,
        animate: bool,
        mut make_timeline: impl FnMut(Duration) -> Timeline,
    ) -> bool {
        if suspend {
            self.transitions.clear();
            return false;
        }

        if !self.hydrated {
            self.hydrated = true;
            for &(key, open) in groups {
                self.committed.insert(key.to_owned(), open);
            }
            return false;
        }

        let live_keys: HashSet<&str> = groups.iter().map(|&(k, _)| k).collect();
        self.committed.retain(|k, _| live_keys.contains(k.as_str()));
        self.transitions
            .retain(|k, _| live_keys.contains(k.as_str()));

        for &(key, open) in groups {
            match self.committed.get(key).copied() {
                None => {
                    // Newly appearing computer (e.g. cloud catalog hydration) or
                    // freshly created Space commits directly without folding in.
                    self.committed.insert(key.to_owned(), open);
                }
                Some(was_open) if was_open != open => {
                    self.committed.insert(key.to_owned(), open);
                    if animate {
                        let current = self
                            .transitions
                            .get(key)
                            .map(Transition::openness)
                            .unwrap_or(if was_open { 1. } else { 0. });
                        let target = if open { 1. } else { 0. };
                        let span = (target - current).abs().clamp(0.05, 1.);
                        let duration = DISCLOSURE_DURATION.mul_f32(span);
                        self.transitions.insert(
                            key.to_owned(),
                            Transition {
                                from: current,
                                to: target,
                                timeline: make_timeline(duration),
                            },
                        );
                    } else {
                        self.transitions.remove(key);
                    }
                }
                Some(_) => {
                    if !animate {
                        self.transitions.remove(key);
                    }
                }
            }
        }

        self.transitions.retain(|_, tr| !tr.finished());
        !self.transitions.is_empty()
    }

    /// Current frame state for `key` whose logical open state is `open`.
    pub(super) fn frame(&self, key: &str, open: bool) -> DisclosureFrame {
        if let Some(tr) = self.transitions.get(key) {
            let openness = tr.openness();
            DisclosureFrame {
                openness,
                animating: true,
                closing_ghost: !open && openness > 0.,
            }
        } else {
            DisclosureFrame {
                openness: if open { 1. } else { 0. },
                animating: false,
                closing_ghost: false,
            }
        }
    }

    /// Disclosure progress (`0` closed .. `1` open) while `key` animates.
    #[cfg(test)]
    pub fn disclosure(&self, key: &str) -> Option<f32> {
        self.transitions.get(key).map(Transition::openness)
    }

    /// Whether any disclosure transition is currently active.
    pub fn is_running(&self) -> bool {
        !self.transitions.is_empty()
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn hydration_and_newly_discovered_groups_do_not_animate() {
        let mut motion = SidebarMotion::default();
        assert!(!motion.sync_with(
            &[("machine:local", true)],
            false,
            true,
            Timeline::controlled
        ));
        assert!(!motion.is_running());

        // Cloud machine arrives later via catalog hydration: no spurious animation.
        assert!(!motion.sync_with(
            &[("machine:local", true), ("machine:cloud-a", false)],
            false,
            true,
            Timeline::controlled,
        ));
        assert!(!motion.is_running());
    }

    #[test]
    fn opening_and_closing_follow_the_trapezoid_curve_and_settle() {
        let mut motion = SidebarMotion::default();
        motion.sync_with(
            &[("machine:local", true), ("machine:cloud-a", false)],
            false,
            true,
            Timeline::controlled,
        );

        // Expand cloud-a.
        assert!(motion.sync_with(
            &[("machine:local", true), ("machine:cloud-a", true)],
            false,
            true,
            Timeline::controlled,
        ));
        let start = motion.frame("machine:cloud-a", true);
        assert!(start.animating);
        assert!(!start.closing_ghost);
        assert!(start.openness < 0.001);

        // Halfway through 220ms, symmetric trapezoid is at 0.5.
        motion
            .transitions
            .get_mut("machine:cloud-a")
            .unwrap()
            .timeline
            .advance(DISCLOSURE_DURATION / 2);
        let mid = motion.frame("machine:cloud-a", true);
        assert!((mid.openness - 0.5).abs() < 0.001);

        // Finish open.
        motion
            .transitions
            .get_mut("machine:cloud-a")
            .unwrap()
            .timeline
            .advance(DISCLOSURE_DURATION / 2);
        assert!(!motion.sync_with(
            &[("machine:local", true), ("machine:cloud-a", true)],
            false,
            true,
            Timeline::controlled,
        ));
        let settled = motion.frame("machine:cloud-a", true);
        assert!(!settled.animating);
        assert_eq!(settled.openness, 1.);

        // Close cloud-a: paints closing ghost while retracting 1 -> 0.
        assert!(motion.sync_with(
            &[("machine:local", true), ("machine:cloud-a", false)],
            false,
            true,
            Timeline::controlled,
        ));
        let closing_start = motion.frame("machine:cloud-a", false);
        assert!(closing_start.animating);
        assert!(closing_start.closing_ghost);
        assert!((closing_start.openness - 1.).abs() < 0.001);

        motion
            .transitions
            .get_mut("machine:cloud-a")
            .unwrap()
            .timeline
            .advance(DISCLOSURE_DURATION / 2);
        let closing_mid = motion.frame("machine:cloud-a", false);
        assert!(closing_mid.closing_ghost);
        assert!((closing_mid.openness - 0.5).abs() < 0.001);
    }

    #[test]
    fn mid_flight_reversal_continues_from_current_openness_without_jumping() {
        let mut motion = SidebarMotion::default();
        motion.sync_with(&[("machine:cloud-a", false)], false, true, Timeline::controlled);
        motion.sync_with(&[("machine:cloud-a", true)], false, true, Timeline::controlled);
        motion
            .transitions
            .get_mut("machine:cloud-a")
            .unwrap()
            .timeline
            .advance(DISCLOSURE_DURATION / 2);
        let mid = motion.frame("machine:cloud-a", true).openness;
        assert!((mid - 0.5).abs() < 0.001);

        // User clicks again mid-open to close: starts cleanly from 0.5 instead of jumping to 1.0.
        assert!(motion.sync_with(&[("machine:cloud-a", false)], false, true, Timeline::controlled));
        let reversed = motion.frame("machine:cloud-a", false);
        assert!(reversed.closing_ghost);
        assert!((reversed.openness - 0.5).abs() < 0.001);
    }

    #[test]
    fn reduced_motion_and_search_suspension_never_animate() {
        let mut motion = SidebarMotion::default();
        motion.sync_with(&[("machine:cloud-a", false)], false, true, Timeline::controlled);

        // Search forces everything open while suspended; clearing search does not animate.
        assert!(!motion.sync_with(&[("machine:cloud-a", true)], true, true, Timeline::controlled));
        assert!(!motion.sync_with(&[("machine:cloud-a", false)], false, true, Timeline::controlled));

        // Reduced motion lands at once.
        assert!(!motion.sync_with(&[("machine:cloud-a", true)], false, false, Timeline::controlled));
        let frame = motion.frame("machine:cloud-a", true);
        assert!(!frame.animating);
        assert_eq!(frame.openness, 1.);
    }
}
