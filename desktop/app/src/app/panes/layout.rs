//! The pane layout policy (`app-shell/layout/desktopPaneLayout.ts` and
//! `window-layout-contract.mjs`): how wide each open pane gets in a window,
//! the live maxima of a dragged edge, the native window minimum, and the
//! window rectangles every shell surface is placed in. The pane constants
//! themselves are tokens (`theme::pane`), shared with the stored preferences.
use crate::{
    geometry::Rect,
    theme::{HEADER, footer, pane},
};

/// `resolveDesktopPaneLayout().minimumWidth`: the main pane floor plus the
/// minimum of every open side pane (and the Explorer's gutter).
fn pane_minimum_width(explorer_open: bool, right_open: bool) -> f32 {
    use pane::*;
    let when = |open: bool, value: f32| if open { value } else { 0. };
    MIN_MAIN_PANE_WIDTH
        + when(
            explorer_open,
            EXPLORER_RESIZE_GUTTER_WIDTH + MIN_EXPLORER_WIDTH,
        )
        + when(right_open, MIN_RIGHT_SIDEBAR_WIDTH)
}
/// `window-layout:set-minimum-width`: the native window never gets narrower
/// than the open panes' minima (plus the project rail), nor the product floor.
pub(super) fn window_minimum_width(explorer_open: bool, right_open: bool, rail: f32) -> f32 {
    (pane_minimum_width(explorer_open, right_open) + rail).max(pane::WINDOW_MIN_WIDTH)
}
/// `resolveDesktopPaneLayout`: `(explorer, right sidebar, layout width)` for
/// the preferred widths of the open panes (`0` = closed). Passive window
/// resizing consumes the main pane first, then the auxiliary pane, then the
/// Explorer; when every minimum cannot fit, the layout keeps its minimum
/// width; the shell raises the native window minimum to match
/// (`window_minimum_width`), so this only happens where the window cannot
/// grow (full screen).
pub(super) fn resolve_pane_widths(available: f32, explorer: f32, right: f32) -> (f32, f32, f32) {
    use pane::*;
    let width = available.max(0.).round();
    let (explorer_open, right_open) = (explorer > 0., right > 0.);
    let when = |open: bool, value: f32| if open { value } else { 0. };
    let gutter = when(explorer_open, EXPLORER_RESIZE_GUTTER_WIDTH);
    let layout = width.max(pane_minimum_width(explorer_open, right_open));
    let right_max = width.max(MIN_RIGHT_SIDEBAR_WIDTH);
    let mut explorer_width = when(
        explorer_open,
        explorer
            .round()
            .clamp(MIN_EXPLORER_WIDTH, MAX_EXPLORER_WIDTH),
    );
    let mut right_width = when(
        right_open,
        right.round().clamp(MIN_RIGHT_SIDEBAR_WIDTH, right_max),
    );
    let mut deficit =
        (MIN_MAIN_PANE_WIDTH - (layout - gutter - explorer_width - right_width)).max(0.);
    if deficit > 0. && right_open {
        let reclaimed = deficit.min(right_width - MIN_RIGHT_SIDEBAR_WIDTH);
        right_width -= reclaimed;
        deficit -= reclaimed;
    }
    if deficit > 0. && explorer_open {
        explorer_width -= deficit.min(explorer_width - MIN_EXPLORER_WIDTH);
    }
    (explorer_width, right_width, layout)
}
/// Live maximum of a dragged Explorer (`explorer.maxWidth`): what remains
/// after its gutter, the main pane floor and an open right sidebar's minimum,
/// within the Explorer's own range.
pub(super) fn explorer_max_width(available: f32, right_open: bool) -> f32 {
    use pane::*;
    let right = if right_open {
        MIN_RIGHT_SIDEBAR_WIDTH
    } else {
        0.
    };
    (available.max(pane_minimum_width(true, right_open))
        - EXPLORER_RESIZE_GUTTER_WIDTH
        - MIN_MAIN_PANE_WIDTH
        - right)
        .clamp(MIN_EXPLORER_WIDTH, MAX_EXPLORER_WIDTH)
}
/// Live maximum of a dragged right sidebar: what remains after the current
/// Explorer, its gutter and the main pane floor (`rightSidebar.maxWidth`).
pub(super) fn right_sidebar_max_width(available: f32, explorer: f32) -> f32 {
    use pane::*;
    let gutter = if explorer > 0. {
        EXPLORER_RESIZE_GUTTER_WIDTH
    } else {
        0.
    };
    (available - gutter - MIN_MAIN_PANE_WIDTH - explorer).clamp(
        MIN_RIGHT_SIDEBAR_WIDTH,
        available.max(MIN_RIGHT_SIDEBAR_WIDTH),
    )
}
/// Where every shell surface sits in the window. The editor pane
/// (`.desktop-editor-pane`) fills the main pane: the Explorer's divider is
/// its own last column (`.po-pane-edge-chrome`), and the pane edges overlay
/// their neighbours instead of reserving a strip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::app) struct Layout {
    pub header: Rect,
    pub explorer: Rect,
    pub footer: Rect,
    pub editor: Rect,
    pub auxiliary: Rect,
}
impl Layout {
    /// `left` / `right` are the preferred widths of the open panes (`0` when
    /// closed); the product pane policy resolves what they get.
    pub(in crate::app) fn new(w: f32, h: f32, left: f32, right: f32, rail: f32) -> Self {
        Self::with_header(w, h, left, right, rail, HEADER)
    }
    /// Same as [`Layout::new`], with an explicit Header height (`0.` when the
    /// window has no Header and the panes run from the top edge).
    pub(in crate::app) fn with_header(
        w: f32,
        h: f32,
        left: f32,
        right: f32,
        rail: f32,
        header_h: f32,
    ) -> Self {
        let (left, right, layout) = resolve_pane_widths(w - rail, left, right);
        let main = layout - left - right;
        let footer = footer();
        Self {
            header: Rect::new(0., 0., w, header_h),
            explorer: Rect::new(rail, header_h, left, h - header_h - footer),
            footer: Rect::new(rail, h - footer, left, footer),
            editor: Rect::new(rail + left, header_h, main, h - header_h),
            auxiliary: Rect::new(rail + left + main, header_h, right, h - header_h),
        }
    }
    /// The Explorer column's plane: the Explorer over its footer.
    pub(in crate::app) fn explorer_plane(&self) -> Rect {
        let (explorer, footer) = (self.explorer, self.footer);
        Rect::new(
            explorer.x,
            explorer.y,
            explorer.w,
            footer.bottom() - explorer.y,
        )
    }
}
#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/panes/layout.rs"]
mod unit_tests;
