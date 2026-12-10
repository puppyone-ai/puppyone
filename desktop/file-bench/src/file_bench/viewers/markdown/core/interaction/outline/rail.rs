//! Heading rail geometry and navigation rules (product
//! `markdownHeadingOutline.ts` `resolveRailLayout`, `headingTickTop`,
//! `resolveActiveOutlineIndex` and `markdown-editor.css`
//! `.cm-md-heading-outline-*`). Pixel values are the product's CSS lengths.

/// Fewer headings than this are not worth a map.
pub const MIN_HEADING_COUNT: usize = 3;
/// `.cm-md-heading-outline-rail { width }` and each tick's hit target.
pub const RAIL_WIDTH: f32 = 14.;
const RAIL_LEFT_OFFSET: f32 = 28.;
const RAIL_READING_GAP: f32 = 8.;
const RAIL_MIN_LEFT: f32 = 4.;
const RAIL_VERTICAL_MARGIN: f32 = 16.;
const RAIL_TICK_SPACING: f32 = 19.;
/// A tick's square hit target.
pub const TICK_TARGET: f32 = 14.;
/// `.cm-md-heading-outline-tick::before`: the visible bar.
pub const TICK_BAR_WIDTH: f32 = 9.;
pub const TICK_BAR_HEIGHT: f32 = 2.;
pub const TICK_BAR_LEFT: f32 = 2.;
/// The popover's start edge from the rail's.
pub const POPOVER_RAIL_GAP: f32 = 22.;
/// `scrollHeight > clientHeight + 8`: the document scrolls.
const SCROLL_HEIGHT_PADDING: f32 = 8.;
/// The reading marker below the viewport top that makes a heading current.
pub const ACTIVE_SCROLL_OFFSET: f32 = 24.;
/// The popover stays this long after the pointer or focus leaves.
pub const POPOVER_CLOSE_DELAY_MS: u64 = 140;
const POPOVER_MAX_HEIGHT: f32 = 320.;
/// Jumping puts a heading this far below the viewport top.
pub const JUMP_MARGIN: f32 = 16.;
/// `.cm-md-heading-outline-item { height }` and the list's `gap`.
pub const ITEM_HEIGHT: f32 = 26.;
pub const ITEM_GAP: f32 = 1.;
/// `.cm-md-heading-outline-popover { padding; border }`.
pub const POPOVER_PADDING: f32 = 4.;
const POPOVER_BORDER: f32 = 1.;
const POPOVER_MIN_WIDTH: f32 = 196.;
const POPOVER_MAX_WIDTH: f32 = 248.;
const POPOVER_VIEWPORT_SHARE: f32 = 0.22;
const POPOVER_VIEWPORT_INSET: f32 = 64.;

/// The rail shows for a document with enough headings that scrolls.
pub fn visible(headings: usize, max_scroll: f32) -> bool {
    headings >= MIN_HEADING_COUNT && max_scroll > SCROLL_HEIGHT_PADDING
}

/// Where the rail sits in the editor box (`resolveRailLayout`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rail {
    pub left: f32,
    pub top: f32,
    pub height: f32,
    /// The popover never grows taller than this.
    pub popover_max_height: f32,
}

/// `gutter`: from the editor's start edge to the reading column's.
pub fn rail(gutter: f32, viewport_height: f32, headings: usize) -> Rail {
    let left = (gutter - RAIL_WIDTH - RAIL_READING_GAP).clamp(RAIL_MIN_LEFT, RAIL_LEFT_OFFSET);
    let available = (viewport_height - RAIL_VERTICAL_MARGIN * 2.).max(TICK_TARGET);
    let desired =
        (headings.saturating_sub(1) as f32 * RAIL_TICK_SPACING + TICK_TARGET).max(TICK_TARGET);
    let height = available.min(desired);
    let maximum_top = (viewport_height - height - RAIL_VERTICAL_MARGIN).max(RAIL_VERTICAL_MARGIN);
    let top = ((viewport_height - height) / 2.)
        .round()
        .max(RAIL_VERTICAL_MARGIN)
        .min(maximum_top);
    Rail {
        left,
        top,
        height,
        popover_max_height: available.min(POPOVER_MAX_HEIGHT),
    }
}

/// The centre of tick `index` from the rail's top (`headingTickTop`).
pub fn tick_top(index: usize, headings: usize, rail_height: f32) -> f32 {
    if headings <= 1 {
        return rail_height / 2.;
    }
    let spacing = (rail_height - TICK_TARGET) / (headings - 1) as f32;
    TICK_TARGET / 2. + spacing * index as f32
}

/// The tick nearest `y` (from the rail's top): ticks share the rail evenly,
/// so the whole rail is their target and no gap between two ticks drops the
/// hover.
pub fn tick_at(y: f32, headings: usize, rail_height: f32) -> usize {
    if headings <= 1 {
        return 0;
    }
    let spacing = (rail_height - TICK_TARGET) / (headings - 1) as f32;
    if spacing <= 0. {
        return 0;
    }
    (((y - TICK_TARGET / 2.) / spacing).round().max(0.) as usize).min(headings - 1)
}

