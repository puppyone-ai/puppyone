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
mod unit_tests {
    use super::*;

    fn approx(a: f32, b: f32) {
        assert!(
            (a - b).abs() < 0.05,
            "expected {a:.3} ≈ {b:.3} (diff {:.4})",
            (a - b).abs()
        );
    }

    #[test]
    fn custom_cell_pitch_matches_animation_and_scroll_anchor() {
        let g = GridGeometry {
            width: 112.,
            pitch: 68.,
        };
        assert_eq!(g.grid_columns(366.), 3);
        assert_eq!(g.slot_pos(4, 3), (116., 68.));
        assert_eq!(
            g.anchored_scroll_top(GRID_PAD_TOP + 68. * 4., 3, 2, 90, 200.),
            GRID_PAD_TOP + 68. * 6.
        );
        let mut animator = GridReflow {
            geometry: g,
            ..Default::default()
        };
        let now = Instant::now();
        animator.sync_columns(3, 0., 0., false, now);
        animator.sync_columns(2, 0., 0., false, now);
        let (dx, dy) = animator.tile_offset(2, now);
        approx(dx, 232.);
        approx(dy, -68.);
    }

    #[test]
    fn responsive_grid_columns_follow_plan_a_fixed_pitch() {
        assert_eq!(GridGeometry::default().grid_columns(560.), 6);
        assert_eq!(GridGeometry::default().grid_columns(420.), 4);
        assert_eq!(GridGeometry::default().grid_columns(320.), 3);
        assert_eq!(GridGeometry::default().grid_columns(120.), 1);
    }

    #[test]
    fn initial_sync_does_not_animate_and_column_change_glides_from_exact_old_slot() {
        let t0 = Instant::now();
        let mut reflow = GridReflow::default();

        // First render at 4 columns: initializes cleanly without animation.
        assert!(!reflow.sync_columns(4, 0.0, 0.0, false, t0));
        assert!(!reflow.is_animating(t0));
        assert_eq!(reflow.tile_offset(4, t0), (0.0, 0.0));

        // Resize to 5 columns: item 4 moves from (0, 85) -> (344, 0).
        assert!(reflow.sync_columns(5, 0.0, 0.0, false, t0));
        assert!(reflow.is_animating(t0));

        // Frame 0 (t = 0): visual pos = new_slot + offset == exact old slot (0, 85)!
        let (dx0, dy0) = reflow.tile_offset(4, t0);
        approx(dx0, -4.0 * GRID_CELL_STEP);
        approx(dy0, GRID_ROW_HEIGHT);

        // Item 0 stays at (0, 0) -> zero offset throughout!
        assert_eq!(reflow.tile_offset(0, t0), (0.0, 0.0));

        // Midpoint (t = 120ms): cubic-bezier(0.2, 0.8, 0.2, 1.0) is front-loaded (> 0.5).
        let t_mid = t0 + Duration::from_millis(120);
        let (dx_mid, dy_mid) = reflow.tile_offset(4, t_mid);
        assert!(
            dx_mid > -0.5 * 4.0 * GRID_CELL_STEP && dx_mid < 0.0,
            "expected fast-out glide past midpoint, got dx={dx_mid}"
        );
        assert!(
            dy_mid > 0.0 && dy_mid < 0.5 * GRID_ROW_HEIGHT,
            "expected fast-out glide past midpoint, got dy={dy_mid}"
        );

        // End (t = 240ms): settles cleanly to (0, 0) and prunes to idle.
        let t_end = t0 + GRID_REFLOW_DURATION;
        assert!(!reflow.is_animating(t_end));
        assert_eq!(reflow.tile_offset(4, t_end), (0.0, 0.0));
        reflow.prune(t_end);
        assert!(reflow.active.is_none());
    }

