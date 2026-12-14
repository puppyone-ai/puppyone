//! Plan A fixed-spacing Grid reflow glide (`ade-files-resize/v1.html`).
//!
//! Geometry & motion match `v1.html` Plan A verbatim:
//! - Fixed tile width (`82px`), horizontal gap (`4px`, cell pitch `86px`),
//!   row pitch (`85px`), horizontal padding (`10px`), top padding (`6px`).
//! - Extra width below the next column breakpoint stays cleanly on the right
//!   so icons and spacing never stretch during resize drags.
//! - Whenever the column count changes, visible tiles glide smoothly along a
//!   straight line from their previous visual position to their new slot over
//!   `240ms` using `cubic-bezier(0.2, 0.8, 0.2, 1.0)`.
//! - Mid-flight retargeting (e.g. rapid `3 -> 4 -> 5 -> 4` drags) captures the
//!   exact in-flight visual position as a small convex combination of previous
//!   column counts (`O(1)` time & memory regardless of directory size — 20
//!   files or 100,000 files).
//! - Scroll anchoring preserves the top-left visible item when resizing while
//!   scrolled down, computing FLIP deltas in viewport space so `t = 0` has zero
//!   visual jump even when `scroll_top` changes or clamps.
//! - Reduce Motion disables gliding and snaps straight to the new slots.
use crate::ui::motion::cubic_bezier;
use std::{
    ops::Range,
    time::{Duration, Instant},
};

pub(super) const GRID_PAD_X: f32 = 10.;
pub(super) const GRID_PAD_TOP: f32 = 6.;
pub(super) const GRID_PAD_BOTTOM: f32 = 12.;
pub(super) const GRID_TILE_WIDTH: f32 = 82.;
pub(super) const GRID_COL_GAP: f32 = 4.;
#[cfg(test)]
pub(super) const GRID_CELL_STEP: f32 = GRID_TILE_WIDTH + GRID_COL_GAP; // 86.
pub(super) const GRID_ROW_HEIGHT: f32 = 85.;
pub(super) const GRID_REFLOW_DURATION: Duration = Duration::from_millis(240);

/// Maximum number of candidate exiting tiles inspected per term during a 240ms
/// reflow so decoration work stays strictly bounded `O(viewport)` even on huge
/// viewports or extreme column jumps.
const MAX_EXITING_SCAN_PER_TERM: usize = 160;

#[inline]
fn ease(t: f32) -> f32 {
    cubic_bezier(0.2, 0.8, 0.2, 1.0, t.clamp(0.0, 1.0))
}

/// Layout and animation must project the same row and column coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GridGeometry {
    pub width: f32,
    pub pitch: f32,
}
impl Default for GridGeometry {
    fn default() -> Self {
        Self {
            width: GRID_TILE_WIDTH,
            pitch: GRID_ROW_HEIGHT,
        }
    }
}
impl GridGeometry {
    /// Fixed-spacing Plan A (`ade-files-resize/v1.html`) column count:
    /// `10px` horizontal padding each side, `82px` fixed tile width, `4px` column
    /// gap (`86px` pitch). Extra width stays on the right instead of stretching tiles.
    pub(super) fn grid_columns(self, pane_width: f32) -> usize {
        if !pane_width.is_finite() || pane_width <= 0. {
            return 4;
        }
        let inner = (pane_width - 2. * GRID_PAD_X).max(self.width);
        ((inner + GRID_COL_GAP) / (self.width + GRID_COL_GAP))
            .floor()
            .max(1.) as usize
    }

    /// Canonical `(x, y)` slot position for `idx` in a `cols`-column Grid,
    /// measured relative to the grid's padded inner origin `(GRID_PAD_X, GRID_PAD_TOP)`.
    #[inline]
    pub(super) fn slot_pos(self, idx: usize, cols: usize) -> (f32, f32) {
        let cols = cols.max(1);
        let row = idx / cols;
        let col = idx % cols;
        (
            col as f32 * (self.width + GRID_COL_GAP),
            row as f32 * self.pitch,
        )
    }

    /// Computes the new `scroll_top` when reflowing from `old_cols` to `new_cols`:
    /// - If already at the top (`old_scroll_top <= 0.5`), stays pinned at `0.0`.
    /// - Otherwise preserves the top-left visible item (`anchor_row * old_cols`)
    ///   at its exact vertical sub-row offset, clamped to the new scroll range.
    pub(super) fn anchored_scroll_top(
        self,
        old_scroll_top: f32,
        old_cols: usize,
        new_cols: usize,
        item_count: usize,
        viewport_height: f32,
    ) -> f32 {
        if old_scroll_top <= 0.5 || item_count == 0 {
            return 0.0;
        }
        let old_cols = old_cols.max(1);
        let new_cols = new_cols.max(1);
        let old_inner_top = (old_scroll_top - GRID_PAD_TOP).max(0.0);
        let anchor_row = (old_inner_top / self.pitch).floor() as usize;
        let sub_row_px = old_scroll_top - (GRID_PAD_TOP + anchor_row as f32 * self.pitch);
        let anchor_idx = (anchor_row * old_cols).min(item_count - 1);
        let new_anchor_row = anchor_idx / new_cols;
        let desired = GRID_PAD_TOP + new_anchor_row as f32 * self.pitch + sub_row_px;

        let new_rows = item_count.div_ceil(new_cols);
        let content_height = GRID_PAD_TOP + GRID_PAD_BOTTOM + new_rows as f32 * self.pitch;
        let max_scroll = if viewport_height > 0.0 {
            (content_height - viewport_height).max(0.0)
        } else {
            desired.max(0.0)
        };
        desired.clamp(0.0, max_scroll)
    }
}

