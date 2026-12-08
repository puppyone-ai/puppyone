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
mod selection;
#[cfg(test)]
#[path = "tests.rs"]
mod component_tests;

pub use element::{
    LinkClickHandler, RichText, RichTextChip, RichTextPill, RichTextPrepaintState,
    RichTextRequestState, reset_text_layout_cache_stats, text_layout_cache_stats,
};
pub use host::DocumentSelectionHost;
pub use selection::DocumentSelection;
