//! Pure geometric projection and highlight fragment math over GPUI `TextLayout`.
use gpui::{Pixels, Point, TextLayout, point, px};
use std::iter::once;
use std::ops::Range;

/// Top of the first laid-out row and bottom of the last laid-out row of `layout`.
pub(super) fn text_rows_extent(layout: &TextLayout) -> (Pixels, Pixels) {
    let top = layout.bounds().top();
    let line_height = layout.line_height();
    let lines = layout.line_layouts();
    let mut total_height = Pixels::ZERO;
    for line in &lines {
        total_height += line.size(line_height).height;
    }
    if total_height <= Pixels::ZERO {
        (top, top + line_height)
    } else {
        (top, top + total_height)
    }
}

/// Maps a window point to the closest UTF-8 character boundary byte index in
/// `layout` in $O(\text{lines} + \log(\text{glyphs}))$.
pub(super) fn closest_index_for_position(
    text: &str,
    layout: &TextLayout,
    position: Point<Pixels>,
) -> usize {
    let bounds = layout.bounds();
    if position.y < bounds.top() {
        return 0;
    }
    let line_height = layout.line_height();
    let lines = layout.line_layouts();
    let mut line_origin = bounds.origin;
    let mut line_start_ix = 0usize;
    for line in &lines {
        let line_h = line.size(line_height).height;
        let line_bottom = line_origin.y + line_h;
        if position.y >= line_bottom {
            line_origin.y = line_bottom;
            line_start_ix += line.len() + 1;
            continue;
        }
        // Clamp y strictly inside [0, line_h) so `wrapped_line_ix` never overflows
        // even for very tall wrapped paragraphs.
        let rel_y = (position.y - line_origin.y)
            .max(Pixels::ZERO)
            .min((line_h - line_height * 0.01).max(Pixels::ZERO));
        let rel = point(position.x - line_origin.x, rel_y);
        let ix = match line.closest_index_for_position(rel, line_height) {
            Ok(ix) | Err(ix) => ix,
        };
        return (line_start_ix + ix).min(text.len());
    }
    text.len()
}

/// Fast $O(\text{lines})$ selection range projection for one laid-out text run,
/// with $O(1)$ fast paths for runs strictly outside or strictly inside the band.
pub(super) fn project_run_range(
    text: &str,
    layout: &TextLayout,
    anchor: Point<Pixels>,
    cursor: Point<Pixels>,
) -> Option<Range<usize>> {
    if text.is_empty() || text.len() != layout.len() {
        return None;
    }
    let (rows_top, rows_bottom) = text_rows_extent(layout);
    let band_top = anchor.y.min(cursor.y);
    let band_bottom = anchor.y.max(cursor.y);
    if rows_bottom <= band_top || rows_top > band_bottom {
        return None;
    }
    if band_top < rows_top && band_bottom >= rows_bottom {
        return Some(0..text.len());
    }
    let a = closest_index_for_position(text, layout, anchor);
    let b = closest_index_for_position(text, layout, cursor);
    let (start, end) = if a <= b { (a, b) } else { (b, a) };
    (start < end).then_some(start..end)
}

/// Highlight line fragments of `range` as `(left, line_top, right)` in window space.
pub(super) fn selection_fragments(
    layout: &TextLayout,
    range: Range<usize>,
) -> Vec<(Pixels, Pixels, Pixels)> {
    let (Some(start), Some(end)) = (
        layout.position_for_index(range.start),
        layout.position_for_index(range.end),
    ) else {
        return vec![];
    };
    let bounds = layout.bounds();
    let line = layout.line_height();
    if (start.y - end.y).abs() < px(0.5) {
        return vec![(start.x, start.y, end.x)];
    }
    let mut out = vec![(start.x, start.y, bounds.right())];
    let mut y = start.y + line;
    while y + px(0.5) < end.y {
        out.push((bounds.left(), y, bounds.right()));
        y += line;
    }
    if end.x > bounds.left() {
        out.push((bounds.left(), end.y, end.x));
    }
    out
}

/// Line fragments of an inline span (a code pill or a reference chip) as
/// `(left, line_top, right)` in window space, one per line the span's ink is on.
///
/// GPUI places an index that falls exactly on a soft wrap at the end of the
/// line before it, so [`selection_fragments`] would start a span that begins
/// the next line with a bar from the previous line's end to the paragraph's
/// right edge, one that comes and goes as a resize moves the wrap. Here each
/// character is placed on the line it is drawn on, a fragment ends where its
/// line's text ends, and a fragment holding only the span's padding spaces is
/// dropped.
pub(super) fn span_fragments(
    text: &str,
    layout: &TextLayout,
    range: Range<usize>,
) -> Vec<(Pixels, Pixels, Pixels)> {
    fragments_by_line(text, range, layout.bounds().left(), |ix| {
        layout.position_for_index(ix)
    })
}

/// [`span_fragments`] over any `position` that places a wrap-boundary index
/// at the end of the line before it, as GPUI does; `left` starts every
/// wrapped line.
pub(super) fn fragments_by_line(
    text: &str,
    range: Range<usize>,
    left: Pixels,
    position: impl Fn(usize) -> Option<Point<Pixels>>,
) -> Vec<(Pixels, Pixels, Pixels)> {
    let Some(span) = text.get(range.clone()) else {
        return vec![];
    };
    let mut out = Vec::new();
    // (left, top, right, has ink) of the fragment being built.
    let mut piece: Option<(Pixels, Pixels, Pixels, bool)> = None;
    let mut chars = span
        .char_indices()
        .map(|(offset, c)| (range.start + offset, Some(c)))
        .chain(once((range.end, None)))
        .peekable();
    let Some(mut before) = chars.next().and_then(|(ix, c)| Some((position(ix)?, c))) else {
        return vec![];
    };
    for (ix, c) in chars {
        let Some(after) = position(ix) else {
            return vec![];
        };
        let Some(drawn) = before.1 else { break };
        // The character between `before` and `after` sits on `after`'s line;
        // it starts that line when `before` was left on the line above.
        let on_same_line = (after.y - before.0.y).abs() < px(0.5);
        let char_left = if on_same_line { before.0.x } else { left };
        let ink = !drawn.is_whitespace();
        piece = match piece {
            Some((l, top, _, has_ink)) if (top - after.y).abs() < px(0.5) => {
                Some((l, top, after.x, has_ink || ink))
            }
            done => {
                if let Some((l, top, r, true)) = done {
                    out.push((l, top, r));
                }
                Some((char_left, after.y, after.x, ink))
            }
        };
        before = (after, c);
    }
    if let Some((l, top, r, true)) = piece {
        out.push((l, top, r));
    }
    out
}