    #[test]
    fn mid_flight_retargeting_is_subpixel_continuous_across_rapid_drags() {
        let t0 = Instant::now();
        let mut reflow = GridReflow::default();
        reflow.sync_columns(3, 0.0, 0.0, false, t0);

        // 3 -> 4 at t0
        reflow.sync_columns(4, 0.0, 0.0, false, t0);

        // Capture visual positions at t1 = t0 + 90ms right before 4 -> 5 retarget
        let t1 = t0 + Duration::from_millis(90);
        let visual_at = |r: &GridReflow, idx: usize, cols: usize, now: Instant| {
            let (sx, sy) = GridGeometry::default().slot_pos(idx, cols);
            let (dx, dy) = r.tile_offset(idx, now);
            (sx + dx, sy + dy)
        };
        let before_4_to_5: Vec<(f32, f32)> = (0..18).map(|i| visual_at(&reflow, i, 4, t1)).collect();

        // Retarget 4 -> 5 at t1
        assert!(reflow.sync_columns(5, 0.0, 0.0, false, t1));
        for (i, (bx, by)) in before_4_to_5.into_iter().enumerate() {
            let (ax, ay) = visual_at(&reflow, i, 5, t1);
            approx(ax, bx);
            approx(ay, by);
        }

        // Reverse 5 -> 3 at t2 = t1 + 70ms (mid-flight again!)
        let t2 = t1 + Duration::from_millis(70);
        let before_5_to_3: Vec<(f32, f32)> = (0..18).map(|i| visual_at(&reflow, i, 5, t2)).collect();
        assert!(reflow.sync_columns(3, 0.0, 0.0, false, t2));
        for (i, (bx, by)) in before_5_to_3.into_iter().enumerate() {
            let (ax, ay) = visual_at(&reflow, i, 3, t2);
            approx(ax, bx);
            approx(ay, by);
        }

        // Settles back to exact 3-column slots after 240ms.
        let t_done = t2 + GRID_REFLOW_DURATION;
        assert!(!reflow.is_animating(t_done));
        for i in 0..18 {
            assert_eq!(reflow.tile_offset(i, t_done), (0.0, 0.0));
        }
    }

    #[test]
    fn reduce_motion_snaps_immediately_without_gliding() {
        let t0 = Instant::now();
        let mut reflow = GridReflow::default();
        reflow.sync_columns(4, 0.0, 0.0, true, t0);
        assert!(!reflow.sync_columns(5, 0.0, 0.0, true, t0));
        assert!(!reflow.is_animating(t0));
        assert_eq!(reflow.tile_offset(4, t0), (0.0, 0.0));
    }

    #[test]
    fn scroll_anchoring_preserves_top_item_and_zero_visual_jump_when_scrolled() {
        let t0 = Instant::now();
        let mut reflow = GridReflow::default();
        reflow.sync_columns(4, 0.0, 0.0, false, t0);

        // 1,000 items, scrolled to row 100 (+12px sub-row offset) -> anchor item 400.
        let old_scroll = GRID_PAD_TOP + 100.0 * GRID_ROW_HEIGHT + 12.0;
        let new_scroll = GridGeometry::default().anchored_scroll_top(old_scroll, 4, 5, 1000, 600.0);
        // Item 400 moves from row 100 (4 cols) to row 80 (5 cols), preserving +12px!
        approx(new_scroll, GRID_PAD_TOP + 80.0 * GRID_ROW_HEIGHT + 12.0);

        assert!(reflow.sync_columns(5, old_scroll, new_scroll, false, t0));
        // Anchor item 400 stays vertically pinned on screen (`dy == 0`, `dx == 0`)!
        let (dx, dy) = reflow.tile_offset(400, t0);
        approx(dx, 0.0);
        approx(dy, 0.0);

        // Item 404 moved from (row 101, col 0) -> (row 80, col 4): local 1-row glide!
        let (dx4, dy4) = reflow.tile_offset(404, t0);
        approx(dx4, -4.0 * GRID_CELL_STEP);
        approx(dy4, GRID_ROW_HEIGHT);

        // Staying at top stays pinned at 0.0.
        assert_eq!(
            GridGeometry::default().anchored_scroll_top(0.0, 4, 5, 1000, 600.0),
            0.0
        );
    }

    #[test]
    fn narrowing_reports_exiting_bottom_tiles_so_viewport_edges_never_pop() {
        let t0 = Instant::now();
        let mut reflow = GridReflow::default();
        reflow.sync_columns(5, 0.0, 0.0, false, t0);
        // Narrow 5 -> 4 on a 600px viewport (~7 rows visible: items 0..28 rendered).
        reflow.sync_columns(4, 0.0, 0.0, false, t0);

        // Items 28..34 were on rows 5..6 at 5 cols, now belong to rows 7..8 (offscreen).
        // At t0 they are still visually inside the viewport and must be reported!
        let exiting = reflow.exiting_tiles(0..28, 100, 600.0, 0.0, t0);
        let exiting_ids: Vec<usize> = exiting.iter().map(|(idx, _, _)| *idx).collect();
        assert!(
            exiting_ids.contains(&28) && exiting_ids.contains(&34),
            "expected items 28..34 gliding out bottom, got {exiting_ids:?}"
        );
        // Item 28 starts at its exact 5-col slot: (col 3, row 5) = (258, 425).
        let &(_, x28, y28) = exiting.iter().find(|(i, _, _)| *i == 28).unwrap();
        approx(x28, 3.0 * GRID_CELL_STEP);
        approx(y28, 5.0 * GRID_ROW_HEIGHT);

        // After 240ms, animation is complete and exiting list is empty.
        assert!(
            reflow
                .exiting_tiles(0..28, 100, 600.0, 0.0, t0 + GRID_REFLOW_DURATION)
                .is_empty()
        );
    }
}
