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
    /// Path groups come from the last virtual-list projection. The first
    /// interaction can arrive before sync() has seen that projection.
    pub(super) fn remember(&mut self, key: &str, open: bool) {
        if !self.committed.contains_key(key) {
            self.committed.insert(key.to_owned(), open);
        }
    }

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
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/agent_sidebar/motion.rs"]
mod unit_tests;
