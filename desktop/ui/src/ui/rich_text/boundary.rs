//! Virtualized boundary capture and live copy-text assembly across visible
//! and scrolled-offscreen rows.
use super::geometry::{closest_index_for_position, project_run_range, text_rows_extent};
use super::objects::RunText;
use super::selection::SelectionFrame;
use gpui::{App, Pixels, Point, TextLayout};
use gpui_kit::base::{TextSelectionEndpoint, TextSelectionHandle};
use std::{ops::Range, rc::Rc};

pub(super) type RowTextProvider = Rc<dyn Fn(usize) -> Option<String>>;

pub(super) struct PaintedRun {
    pub(super) row_index: usize,
    pub(super) local_index: usize,
    pub(super) text: RunText,
    pub(super) layout: TextLayout,
    pub(super) join_before: &'static str,
    /// Accumulated window-space Y translation applied by `gpui-fast` scroll
    /// compositing since `layout` was painted (`0` on freshly prepainted rows).
    pub(super) visual_offset_y: Pixels,
}

#[inline]
pub(super) fn to_layout_space(
    window_point: Point<Pixels>,
    visual_offset_y: Pixels,
) -> Point<Pixels> {
    Point::new(window_point.x, window_point.y - visual_offset_y)
}

#[derive(Clone, Debug)]
pub(super) struct CapturedBoundary {
    pub(super) endpoint: Option<TextSelectionEndpoint>,
    pub(super) row_index: usize,
    pub(super) row_text: String,
    pub(super) prefix_end: usize,
    pub(super) suffix_start: usize,
}

impl CapturedBoundary {
    pub(super) fn prefix(&self) -> &str {
        &self.row_text[..self.prefix_end]
    }

    pub(super) fn suffix(&self) -> &str {
        &self.row_text[self.suffix_start..]
    }
}

/// Captures the split of whichever visible row contains `window_point`, so if
/// that row later scrolls offscreen in a virtualized list we retain exact text.
pub(super) fn capture_boundary(
    runs: &[PaintedRun],
    endpoint: TextSelectionEndpoint,
    window_point: Point<Pixels>,
) -> Option<CapturedBoundary> {
    let hit = runs
        .iter()
        .find(|run| {
            let (top, bottom) = text_rows_extent(&run.layout);
            let local_y = window_point.y - run.visual_offset_y;
            local_y >= top && local_y < bottom
        })
        .or_else(|| {
            // If the pointer landed in a vertical gap between blocks, anchor to
            // the preceding run (or the first visible run if above all text).
            runs.iter()
                .rev()
                .find(|run| text_rows_extent(&run.layout).0 + run.visual_offset_y <= window_point.y)
        })
        .or_else(|| runs.first())?;
    let row_index = hit.row_index;
    let mut row_text = String::new();
    let mut split: Option<(usize, usize)> = None;
    for run in runs.iter().filter(|r| r.row_index == row_index) {
        let (top, bottom) = text_rows_extent(&run.layout);
        let local_point = to_layout_space(window_point, run.visual_offset_y);
        let prev_end = row_text.len();
        if !row_text.is_empty() && !run.join_before.is_empty() && !run.text.source().is_empty() {
            row_text.push_str(run.join_before);
        }
        let run_start = row_text.len();
        row_text.push_str(run.text.source());
        if split.is_none() {
            if local_point.y < top {
                split = Some((prev_end, run_start));
            } else if local_point.y < bottom {
                let ix = closest_index_for_position(&run.text.display, &run.layout, local_point);
                // A selection touching an atom copies its whole source, even
                // when this boundary later scrolls out of the viewport.
                split = Some((
                    run_start + run.text.source_end(ix),
                    run_start + run.text.source_offset(ix),
                ));
            }
        }
    }
    let (prefix_end, suffix_start) = split.unwrap_or((row_text.len(), row_text.len()));
    Some(CapturedBoundary {
        endpoint: Some(endpoint),
        row_index,
        row_text,
        prefix_end,
        suffix_start,
    })
}

pub(super) fn append_run_text(out: &mut String, piece: &str, sep: &str) {
    if piece.is_empty() {
        return;
    }
    if !out.is_empty() && !sep.is_empty() {
        out.push_str(sep);
    }
    out.push_str(piece);
}

fn push_offscreen_rows(
    sections: &mut Vec<String>,
    range: Range<usize>,
    provider: &RowTextProvider,
) {
    for ix in range {
        if let Some(text) = provider(ix)
            && !text.is_empty()
        {
            sections.push(text);
        }
    }
}

