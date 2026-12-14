//! Reusable selectable rich text and virtualized document-selection engine.
//!
//! [`DocumentSelection`] owns a single [`gpui_kit::base::TextSelectionHandle`]
//! for an entire virtualized document or transcript, eliminating per-paragraph
//! $O(P^2)$ registration/projection costs, notifying only the hosting view on
//! drag updates (so sibling `.cached()` panes stay cached), preserving active
//! selections across virtualized scroll offscreen boundaries, and computing
//! live copy text on demand.
mod boundary;
mod element;
mod geometry;
mod host;
mod objects;
mod selection;
#[cfg(test)]
#[path = "../../../../../tests/regression/ui/component/po_ui/rich_text/tests.rs"]
mod component_tests;

pub use element::{
    LinkClickHandler, RichText, RichTextChip, RichTextPill, RichTextPrepaintState,
    RichTextRequestState, reset_text_layout_cache_stats, text_layout_cache_stats,
};
pub use host::DocumentSelectionHost;
pub use objects::InlineReplacement;
pub use selection::DocumentSelection;

/// Leading padding of an inline reference chip: a thin space where the line
/// may break, then no-break spaces (about 1.5em, room for the 12.5px icon)
/// that the line wrapper never breaks, so a chip moves to the next line whole
/// and its icon never lands apart from its label.
pub const INLINE_CHIP_LEAD: &str = "\u{2009}\u{00A0}\u{00A0}\u{00A0}\u{00A0}\u{00A0}\u{202F}";

/// `text` without the spacers inline chips and code pills are padded with,
/// as copied text should read. A selection that starts or ends inside a
/// chip's icon slot drops the slot's leftover no-break spaces at that edge.
pub fn strip_inline_spacers(text: &str) -> String {
    text.replace(INLINE_CHIP_LEAD, "")
        .replace(['\u{2002}', '\u{2003}', '\u{2009}'], "")
        .trim_matches(['\u{00A0}', '\u{202F}'])
        .to_owned()
}
