//! Non-entity scroll bridge (`ScrollBridge`) and pure "Jump to latest"
//! visibility predicate shared between [`super::view::TranscriptView`],
//! [`super::jump_latest::JumpLatestOverlay`], and `DocumentSelectionHost`.
//!
//! Keeping viewport width, unread count, and row-presence inside plain `Rc<Cell>`
//! slots lets `list`'s scroll handler and `prepaint` bounds hook synchronize
//! without mutating any GPUI entity or tripping `gpui-fast`'s scroll-layer
//! invalidation checks (`wheel.rs` / `invalidate.rs`).
use std::cell::Cell;
use std::rc::Rc;

/// Minimum scroll distance (px) from the bottom before showing the floating
/// "Jump to latest" button when no unread messages arrived. Prevents short
/// conversations (`max_y <= 1px`) and tiny trackpad nudges from flashing it.
const JUMP_LATEST_THRESHOLD: f32 = 96.;
/// Lower distance threshold once unread messages arrive off-screen below.
const JUMP_LATEST_UNREAD_THRESHOLD: f32 = 24.;

/// Shared non-entity scroll metrics owned by one `TranscriptView`.
#[derive(Clone, Default)]
pub(super) struct ScrollBridge {
    viewport_width: Rc<Cell<f32>>,
    dock_height: Rc<Cell<f32>>,
    unread: Rc<Cell<usize>>,
    unread_epoch: Rc<Cell<u64>>,
    has_rows: Rc<Cell<bool>>,
}

impl ScrollBridge {
    pub(super) fn dock_height(&self) -> f32 {
        self.dock_height.get()
    }

    pub(super) fn set_dock_height(&self, height: f32) {
        self.dock_height.set(height);
    }

    pub(super) fn width(&self) -> f32 {
        self.viewport_width.get()
    }

    pub(super) fn set_width(&self, width: f32) {
        self.viewport_width.set(width);
    }

    pub(super) fn unread(&self) -> usize {
        self.unread.get()
    }

    pub(super) fn unread_epoch(&self) -> u64 {
        self.unread_epoch.get()
    }

    pub(super) fn set_unread(&self, count: usize) -> bool {
        self.unread.replace(count) != count
    }

    pub(super) fn clear_unread(&self) -> bool {
        self.unread_epoch
            .set(self.unread_epoch.get().wrapping_add(1));
        self.set_unread(0)
    }

    pub(super) fn has_rows(&self) -> bool {
        self.has_rows.get()
    }

    pub(super) fn set_has_rows(&self, has_rows: bool) -> bool {
        self.has_rows.replace(has_rows) != has_rows
    }
}

/// Pure visibility rule for the floating "Jump to latest" control.
/// `offset_y` is GPUI's non-positive scroll offset; `max_y` is the non-negative
/// scroll range (`0` when the conversation fits inside the viewport).
pub(super) fn should_show_jump_to_latest(
    offset_y: f32,
    max_y: f32,
    unread: usize,
    following_tail: bool,
    has_rows: bool,
) -> bool {
    if !has_rows || following_tail || max_y <= 1. {
        return false;
    }
    let scrolled = (-offset_y).clamp(0., max_y);
    let distance_from_bottom = (max_y - scrolled).max(0.);
    let threshold = if unread > 0 {
        JUMP_LATEST_UNREAD_THRESHOLD
    } else {
        JUMP_LATEST_THRESHOLD
    };
    distance_from_bottom >= threshold
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/chat/unit/po_app/ui/transcript/scroll_state.rs"]
mod unit_tests;