/// Computes the exact currently selected text across visible and offscreen rows.
pub(super) fn copy_selected_text(
    handle: &TextSelectionHandle,
    frame: &SelectionFrame,
    select_all: bool,
    row_count: usize,
    row_text: Option<&RowTextProvider>,
    cx: &App,
) -> String {
    if select_all {
        let Some(provider) = row_text else {
            return collect_visible_all(&frame.runs);
        };
        let mut parts = Vec::new();
        push_offscreen_rows(&mut parts, 0..row_count, provider);
        return parts.join("\n\n");
    }

    let Some(snapshot) = handle.snapshot(cx) else {
        return String::new();
    };
    let Some(points) = snapshot.window_points() else {
        return String::new();
    };
    let (anchor_pt, cursor_pt) = (points.anchor(), points.cursor());
    let anchor_first =
        anchor_pt.y < cursor_pt.y || (anchor_pt.y == cursor_pt.y && anchor_pt.x <= cursor_pt.x);
    let (start_boundary, end_boundary) = if anchor_first {
        (
            frame.anchor_boundary.as_ref(),
            frame.cursor_boundary.as_ref(),
        )
    } else {
        (
            frame.cursor_boundary.as_ref(),
            frame.anchor_boundary.as_ref(),
        )
    };
    let first_visible = frame.runs.first().map(|r| r.row_index);
    let last_visible = frame.runs.last().map(|r| r.row_index);

    // Handle selections whose entire span has scrolled offscreen (both ends above
    // or both ends below the virtualized viewport) using captured boundaries.
    if let (Some(start_b), Some(end_b)) = (start_boundary, end_boundary) {
        let both_above = first_visible.is_some_and(|first| end_b.row_index < first);
        let both_below = last_visible.is_some_and(|last| start_b.row_index > last);
        if both_above || both_below || first_visible.is_none() {
            return stitch_offscreen_span(start_b, end_b, row_text);
        }
    }

    // Project every visible run live against the current snapshot so Cmd+C is
    // always up to date even before the next paint pass.
    let preserved = frame.reflow_ranges(snapshot.anchor(), snapshot.cursor());
    let mut visible_rows: Vec<(usize, String)> = Vec::new();
    for run in &frame.runs {
        let range = match &preserved {
            Some(ranges) => ranges.get(&(run.row_index, run.local_index)).cloned(),
            None => project_run_range(
                &run.text.display,
                &run.layout,
                to_layout_space(anchor_pt, run.visual_offset_y),
                to_layout_space(cursor_pt, run.visual_offset_y),
            ),
        };
        let Some(range) = range else {
            continue;
        };
        let slice = run.text.copy(range);
        if slice.is_empty() {
            continue;
        }
        if let Some((last_row, buf)) = visible_rows.last_mut()
            && *last_row == run.row_index
        {
            append_run_text(buf, slice, run.join_before);
        } else {
            visible_rows.push((run.row_index, slice.to_owned()));
        }
    }

    let mut sections: Vec<String> = Vec::new();
    if let (Some(first_vis), Some(provider), Some(start_b)) =
        (first_visible, row_text, start_boundary)
        && start_b.row_index < first_vis
    {
        if !start_b.suffix().is_empty() {
            sections.push(start_b.suffix().to_owned());
        }
        push_offscreen_rows(&mut sections, (start_b.row_index + 1)..first_vis, provider);
    }

    for (_, text) in visible_rows {
        sections.push(text);
    }

    if let (Some(last_vis), Some(provider), Some(end_b)) = (last_visible, row_text, end_boundary)
        && end_b.row_index > last_vis
    {
        push_offscreen_rows(&mut sections, (last_vis + 1)..end_b.row_index, provider);
        if !end_b.prefix().is_empty() {
            sections.push(end_b.prefix().to_owned());
        }
    }

    sections.join("\n\n")
}

pub(super) fn stitch_offscreen_span(
    start_b: &CapturedBoundary,
    end_b: &CapturedBoundary,
    row_text: Option<&RowTextProvider>,
) -> String {
    if start_b.row_index == end_b.row_index {
        let lo = start_b.suffix_start.min(end_b.prefix_end);
        let hi = start_b.suffix_start.max(end_b.prefix_end);
        return start_b.row_text.get(lo..hi).unwrap_or_default().to_owned();
    }
    let mut sections = Vec::new();
    if !start_b.suffix().is_empty() {
        sections.push(start_b.suffix().to_owned());
    }
    if let Some(provider) = row_text
        && start_b.row_index + 1 < end_b.row_index
    {
        push_offscreen_rows(
            &mut sections,
            (start_b.row_index + 1)..end_b.row_index,
            provider,
        );
    }
    if !end_b.prefix().is_empty() {
        sections.push(end_b.prefix().to_owned());
    }
    sections.join("\n\n")
}

fn collect_visible_all(runs: &[PaintedRun]) -> String {
    let mut rows: Vec<(usize, String)> = Vec::new();
    for run in runs {
        if let Some((last_row, buf)) = rows.last_mut()
            && *last_row == run.row_index
        {
            append_run_text(buf, run.text.source(), run.join_before);
        } else {
            rows.push((run.row_index, run.text.source().to_owned()));
        }
    }
    rows.into_iter()
        .map(|(_, s)| s)
        .collect::<Vec<_>>()
        .join("\n\n")
}
