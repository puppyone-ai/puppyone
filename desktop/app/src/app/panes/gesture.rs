//! The pane resize gesture: a port of `collapsiblePaneGesture.ts`, the pure
//! state machine every collapsible desktop pane drags with.
//!
//! Dragging a pane's edge resizes it within its range. Pulling it
//! `threshold` past its minimum arms a collapse: the pane previews closed at
//! once (with the pane motion), and only a retreat beyond the hysteresis
//! brings it back; releasing while armed commits the collapse. A pane that
//! starts collapsed previews open at its minimum as soon as it is pulled out
//! and opens only if the pull travelled `threshold`. Nothing is committed
//! until the pointer is released.
//!
//! Every native pane collapses to nothing and can always collapse; the
//! product's rail variant (`collapsedWidth`) and fixed panes
//! (`collapsible: false`) have no native user, so they are not ported.

/// Which edge of the window the pane sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Side {
    /// The Explorer: its trailing edge is dragged.
    Start,
    /// The right sidebar: its leading edge is dragged.
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// The edge follows the pointer.
    Resizing,
    /// Previewing closed (or staying closed): the frame animates.
    CollapsePreview,
    /// Previewing open again: the frame animates.
    ExpandPreview,
}

/// `CollapsiblePaneGestureConfig`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Config {
    pub side: Side,
    min: f32,
    max: f32,
    threshold: f32,
    hysteresis: f32,
}

/// `CollapsiblePaneGestureState`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Gesture {
    pub phase: Phase,
    pub preview_collapsed: bool,
    pub preview_width: f32,
    collapse_armed: bool,
    latest_expansion: f32,
    moved: bool,
    start_collapsed: bool,
    start_width: f32,
    start: (f32, f32),
}

/// `CollapsiblePaneGestureCommit`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Commit {
    /// Close; the width it reopens at.
    Collapse {
        restore_width: f32,
    },
    Expand {
        width: f32,
    },
    Resize {
        width: f32,
    },
}

/// `POINTER_DRAG_SLOP`: a press that moves less is a click.
const DRAG_SLOP: f32 = 4.;

fn normalize(v: f32) -> f32 {
    if v.is_finite() { v.max(0.).round() } else { 0. }
}
fn clamp(v: f32, min: f32, max: f32) -> f32 {
    normalize(v).max(min).min(max)
}

impl Config {
    /// `resolveCollapsiblePaneGestureConfig`: the pane on `side` resizes
    /// within `min..=max` and collapses once dragged `threshold` past `min`.
    pub fn new(side: Side, min: f32, max: f32, threshold: f32) -> Self {
        let min = normalize(min);
        let max = normalize(max).max(min);
        let threshold = clamp(threshold, 0., min);
        Self {
            side,
            min,
            max,
            threshold,
            hysteresis: clamp(24f32.min(threshold * 0.25), 0., threshold),
        }
    }
    /// The widths the pane may take while open.
    pub fn range(&self) -> (f32, f32) {
        (self.min, self.max)
    }
}

impl Gesture {
    /// `beginCollapsiblePaneGesture`.
    pub fn begin(config: &Config, point: (f32, f32), collapsed: bool, width: f32) -> Self {
        let start_width = if collapsed {
            0.
        } else {
            clamp(width, config.min, config.max)
        };
        Self {
            collapse_armed: false,
            latest_expansion: 0.,
            moved: false,
            phase: if collapsed {
                Phase::ExpandPreview
            } else {
                Phase::Resizing
            },
            preview_collapsed: collapsed,
            preview_width: start_width,
            start_collapsed: collapsed,
            start_width,
            start: point,
        }
    }

    /// `moveCollapsiblePaneGesture`.
    pub fn moved_to(self, config: &Config, point: (f32, f32)) -> Self {
        let side = if config.side == Side::Start { 1. } else { -1. };
        let delta = (point.0 - self.start.0) * side;
        let raw = self.start_width + delta;
        let moved =
            self.moved || (point.0 - self.start.0).hypot(point.1 - self.start.1) > DRAG_SLOP;
        if self.start_collapsed {
            let latest_expansion = delta.max(0.);
            if latest_expansion <= 0. {
                return Self {
                    latest_expansion,
                    moved,
                    phase: Phase::CollapsePreview,
                    preview_collapsed: true,
                    preview_width: 0.,
                    ..self
                };
            }
            // Snap from the collapsed edge to the minimum; once the pointer
            // is in range, direct manipulation takes over.
            return Self {
                latest_expansion,
                moved,
                phase: if raw >= config.min {
                    Phase::Resizing
                } else {
                    Phase::ExpandPreview
                },
                preview_collapsed: false,
                preview_width: clamp(raw, config.min, config.max),
                ..self
            };
        }
        let boundary = if config.threshold > 0. {
            config.min - config.threshold
        } else {
            0.
        };
        let remains_armed = self.collapse_armed && raw <= boundary + config.hysteresis;
        if raw <= boundary || remains_armed {
            return Self {
                collapse_armed: true,
                moved,
                phase: Phase::CollapsePreview,
                preview_collapsed: true,
                preview_width: 0.,
                ..self
            };
        }
        Self {
            collapse_armed: false,
            moved,
            // Leaving an armed preview is a transition back to the track.
            phase: if self.collapse_armed {
                Phase::ExpandPreview
            } else {
                Phase::Resizing
            },
            preview_collapsed: false,
            preview_width: clamp(raw, config.min, config.max),
            ..self
        }
    }

    /// `finishCollapsiblePaneGesture`.
    pub fn finish(&self, config: &Config) -> Option<Commit> {
        let resize = || {
            (self.preview_width != self.start_width).then_some(Commit::Resize {
                width: self.preview_width,
            })
        };
        if self.start_collapsed {
            return (self.moved && self.latest_expansion >= config.threshold).then_some(
                Commit::Expand {
                    width: self.preview_width,
                },
            );
        }
        if self.collapse_armed {
            return Some(Commit::Collapse {
                restore_width: config.min,
            });
        }
        resize()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/panes/gesture.rs"]
mod unit_tests;