/// One weighted historical layout term in a mid-flight FLIP snapshot.
/// Because both `slot_pos` and `-scroll_top` combine linearly, merging terms
/// with the same `cols` keeps `from_terms.len()` bounded by the small number of
/// distinct column counts visited during a drag.
#[derive(Clone, Copy, Debug, PartialEq)]
struct BlendTerm {
    cols: usize,
    scroll_top: f32,
    weight: f32,
}

#[derive(Clone, Debug)]
struct ActiveReflow {
    from_terms: Vec<BlendTerm>,
    to_cols: usize,
    to_scroll_top: f32,
    started: Instant,
    duration: Duration,
}

impl ActiveReflow {
    fn progress(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return 1.0;
        }
        let elapsed = now.saturating_duration_since(self.started);
        if elapsed >= self.duration {
            return 1.0;
        }
        ease(elapsed.as_secs_f32() / self.duration.as_secs_f32())
    }
}

/// Per-`FilesBrowser` column-reflow animator. Idle between column transitions
/// with zero frame demand and `O(1)` memory regardless of folder size.
#[derive(Clone, Debug, Default)]
pub(super) struct GridReflow {
    pub geometry: GridGeometry,
    last_cols: Option<usize>,
    active: Option<ActiveReflow>,
}

impl GridReflow {
    /// Clears all state (folder navigation, workspace switch, view switch, or
    /// empty directory) so the next render initializes cleanly without gliding.
    pub fn reset(&mut self) {
        self.last_cols = None;
        self.active = None;
    }

    /// Most recently observed column count, if initialized for the current view.
    pub fn last_cols(&self) -> Option<usize> {
        self.last_cols
    }

    /// Drops a completed reflow animation so idle state stays completely clean.
    pub fn prune(&mut self, now: Instant) {
        if let Some(anim) = &self.active
            && now.saturating_duration_since(anim.started) >= anim.duration
        {
            self.active = None;
        }
    }

    /// Returns `true` while a `240ms` reflow glide still needs frames.
    pub fn is_animating(&self, now: Instant) -> bool {
        self.active
            .as_ref()
            .is_some_and(|anim| now.saturating_duration_since(anim.started) < anim.duration)
    }

    /// Synchronizes the animator with this frame's `new_cols` and scroll tops.
    ///
    /// - First call after mount/reset records `new_cols` without animating.
    /// - Same `cols` simply prunes any completed glide.
    /// - Different `cols` starts (or smoothly retargets) a `240ms` FLIP glide,
    ///   unless `reduce_motion` is `true`, in which case it snaps immediately.
    ///
    /// Returns `true` when a new glide animation started or retargeted.
    pub fn sync_columns(
        &mut self,
        new_cols: usize,
        old_scroll_top: f32,
        new_scroll_top: f32,
        reduce_motion: bool,
        now: Instant,
    ) -> bool {
        let new_cols = new_cols.max(1);
        self.prune(now);

        let Some(prev_cols) = self.last_cols else {
            self.last_cols = Some(new_cols);
            return false;
        };
        if prev_cols == new_cols {
            if reduce_motion {
                self.active = None;
            }
            return false;
        }

        self.last_cols = Some(new_cols);
        if reduce_motion {
            self.active = None;
            return false;
        }

        let from_terms = if let Some(prev) = self.active.take() {
            let p = prev.progress(now);
            let rem = (1.0 - p).max(0.0);
            // Account for any manual scrolling that occurred between `prev.started`
            // and `now` so the retargeted start position matches the exact current
            // screen pixel of every tile.
            let scroll_drift = old_scroll_top - prev.to_scroll_top;
            let mut merged: Vec<BlendTerm> = Vec::with_capacity(prev.from_terms.len() + 1);
            if rem > 1e-4 {
                for term in prev.from_terms {
                    let w = term.weight * rem;
                    if w > 1e-4 {
                        push_merged_term(
                            &mut merged,
                            BlendTerm {
                                cols: term.cols,
                                scroll_top: term.scroll_top + scroll_drift,
                                weight: w,
                            },
                        );
                    }
                }
            }
            if p > 1e-4 {
                push_merged_term(
                    &mut merged,
                    BlendTerm {
                        cols: prev.to_cols,
                        scroll_top: old_scroll_top,
                        weight: p,
                    },
                );
            }
            let total: f32 = merged.iter().map(|t| t.weight).sum();
            if total > 1e-4 {
                for term in &mut merged {
                    term.weight /= total;
                }
                merged
            } else {
                vec![BlendTerm {
                    cols: prev_cols,
                    scroll_top: old_scroll_top,
                    weight: 1.0,
                }]
            }
        } else {
            vec![BlendTerm {
                cols: prev_cols,
                scroll_top: old_scroll_top,
                weight: 1.0,
            }]
        };

        self.active = Some(ActiveReflow {
            from_terms,
            to_cols: new_cols,
            to_scroll_top: new_scroll_top,
            started: now,
            duration: GRID_REFLOW_DURATION,
        });
        true
    }