/// The last heading whose block top has passed the reading marker
/// (`resolveActiveOutlineIndex`); the first heading before any has. Block
/// tops grow with the document, so this is a binary search: a frame reads
/// `O(log n)` block tops however many headings there are.
pub fn active_index(
    headings: usize,
    scroll_top: f32,
    mut block_top: impl FnMut(usize) -> Option<f32>,
) -> Option<usize> {
    if headings == 0 {
        return None;
    }
    let marker = scroll_top + ACTIVE_SCROLL_OFFSET;
    let (mut lo, mut hi) = (0, headings);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if block_top(mid).is_some_and(|top| top <= marker) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    Some(lo.saturating_sub(1))
}

/// `--cm-md-heading-indent`: `10 + min(level - 1, 3) * 12`.
pub fn item_indent(level: u8) -> f32 {
    10. + f32::from(level.saturating_sub(1).min(3)) * 12.
}

/// `width: clamp(196px, 22vw, 248px); max-width: calc(100vw - 64px)`.
pub fn popover_width(window_width: f32) -> f32 {
    (window_width * POPOVER_VIEWPORT_SHARE)
        .clamp(POPOVER_MIN_WIDTH, POPOVER_MAX_WIDTH)
        .min((window_width - POPOVER_VIEWPORT_INSET).max(0.))
}

/// The popover's border-box height for `headings` items, up to `max`.
pub fn popover_height(headings: usize, max: f32) -> f32 {
    let items = headings as f32 * ITEM_HEIGHT + headings.saturating_sub(1) as f32 * ITEM_GAP;
    (items + 2. * (POPOVER_PADDING + POPOVER_BORDER)).min(max)
}

/// Keyboard movement between ticks (`onTickKeyDown`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `ArrowDown` / `ArrowRight`.
    Next,
    /// `ArrowUp` / `ArrowLeft`.
    Previous,
    /// `Home`.
    First,
    /// `End`.
    Last,
}

/// The tick a key moves to from `index`; the ends hold.
pub fn step(index: usize, headings: usize, step: Step) -> usize {
    let last = headings.saturating_sub(1);
    match step {
        Step::Next => (index + 1).min(last),
        Step::Previous => index.saturating_sub(1),
        Step::First => 0,
        Step::Last => last,
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn the_rail_shows_for_three_headings_in_a_scrolling_document() {
        assert!(!visible(2, 400.));
        assert!(!visible(3, 8.));
        assert!(visible(3, 8.5));
    }

    #[test]
    fn the_rail_sits_in_the_gutter_centred_with_evenly_spaced_ticks() {
        // A wide gutter keeps the 28px offset; a narrow one keeps the 8px
        // reading gap; the rail never leaves the editor.
        assert_eq!(rail(200., 600., 3).left, 28.);
        assert_eq!(rail(40., 600., 3).left, 18.);
        assert_eq!(rail(10., 600., 3).left, 4.);
        // (n - 1) * 19 + 14, centred.
        let r = rail(200., 600., 5);
        assert_eq!((r.height, r.top, r.popover_max_height), (90., 255., 320.));
        // Capped by the viewport less its 16px margins.
        let r = rail(200., 300., 40);
        assert_eq!((r.height, r.top, r.popover_max_height), (268., 16., 268.));
        assert_eq!(tick_top(0, 5, 90.), 7.);
        assert_eq!(tick_top(4, 5, 90.), 83.);
        assert_eq!(tick_top(2, 5, 90.), 45.);
        assert_eq!(tick_top(0, 1, 14.), 7.);
        // Each tick owns the rail up to halfway to its neighbours.
        assert_eq!(tick_at(0., 5, 90.), 0);
        assert_eq!(tick_at(16., 5, 90.), 0);
        assert_eq!(tick_at(17., 5, 90.), 1);
        assert_eq!(tick_at(500., 5, 90.), 4);
    }

    #[test]
    fn the_current_heading_is_the_last_past_the_reading_marker() {
        let tops = [0., 300., 900., 1500.];
        let at = |scroll: f32| active_index(tops.len(), scroll, |i| Some(tops[i]));
        assert_eq!(at(0.), Some(0));
        assert_eq!(at(275.), Some(0));
        assert_eq!(at(276.), Some(1));
        assert_eq!(at(5000.), Some(3));
        assert_eq!(active_index(0, 0., |_| Some(0.)), None);
        // Above the first heading, the first is still the current one.
        assert_eq!(active_index(2, 0., |_| Some(400.)), Some(0));
        // Logarithmic in the number of headings.
        let mut reads = 0;
        let found = active_index(100_000, 5_000_000., |i| {
            reads += 1;
            Some(i as f32 * 100.)
        });
        assert_eq!(found, Some(50_000));
        assert!(reads <= 18, "reads={reads}");
    }

    #[test]
    fn popover_metrics_and_keyboard_steps() {
        assert_eq!([1, 2, 3, 4, 6].map(item_indent), [10., 22., 34., 46., 46.]);
        assert_eq!(popover_width(600.), 196.);
        assert_eq!(popover_width(1000.), 220.);
        assert_eq!(popover_width(2000.), 248.);
        assert_eq!(popover_width(220.), 156.);
        assert_eq!(popover_height(3, 320.), 3. * 26. + 2. + 10.);
        assert_eq!(popover_height(100, 320.), 320.);
        assert_eq!(step(0, 4, Step::Previous), 0);
        assert_eq!(step(0, 4, Step::Next), 1);
        assert_eq!(step(3, 4, Step::Next), 3);
        assert_eq!(step(2, 4, Step::First), 0);
        assert_eq!(step(0, 4, Step::Last), 3);
    }
}