    /// Evaluates the relative `(dx, dy)` FLIP offset in logical pixels to apply
    /// to tile `idx` (on top of its new grid slot) at `now`.
    /// Returns `(0.0, 0.0)` when idle or once the glide finishes.
    #[inline]
    pub fn tile_offset(&self, idx: usize, now: Instant) -> (f32, f32) {
        let Some(anim) = &self.active else {
            return (0.0, 0.0);
        };
        let p = anim.progress(now);
        let rem = 1.0 - p;
        if rem <= 1e-4 {
            return (0.0, 0.0);
        }

        let (to_x, to_y) = self.geometry.slot_pos(idx, anim.to_cols);
        let to_vy = to_y - anim.to_scroll_top;
        let (mut from_x, mut from_vy) = (0.0f32, 0.0f32);
        for term in &anim.from_terms {
            let (tx, ty) = self.geometry.slot_pos(idx, term.cols);
            from_x += term.weight * tx;
            from_vy += term.weight * (ty - term.scroll_top);
        }
        ((from_x - to_x) * rem, (from_vy - to_vy) * rem)
    }

    /// Returns `(idx, cur_x, cur_y)` (in inner content coordinates relative to
    /// `(GRID_PAD_X, GRID_PAD_TOP)`) for tiles OUTSIDE `rendered_items` whose
    /// in-flight visual position currently intersects the scroll viewport.
    ///
    /// This prevents tiles near the bottom/top viewport edges from abruptly
    /// disappearing when narrowing (e.g. `5 -> 4` cols) pushes them just past
    /// `uniform_list`'s `visible_range` while they are still gliding offscreen.
    pub fn exiting_tiles(
        &self,
        rendered_items: Range<usize>,
        item_count: usize,
        viewport_height: f32,
        scroll_top: f32,
        now: Instant,
    ) -> Vec<(usize, f32, f32)> {
        let Some(anim) = &self.active else {
            return Vec::new();
        };
        if item_count == 0 || viewport_height <= 0.0 || !self.is_animating(now) {
            return Vec::new();
        }

        let mut candidates: Vec<usize> = Vec::new();
        for term in &anim.from_terms {
            let r_start = ((term.scroll_top - GRID_PAD_TOP) / self.geometry.pitch)
                .floor()
                .max(0.0) as usize;
            let r_end = ((term.scroll_top + viewport_height) / self.geometry.pitch)
                .ceil()
                .max(0.0) as usize;
            let start = r_start.saturating_mul(term.cols).min(item_count);
            let end = r_end
                .saturating_mul(term.cols)
                .min(item_count)
                .min(start.saturating_add(MAX_EXITING_SCAN_PER_TERM));
            for idx in start..end {
                if !rendered_items.contains(&idx) {
                    candidates.push(idx);
                }
            }
        }
        if candidates.is_empty() {
            return Vec::new();
        }
        candidates.sort_unstable();
        candidates.dedup();

        let vis_top = scroll_top - GRID_PAD_TOP;
        let vis_bottom = vis_top + viewport_height;
        let mut out = Vec::with_capacity(candidates.len());
        for idx in candidates {
            let (to_x, to_y) = self.geometry.slot_pos(idx, anim.to_cols);
            let (dx, dy) = self.tile_offset(idx, now);
            let cur_x = to_x + dx;
            let cur_y = to_y + dy;
            if cur_y + self.geometry.pitch > vis_top && cur_y < vis_bottom {
                out.push((idx, cur_x, cur_y));
            }
        }
        out
    }
}

fn push_merged_term(terms: &mut Vec<BlendTerm>, next: BlendTerm) {
    if let Some(existing) = terms.iter_mut().find(|t| t.cols == next.cols) {
        let combined = existing.weight + next.weight;
        if combined > 1e-6 {
            existing.scroll_top = (existing.scroll_top * existing.weight
                + next.scroll_top * next.weight)
                / combined;
            existing.weight = combined;
        }
    } else {
        terms.push(next);
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/workbench/unit/po_app/app/right_sidebar/files_browser/reflow.rs"]
mod unit_tests;
